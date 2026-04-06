use base64::Engine as _;
use futures_util::{SinkExt, StreamExt};
use serde_json::json;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;

const GEMINI_LIVE_WS_URL: &str = "wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent";

const SYSTEM_PROMPT: &str = r#"You are Jarvis, a voice-controlled AI assistant. You help the user by executing tasks through function calls. Be concise and direct in your responses. When the user asks you to do something that requires an agent, use the send_to_agent function. When they ask about the status of a previous task, use read_agent_status."#;

pub struct FunctionCall {
  pub id: String,
  pub name: String,
  pub args: serde_json::Value,
}

pub struct FunctionResult {
  pub id: String,
  pub name: String,
  pub response: serde_json::Value,
}

pub struct GeminiLive {
  audio_out_rx: mpsc::UnboundedReceiver<Vec<i16>>,
  function_call_rx: mpsc::UnboundedReceiver<FunctionCall>,
  audio_in_tx: mpsc::UnboundedSender<Vec<i16>>,
  function_result_tx: mpsc::UnboundedSender<FunctionResult>,
}

/// Build the initial setup message sent when the WebSocket connection opens.
pub fn build_setup_message(model: &str) -> serde_json::Value {
  json!({
    "setup": {
      "model": model,
      "generation_config": {
        "response_modalities": ["AUDIO"],
        "speech_config": {
          "voice_config": {
            "prebuilt_voice_config": {
              "voice_name": "Aoede"
            }
          }
        }
      },
      "system_instruction": {
        "parts": [{ "text": SYSTEM_PROMPT }]
      },
      "tools": [{
        "function_declarations": [
          {
            "name": "send_to_agent",
            "description": "Send a task prompt to the coding agent for execution",
            "parameters": {
              "type": "object",
              "properties": {
                "prompt": {
                  "type": "string",
                  "description": "The task description to send to the agent"
                }
              },
              "required": ["prompt"]
            }
          },
          {
            "name": "read_agent_status",
            "description": "Read the current status or result of the coding agent",
            "parameters": {
              "type": "object",
              "properties": {},
              "required": []
            }
          }
        ]
      }]
    }
  })
}

/// Convert PCM i16 samples to base64-encoded bytes and wrap in a realtime_input message.
pub fn build_audio_message(pcm_data: &[i16]) -> serde_json::Value {
  let bytes: Vec<u8> = pcm_data
    .iter()
    .flat_map(|&s| s.to_le_bytes())
    .collect();
  let encoded = base64::engine::general_purpose::STANDARD.encode(&bytes);

  json!({
    "realtime_input": {
      "media_chunks": [{
        "mime_type": "audio/pcm;rate=16000",
        "data": encoded
      }]
    }
  })
}

/// Wrap a function result into a tool_response message.
pub fn build_function_result_message(result: &FunctionResult) -> serde_json::Value {
  json!({
    "tool_response": {
      "function_responses": [{
        "id": result.id,
        "name": result.name,
        "response": result.response
      }]
    }
  })
}

impl GeminiLive {
  /// Connect to the Gemini Live WebSocket API, send the setup message,
  /// and spawn background tasks for bidirectional streaming.
  pub async fn connect(api_key: &str, model: &str) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
    let url = format!("{GEMINI_LIVE_WS_URL}?key={api_key}");
    let (ws_stream, _response) =
      tokio_tungstenite::connect_async(&url).await?;
    let (mut ws_tx, mut ws_rx) = ws_stream.split();

    // Send the setup message
    let setup = build_setup_message(model);
    ws_tx
      .send(Message::Text(setup.to_string().into()))
      .await?;

    // Wait for setup complete acknowledgement
    if let Some(msg) = ws_rx.next().await {
      let msg = msg?;
      log::info!("Gemini setup response: {}", msg);
    }

    // Channels: audio in (mic -> gemini) and function results (app -> gemini)
    let (audio_in_tx, mut audio_in_rx) = mpsc::unbounded_channel::<Vec<i16>>();
    let (function_result_tx, mut function_result_rx) = mpsc::unbounded_channel::<FunctionResult>();

    // Channels: audio out (gemini -> speaker) and function calls (gemini -> app)
    let (audio_out_tx, audio_out_rx) = mpsc::unbounded_channel::<Vec<i16>>();
    let (function_call_tx, function_call_rx) = mpsc::unbounded_channel::<FunctionCall>();

    // Send task: reads from audio_in and function_result channels, sends to WebSocket
    tokio::spawn(async move {
      loop {
        tokio::select! {
          Some(frame) = audio_in_rx.recv() => {
            let msg = build_audio_message(&frame);
            if ws_tx.send(Message::Text(msg.to_string().into())).await.is_err() {
              break;
            }
          }
          Some(result) = function_result_rx.recv() => {
            let msg = build_function_result_message(&result);
            if ws_tx.send(Message::Text(msg.to_string().into())).await.is_err() {
              break;
            }
          }
          else => break,
        }
      }
    });

    // Receive task: reads from WebSocket, routes to audio_out or function_call channels
    tokio::spawn(async move {
      while let Some(Ok(msg)) = ws_rx.next().await {
        let text = match msg {
          Message::Text(t) => t.to_string(),
          Message::Binary(b) => {
            if let Ok(s) = String::from_utf8(b.to_vec()) {
              s
            } else {
              continue;
            }
          }
          Message::Close(_) => break,
          _ => continue,
        };

        let parsed: serde_json::Value = match serde_json::from_str(&text) {
          Ok(v) => v,
          Err(_) => continue,
        };

        // Check for audio data in serverContent.modelTurn.parts[].inlineData.data
        if let Some(parts) = parsed
          .pointer("/serverContent/modelTurn/parts")
          .and_then(|v| v.as_array())
        {
          for part in parts {
            if let Some(b64_data) = part
              .pointer("/inlineData/data")
              .and_then(|v| v.as_str())
            {
              if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b64_data) {
                let pcm: Vec<i16> = bytes
                  .chunks_exact(2)
                  .map(|chunk| i16::from_le_bytes([chunk[0], chunk[1]]))
                  .collect();
                if !pcm.is_empty() {
                  let _ = audio_out_tx.send(pcm);
                }
              }
            }
          }
        }

        // Check for function calls in toolCall.functionCalls[]
        if let Some(calls) = parsed
          .pointer("/toolCall/functionCalls")
          .and_then(|v| v.as_array())
        {
          for call in calls {
            let id = call["id"].as_str().unwrap_or("").to_string();
            let name = call["name"].as_str().unwrap_or("").to_string();
            let args = call.get("args").cloned().unwrap_or(json!({}));
            let _ = function_call_tx.send(FunctionCall { id, name, args });
          }
        }
      }
    });

    Ok(Self {
      audio_out_rx,
      function_call_rx,
      audio_in_tx,
      function_result_tx,
    })
  }

  /// Send an audio frame to Gemini.
  pub fn send_audio(&self, frame: Vec<i16>) {
    let _ = self.audio_in_tx.send(frame);
  }

  /// Send a function call result back to Gemini.
  pub fn send_function_result(&self, result: FunctionResult) {
    let _ = self.function_result_tx.send(result);
  }

  /// Receive the next audio output chunk from Gemini.
  pub async fn recv_audio(&mut self) -> Option<Vec<i16>> {
    self.audio_out_rx.recv().await
  }

  /// Receive the next function call from Gemini.
  pub async fn recv_function_call(&mut self) -> Option<FunctionCall> {
    self.function_call_rx.recv().await
  }

  /// Split into parts to allow concurrent use in `tokio::select!`.
  /// Returns (audio_in_tx, function_result_tx, audio_out_rx, function_call_rx).
  pub fn split(
    self,
  ) -> (
    mpsc::UnboundedSender<Vec<i16>>,
    mpsc::UnboundedSender<FunctionResult>,
    mpsc::UnboundedReceiver<Vec<i16>>,
    mpsc::UnboundedReceiver<FunctionCall>,
  ) {
    (
      self.audio_in_tx,
      self.function_result_tx,
      self.audio_out_rx,
      self.function_call_rx,
    )
  }
}
