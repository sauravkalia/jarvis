use serde_json::{json, Value};
use std::time::Duration;

pub const SYSTEM_PROMPT: &str = r#"You are Jarvis, a voice assistant for software developers on macOS. You help by executing tasks through function calls. Be concise and direct.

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

If the user's message is empty, garbled, or not an actionable request, do NOT call any function — just briefly say you didn't catch that or ask what they'd like.

Keep spoken replies short — one or two sentences. Speak in English only."#;

/// One tool/function call the model wants executed.
#[derive(Debug, Clone)]
pub struct ToolCall {
  pub id: String,
  pub name: String,
  pub args: Value,
}

#[derive(Debug)]
pub struct LlmResponse {
  pub text: Option<String>,
  pub calls: Vec<ToolCall>,
  /// The raw assistant message, to push back onto `messages` before tool results.
  pub assistant_message: Value,
}

/// OpenAI-compatible chat client. Works with Groq (default), Cerebras,
/// OpenRouter, or a local Ollama — switch by changing `base_url` / `model` /
/// `api_key` in config. Retries transient overloads so the brain doesn't
/// hard-fail after a couple of requests the way a rate-limited free tier does.
pub struct LlmClient {
  base_url: String,
  api_key: String,
  model: String,
  http: reqwest::Client,
}

impl LlmClient {
  pub fn new(base_url: impl Into<String>, api_key: impl Into<String>, model: impl Into<String>) -> Self {
    let http = reqwest::Client::builder()
      .timeout(Duration::from_secs(30))
      // reqwest sends no User-Agent by default; some provider edges (Groq's
      // included) 403 a missing/unknown UA, so set an explicit one.
      .user_agent("jarvis/0.1")
      .build()
      .expect("reqwest client build");
    Self {
      base_url: base_url.into(),
      api_key: api_key.into(),
      model: model.into(),
      http,
    }
  }

  /// Wrap the registry's intent declarations (`{name, description, parameters}`)
  /// into OpenAI tool format (`{type:"function", function:{...}}`).
  pub fn tools_from_declarations(declarations: &[Value]) -> Vec<Value> {
    declarations
      .iter()
      .map(|d| json!({ "type": "function", "function": d }))
      .collect()
  }

  /// Run one model turn over the OpenAI-format `messages`. Retries transient
  /// 429 / 5xx with backoff so a brief overload doesn't hard-fail the turn.
  pub async fn step(&self, messages: &[Value], tools: &[Value]) -> Result<LlmResponse, String> {
    let url = format!("{}/chat/completions", self.base_url);
    // Some models (Llama on Groq) occasionally emit a malformed tool call on
    // ambiguous/garbled input, which the provider rejects as 400
    // `tool_use_failed`. When that happens we retry once with tools disabled so
    // the model just replies in text instead of hard-failing the turn.
    let mut tool_choice = "auto";
    let mut tried_without_tools = false;
    let mut retries = 0u32; // transient (429/5xx) retry budget, separate from the tool fallback

    loop {
      let body = json!({
        "model": self.model,
        "messages": messages,
        "tools": tools,
        "tool_choice": tool_choice,
        "temperature": 0.2,
        "max_tokens": 512,
      });

      let resp = self
        .http
        .post(&url)
        .bearer_auth(&self.api_key)
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("llm http error: {e}"))?;

      let status = resp.status();
      if status.is_success() {
        let v: Value = resp.json().await.map_err(|e| format!("llm json parse: {e}"))?;
        return parse_response(&v);
      }

      let body_text = resp.text().await.unwrap_or_default();

      if status.as_u16() == 400 && body_text.contains("tool_use_failed") && !tried_without_tools {
        log::warn!("llm tool_use_failed; retrying without forced tools");
        tool_choice = "none";
        tried_without_tools = true;
        continue;
      }

      let retryable = status.as_u16() == 429 || status.is_server_error();
      if retryable && retries < 3 {
        retries += 1;
        let backoff = Duration::from_millis(400 * retries as u64);
        log::warn!("llm {} (transient retry {}/3); retrying in {:?}", status, retries, backoff);
        tokio::time::sleep(backoff).await;
        continue;
      }

      return Err(format!("llm http {}: {}", status, body_text));
    }
  }
}

fn parse_response(v: &Value) -> Result<LlmResponse, String> {
  let msg = v.pointer("/choices/0/message").ok_or_else(|| {
    format!(
      "llm response missing choices[0].message: {}",
      serde_json::to_string(v).unwrap_or_default()
    )
  })?;

  let text = msg
    .get("content")
    .and_then(|c| c.as_str())
    .map(|s| s.trim())
    .filter(|s| !s.is_empty())
    .map(|s| s.to_string());

  let mut calls = Vec::new();
  if let Some(tcs) = msg.get("tool_calls").and_then(|t| t.as_array()) {
    for tc in tcs {
      let id = tc.get("id").and_then(|i| i.as_str()).unwrap_or("").to_string();
      let func = tc.get("function");
      let name = func
        .and_then(|f| f.get("name"))
        .and_then(|n| n.as_str())
        .unwrap_or("")
        .to_string();
      let args_str = func
        .and_then(|f| f.get("arguments"))
        .and_then(|a| a.as_str())
        .unwrap_or("{}");
      let args = serde_json::from_str(args_str).unwrap_or_else(|_| json!({}));
      calls.push(ToolCall { id, name, args });
    }
  }

  Ok(LlmResponse {
    text,
    calls,
    assistant_message: msg.clone(),
  })
}

#[cfg(test)]
mod tests {
  use super::*;

  /// The capability list in SYSTEM_PROMPT is hand-maintained; this guards it
  /// from drifting out of sync with the registered intents.
  #[test]
  fn every_registered_intent_is_documented() {
    let registry = crate::intents::default_registry();
    for name in registry.names() {
      assert!(
        SYSTEM_PROMPT.contains(name),
        "intent '{name}' is registered but not mentioned in SYSTEM_PROMPT"
      );
    }
  }

  #[test]
  fn parse_openai_tool_call() {
    let v = json!({
      "choices": [{
        "message": {
          "role": "assistant",
          "content": null,
          "tool_calls": [{
            "id": "call_1",
            "type": "function",
            "function": { "name": "open_browser_tab", "arguments": "{\"target\":\"github.com\"}" }
          }]
        }
      }]
    });
    let r = parse_response(&v).unwrap();
    assert!(r.text.is_none());
    assert_eq!(r.calls.len(), 1);
    assert_eq!(r.calls[0].name, "open_browser_tab");
    assert_eq!(r.calls[0].args["target"], "github.com");
  }

  #[test]
  fn parse_openai_plain_text() {
    let v = json!({ "choices": [{ "message": { "role": "assistant", "content": "Done." } }] });
    let r = parse_response(&v).unwrap();
    assert_eq!(r.text.as_deref(), Some("Done."));
    assert!(r.calls.is_empty());
  }
}
