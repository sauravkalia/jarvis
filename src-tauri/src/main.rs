// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use jarvis_lib::agent::AgentManager;
use jarvis_lib::audio::{AudioCapture, AudioPlayback};
use jarvis_lib::config::Config;
use jarvis_lib::gemini::{FunctionResult, GeminiLive};
use jarvis_lib::state::{AppState, AppStatus};
use jarvis_lib::tray::{create_tray, update_tray_icon};
use jarvis_lib::wake_word::{EnergyDetector, WakeWordDetector, WakeWordEngine};
use serde_json::json;
use std::sync::Arc;
use std::time::Instant;
use tauri::AppHandle;
use tokio::sync::mpsc;

/// Start audio capture on a blocking thread so the non-Send cpal::Stream
/// stays on that thread. Returns just the Send-safe receiver.
/// The capture runs until the returned `oneshot::Sender` is dropped (stop signal).
fn start_audio_capture_thread(
  frame_size: usize,
) -> Result<
  (mpsc::UnboundedReceiver<Vec<i16>>, std::sync::mpsc::Sender<()>),
  String,
> {
  let (ready_tx, ready_rx) = std::sync::mpsc::channel();
  let (stop_tx, stop_rx) = std::sync::mpsc::channel::<()>();

  std::thread::spawn(move || {
    match AudioCapture::start(frame_size) {
      Ok((capture, rx)) => {
        ready_tx.send(Ok(rx)).ok();
        // Keep capture alive until stop signal
        let _ = stop_rx.recv();
        drop(capture);
      }
      Err(e) => {
        ready_tx.send(Err(format!("{e}"))).ok();
      }
    }
  });

  let rx = ready_rx
    .recv()
    .map_err(|e| format!("Audio thread died: {e}"))??;
  Ok((rx, stop_tx))
}

fn update_status(app: &AppHandle, _state: &Arc<AppState>, status: AppStatus) {
  // Synchronous status update + tray icon change (called from async context after .await on lock)
  if let Err(e) = update_tray_icon(app, status) {
    log::error!("Failed to update tray icon: {e}");
  }
}

fn main() {
  env_logger::init();

  let config = match Config::load() {
    Ok(c) => c,
    Err(e) => {
      log::error!("Config error: {e}");
      eprintln!("Config error: {e}");
      std::process::exit(1);
    }
  };

  let api_key = match config.gemini_api_key() {
    Ok(k) => k,
    Err(e) => {
      log::error!("{e}");
      eprintln!("{e}");
      std::process::exit(1);
    }
  };

  let agent_config = config.default_agent().cloned().unwrap_or_else(|| {
    log::warn!("No default agent configured, using built-in defaults");
    jarvis_lib::config::AgentConfig {
      command: "claude".into(),
      args: vec!["-p".into(), "You are Jarvis, a voice assistant. Be concise.".into()],
      resume: false,
      cwd: String::new(),
      allowed_tools: vec![],
      default: true,
    }
  });

  let model = config.gemini.model.clone();
  let silence_timeout_secs = config.general.silence_timeout_secs;
  let state = AppState::new(config);

  tauri::Builder::default()
    .plugin(tauri_plugin_opener::init())
    .setup(move |app| {
      let app_handle = app.handle().clone();
      let state = Arc::clone(&state);
      let api_key = api_key.clone();
      let model = model.clone();
      let agent_config = agent_config.clone();

      create_tray(&app_handle)?;

      tauri::async_runtime::spawn(async move {
        orchestration_loop(
          app_handle,
          state,
          api_key,
          model,
          agent_config,
          silence_timeout_secs,
        )
        .await;
      });

      Ok(())
    })
    .on_window_event(|_window, event| {
      if let tauri::WindowEvent::Destroyed = event {
        log::info!("Window destroyed, cleaning up");
      }
    })
    .run(tauri::generate_context!())
    .expect("error while running tauri application");
}

async fn orchestration_loop(
  app: AppHandle,
  state: Arc<AppState>,
  api_key: String,
  model: String,
  agent_config: jarvis_lib::config::AgentConfig,
  silence_timeout_secs: u64,
) {
  loop {
    // Step 1: Start audio capture for wake word detection (on dedicated thread)
    let detector = EnergyDetector::default_config();
    let frame_size = detector.frame_length();

    let (audio_rx, wake_stop_tx) = match start_audio_capture_thread(frame_size) {
      Ok(v) => v,
      Err(e) => {
        log::error!("Failed to start audio capture: {e}");
        *state.status.lock().await = AppStatus::Error;
        update_status(&app, &state, AppStatus::Error);
        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        continue;
      }
    };

    // Step 2: Start wake word detection
    let wake_result = WakeWordDetector::start(Box::new(detector), audio_rx)
      .map_err(|e| format!("Failed to start wake word detector: {e}"));
    let mut wake_rx = match wake_result {
      Ok(rx) => rx,
      Err(msg) => {
        log::error!("{msg}");
        drop(wake_stop_tx);
        *state.status.lock().await = AppStatus::Error;
        update_status(&app, &state, AppStatus::Error);
        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        continue;
      }
    };

    log::info!("Listening for wake word...");
    *state.status.lock().await = AppStatus::Idle;
    update_status(&app, &state, AppStatus::Idle);

    // Step 3: Wait for wake word
    if wake_rx.recv().await.is_none() {
      log::warn!("Wake word channel closed unexpectedly");
      drop(wake_stop_tx);
      continue;
    }

    log::info!("Wake word detected! Starting Gemini session...");

    // Stop wake word audio capture
    drop(wake_rx);
    drop(wake_stop_tx);

    // Step 4: Set tray to Active
    *state.status.lock().await = AppStatus::Active;
    update_status(&app, &state, AppStatus::Active);

    // Step 5: Start new audio capture for Gemini session (on dedicated thread)
    let frame_size = 512;
    let (mut session_audio_rx, session_stop_tx) = match start_audio_capture_thread(frame_size) {
      Ok(v) => v,
      Err(e) => {
        log::error!("Failed to start session audio capture: {e}");
        *state.status.lock().await = AppStatus::Error;
        update_status(&app, &state, AppStatus::Error);
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        continue;
      }
    };

    // Step 6: Buffer audio while connecting to Gemini
    let mut audio_buffer: Vec<Vec<i16>> = Vec::new();

    // Briefly buffer incoming audio during connection
    let buffer_deadline = Instant::now() + std::time::Duration::from_millis(100);
    loop {
      let remaining = buffer_deadline.saturating_duration_since(Instant::now());
      if remaining.is_zero() {
        break;
      }
      tokio::select! {
        Some(frame) = session_audio_rx.recv() => {
          audio_buffer.push(frame);
        }
        _ = tokio::time::sleep(remaining) => {
          break;
        }
      }
    }

    // Step 7: Connect to Gemini
    let gemini = match GeminiLive::connect(&api_key, &model).await {
      Ok(g) => g,
      Err(e) => {
        log::error!("Failed to connect to Gemini: {e}");
        drop(session_stop_tx);
        *state.status.lock().await = AppStatus::Error;
        update_status(&app, &state, AppStatus::Error);
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        continue;
      }
    };

    // Split Gemini into parts for concurrent use in select!
    let (audio_in_tx, function_result_tx, mut audio_out_rx, mut function_call_rx) = gemini.split();

    // Flush buffered audio
    for frame in audio_buffer.drain(..) {
      let _ = audio_in_tx.send(frame);
    }

    // Step 8: Create agent manager for this session
    let launch_dir = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
    let mut agent = AgentManager::new(agent_config.clone(), launch_dir);

    // Step 9: Session loop
    let mut last_audio_time = Instant::now();
    let silence_timeout = std::time::Duration::from_secs(silence_timeout_secs);
    loop {
      tokio::select! {
        // Mic audio -> Gemini
        Some(frame) = session_audio_rx.recv() => {
          last_audio_time = Instant::now();
          let _ = audio_in_tx.send(frame);
        }

        // Gemini -> Speaker (TTS audio)
        audio_out = audio_out_rx.recv() => {
          match audio_out {
            Some(pcm) => {
              last_audio_time = Instant::now();
              if let Err(e) = AudioPlayback::play_pcm(pcm).await {
                log::error!("Audio playback error: {e}");
              }
            }
            None => {
              log::info!("Gemini audio stream ended");
              break;
            }
          }
        }

        // Gemini -> Function call
        func_call = function_call_rx.recv() => {
          match func_call {
            Some(call) => {
              let call_name = call.name.clone();
              log::info!("Function call: {} with args: {}", call_name, call.args);

              match call_name.as_str() {
                "send_to_agent" => {
                  *state.status.lock().await = AppStatus::Processing;
                  update_status(&app, &state, AppStatus::Processing);

                  let prompt = call.args["prompt"].as_str().unwrap_or("").to_string();
                  let result_text = match agent.send(&prompt).await {
                    Ok(text) => text,
                    Err(e) => format!("Agent error: {e}"),
                  };

                  let _ = function_result_tx.send(FunctionResult {
                    id: call.id,
                    name: call.name,
                    response: json!({ "result": result_text }),
                  });

                  last_audio_time = Instant::now();
                  *state.status.lock().await = AppStatus::Active;
                  update_status(&app, &state, AppStatus::Active);
                }

                "read_agent_status" => {
                  let status_text = match agent.session_id() {
                    Some(sid) => format!("Agent session active: {sid}"),
                    None => "No active agent session".to_string(),
                  };

                  let _ = function_result_tx.send(FunctionResult {
                    id: call.id,
                    name: call.name,
                    response: json!({ "result": status_text }),
                  });
                }

                _ => {
                  log::warn!("Unknown function call: {call_name}");
                  let _ = function_result_tx.send(FunctionResult {
                    id: call.id,
                    name: call.name,
                    response: json!({ "error": format!("Unknown function: {call_name}") }),
                  });
                }
              }
            }
            None => {
              log::info!("Gemini function call stream ended");
              break;
            }
          }
        }

        // Silence timeout check
        _ = tokio::time::sleep(std::time::Duration::from_secs(1)) => {
          if last_audio_time.elapsed() > silence_timeout {
            log::info!("Silence timeout reached, ending session");
            break;
          }
        }
      }
    }

    // Step 10: Session ended, clean up
    drop(session_stop_tx); // signals the audio capture thread to stop

    // Store session ID in app state if available
    if let Some(sid) = agent.session_id() {
      *state.session_id.lock().await = Some(sid.to_string());
    }

    log::info!("Session ended, returning to wake word detection");
    *state.status.lock().await = AppStatus::Idle;
    update_status(&app, &state, AppStatus::Idle);
  }
}
