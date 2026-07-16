use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const GEMINI_API_BASE: &str = "https://generativelanguage.googleapis.com/v1beta";

/// Maps LLM errors to friendly, speakable messages for the user.
/// The raw error is logged; only the friendly message is returned to the voice pipeline.
pub fn map_error_to_friendly(error: &str, status: Option<u16>) -> String {
    // Check for specific status codes
    if let Some(code) = status {
        return match code {
            429 => "Sorry, I'm getting too many requests right now. Please try again in a moment.".into(),
            500 => "Sorry, my brain isn't responding right now. Please try again.".into(),
            502 | 503 | 504 => "Sorry, the service is temporarily unavailable. Please try again shortly.".into(),
            _ if code >= 500 => "Sorry, there seems to be a server issue. Please try again.".into(),
            _ => "Sorry, something went wrong talking to my brain. Please try again.".into(),
        };
    }

    // Network-level errors (no status code) - lowercase for case-insensitive matching
    let e = error.to_lowercase();
    if e.contains("connection refused")
        || e.contains("timeout")
        || e.contains("network")
        || e.contains("dns")
        || e.contains("offline")
    {
        return "Sorry, I can't reach the server right now. Please check your connection and try again.".into();
    }

    // Default: return the original error (will be logged, not spoken)
    error.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_error_mapping_429() {
        let friendly = map_error_to_friendly("gemini http 429: Too Many Requests", Some(429));
        assert!(friendly.contains("too many requests") || friendly.contains("try again"));
    }

    #[test]
    fn test_error_mapping_500() {
        let friendly = map_error_to_friendly("gemini http 500: Internal Server Error", Some(500));
        assert!(friendly.contains("brain") || friendly.contains("try again"));
    }

    #[test]
    fn test_error_mapping_5xx() {
        let friendly = map_error_to_friendly("gemini http 502: Bad Gateway", Some(502));
        assert!(friendly.contains("temporarily unavailable") || friendly.contains("try again"));
    }

    #[test]
    fn test_error_mapping_network_error() {
        let friendly = map_error_to_friendly("gemini http error: connection timeout", None);
        assert!(friendly.contains("can't reach") || friendly.contains("connection"));
    }

    #[test]
    fn test_error_mapping_unknown() {
        let friendly = map_error_to_friendly("gemini http 404: Not Found", Some(404));
        // Should NOT pass through raw error for non-429/5xx codes
        assert!(!friendly.contains("404"));
        assert!(!friendly.contains("Not Found"));
        assert!(friendly.contains("try again"));
    }

    #[test]
    fn test_error_mapping_no_body_leak_5xx() {
        // Raw body with sensitive info must not appear in friendly message
        let friendly = map_error_to_friendly(
            "gemini http 500: secret-internal-details",
            Some(500),
        );
        assert!(!friendly.contains("secret-internal-details"));
        assert!(!friendly.contains("500"));
    }

    #[test]
    fn test_error_mapping_no_body_leak_404() {
        // Raw body must not appear for 404 either
        let friendly = map_error_to_friendly(
            "gemini http 404: {\"error\": \"resource not found\"}",
            Some(404),
        );
        assert!(!friendly.contains("resource not found"));
        assert!(!friendly.contains("404"));
    }

    #[test]
    fn test_error_mapping_case_insensitive_network() {
        // Network errors with capital letters should still be caught
        let friendly = map_error_to_friendly("gemini http error: Connection Refused", None);
        assert!(friendly.contains("can't reach") || friendly.contains("connection"));

        let friendly2 = map_error_to_friendly("gemini http error: Timeout", None);
        assert!(friendly2.contains("can't reach") || friendly2.contains("connection"));
    }
}

const SYSTEM_PROMPT: &str = r#"You are Jarvis, a voice assistant for software developers on macOS. You help by executing tasks through function calls. Be concise and direct.

You have TWO types of capabilities:

1. **System actions** (instant, no coding agent needed):
   - `open_terminal` — Open a new Terminal window, optionally run a command in it
   - `open_app` — Launch any macOS application by name
   - `start_claude_session` — Open a new interactive Claude Code chat session in Terminal
   - `run_shell_command` — Run a quick shell command and return output (for simple things like ls, pwd, git status)

2. **Coding agent actions** (sends tasks to Claude Code):
   - `send_to_agent` — Send complex coding tasks (write code, fix bugs, refactor, run tests)
   - `read_agent_status` — Check if the agent has a previous session

**Decision guide:**
- "Open terminal" → use `open_terminal`
- "Open VS Code" / "Open Slack" → use `open_app`
- "Start a Claude session" / "Open Claude Code" → use `start_claude_session`
- "What files are here?" / "git status" → use `run_shell_command`
- "Fix the login bug" / "Write a React component" / "Run the tests" → use `send_to_agent`

Always prefer system actions for simple tasks. Only use send_to_agent for actual coding work.

Keep spoken replies short — one or two sentences. Speak in English only."#;

#[derive(Debug, Clone)]
pub struct FunctionCall {
  pub name: String,
  pub args: Value,
}

#[derive(Debug, Clone)]
pub struct FunctionResult {
  pub name: String,
  pub response: Value,
}

#[derive(Debug, Clone)]
pub struct StepResponse {
  pub text: Option<String>,
  pub calls: Vec<FunctionCall>,
  /// The model's turn, ready to push onto history before sending tool results back.
  pub model_turn: Turn,
}

/// One turn in the conversation, in Gemini's `contents[]` format.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Turn(pub Value);

impl Turn {
  pub fn user_text(text: impl Into<String>) -> Self {
    Turn(json!({
      "role": "user",
      "parts": [{ "text": text.into() }]
    }))
  }

  pub fn model_parts(parts: Vec<Value>) -> Self {
    Turn(json!({
      "role": "model",
      "parts": parts
    }))
  }

  pub fn tool_results(results: &[FunctionResult]) -> Self {
    let parts: Vec<Value> = results
      .iter()
      .map(|r| {
        json!({
          "functionResponse": {
            "name": r.name,
            "response": r.response,
          }
        })
      })
      .collect();
    Turn(json!({
      "role": "user",
      "parts": parts
    }))
  }
}

pub struct GeminiClient {
  api_key: String,
  model: String,
  http: reqwest::Client,
}

impl GeminiClient {
  pub fn new(api_key: impl Into<String>, model: impl Into<String>) -> Self {
    let http = reqwest::Client::builder()
      .timeout(std::time::Duration::from_secs(30))
      .build()
      .expect("reqwest client build");
    Self { api_key: api_key.into(), model: model.into(), http }
  }

  /// Run one model turn against the given conversation history.
  /// `declarations` is the list of function declarations from `IntentRegistry::declarations()`.
  /// Returns text + any function calls the model wants executed.
  pub async fn step(
    &self,
    history: &[Turn],
    declarations: &[Value],
  ) -> Result<StepResponse, String> {
    let url = format!(
      "{}/models/{}:generateContent?key={}",
      GEMINI_API_BASE, self.model, self.api_key
    );

    let body = json!({
      "contents": history.iter().map(|t| &t.0).collect::<Vec<_>>(),
      "systemInstruction": { "parts": [{ "text": SYSTEM_PROMPT }] },
      "tools": [{ "functionDeclarations": declarations }],
      "generationConfig": {
        "temperature": 0.2,
        "maxOutputTokens": 256,
      }
    });

    let resp = self
      .http
      .post(&url)
      .json(&body)
      .send()
      .await
      .map_err(|e| {
        let raw = format!("gemini http error: {}", e);
        log::warn!("LLM request failed: {}", raw);
        map_error_to_friendly(&raw, None)
      })?;

    if !resp.status().is_success() {
      let status = resp.status();
      let body = resp.text().await.unwrap_or_default();
      let raw = format!("gemini http {}: {}", status, body);
      log::warn!("LLM request failed: {}", raw);
      return Err(map_error_to_friendly(&raw, Some(status.as_u16())));
    }

    let v: Value = resp.json().await.map_err(|e| format!("gemini json parse: {}", e))?;
    parse_response(&v)
  }
}

fn parse_response(v: &Value) -> Result<StepResponse, String> {
  let parts = v
    .pointer("/candidates/0/content/parts")
    .and_then(|p| p.as_array())
    .ok_or_else(|| {
      format!(
        "gemini response missing candidates[0].content.parts: {}",
        serde_json::to_string(v).unwrap_or_default()
      )
    })?;

  let mut text_buf = String::new();
  let mut calls = Vec::new();
  let mut model_parts: Vec<Value> = Vec::with_capacity(parts.len());

  for part in parts {
    if let Some(t) = part.get("text").and_then(|t| t.as_str()) {
      if !text_buf.is_empty() {
        text_buf.push(' ');
      }
      text_buf.push_str(t);
      model_parts.push(part.clone());
    } else if let Some(fc) = part.get("functionCall") {
      let name = fc.get("name").and_then(|n| n.as_str()).unwrap_or("").to_string();
      let args = fc.get("args").cloned().unwrap_or(json!({}));
      calls.push(FunctionCall { name, args });
      model_parts.push(part.clone());
    }
  }

  Ok(StepResponse {
    text: if text_buf.is_empty() { None } else { Some(text_buf) },
    calls,
    model_turn: Turn::model_parts(model_parts),
  })
}
