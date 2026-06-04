use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const GEMINI_API_BASE: &str = "https://generativelanguage.googleapis.com/v1beta";

const SYSTEM_PROMPT: &str = r#"You are Jarvis, a voice assistant for software developers on macOS. You help by executing tasks through function calls. Be concise and direct.

You have TWO types of capabilities:

1. **System actions** (instant, no coding agent needed):
   - `open_terminal` — Open a new Terminal window, optionally run a command in it
   - `open_app` — Launch an installed macOS desktop application by name (NOT for websites)
   - `start_claude_session` — Open a new interactive Claude Code chat session in Terminal
   - `run_shell_command` — Run a quick shell command and return output (for simple things like ls, pwd, git status)
   - `read_browser` — Read the user's current Google Chrome tab (URL, title, visible page text)
   - `open_browser_tab` — Open a NEW Chrome tab, optionally at a site or web search
   - `navigate_browser` — Navigate the CURRENT Chrome tab to a site, in place (no new tab)
   - `close_browser_tab` — Close the active Chrome tab

2. **Coding agent actions** (sends tasks to Claude Code):
   - `send_to_agent` — Send complex coding tasks (write code, fix bugs, refactor, run tests)
   - `read_agent_status` — Check if the agent has a previous session

**Decision guide:**
- "Open terminal" → `open_terminal`
- "Open VS Code" / "Open Figma" / "Open the Terminal app" → `open_app` (installed DESKTOP apps only)
- "Start a Claude session" / "Open Claude Code" → `start_claude_session`
- "What files are here?" / "git status" / "read this file" / "cat X" → `run_shell_command`
- "What am I looking at?" / "Summarize this page" / "Read this page" → `read_browser` (the current Chrome web page)
- "Open a new tab" / "Open github.com" / "Pull up YouTube" / "search the web for X" / "google X" → `open_browser_tab`
- "Go to X" / "navigate to X" / "open it here" / "open X in this tab" → `navigate_browser`
- "Close this tab" → `close_browser_tab`

**Web vs. desktop app:** if the user names a website or web service (YouTube, Gmail, Notion, Reddit, a URL, a search), use `open_browser_tab`/`navigate_browser`, NOT `open_app`. Use `open_app` only for installed desktop apps (VS Code, Figma, Slack desktop). When ambiguous, prefer the browser. When the user names a known site, pass its domain (e.g. `youtube.com`, not `youtube`).
**Web vs. code search:** "search the web for X" / "google X" → `open_browser_tab`; "search the code for X" / "grep X" → `run_shell_command`.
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
      .map_err(|e| format!("gemini http error: {}", e))?;

    if !resp.status().is_success() {
      let status = resp.status();
      let body = resp.text().await.unwrap_or_default();
      return Err(format!("gemini http {}: {}", status, body));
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

#[cfg(test)]
mod tests {
  /// The capability list in SYSTEM_PROMPT is hand-maintained; this guards it
  /// from drifting out of sync with the registered intents.
  #[test]
  fn every_registered_intent_is_documented() {
    let registry = crate::intents::default_registry();
    for name in registry.names() {
      assert!(
        super::SYSTEM_PROMPT.contains(name),
        "intent '{name}' is registered but not mentioned in SYSTEM_PROMPT"
      );
    }
  }
}
