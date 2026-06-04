use async_trait::async_trait;
use serde_json::{json, Value};

use super::{Intent, IntentCtx};
use crate::system_actions;

pub struct OpenTerminalIntent;

#[async_trait]
impl Intent for OpenTerminalIntent {
  fn name(&self) -> &'static str {
    "open_terminal"
  }
  fn declaration(&self) -> Value {
    json!({
      "name": "open_terminal",
      "description": "Open a new Terminal window on macOS. Optionally run a command in it.",
      "parameters": {
        "type": "object",
        "properties": {
          "command": { "type": "string", "description": "Optional shell command to run in the new terminal window" },
          "directory": { "type": "string", "description": "Optional directory to cd into" }
        }
      }
    })
  }
  async fn execute(&self, args: Value, _ctx: &mut IntentCtx<'_>) -> Result<Value, String> {
    let cmd = args.get("command").and_then(|v| v.as_str());
    let dir = args.get("directory").and_then(|v| v.as_str());
    system_actions::open_terminal(cmd, dir)
      .await
      .map(|msg| json!({ "result": msg }))
  }
}

pub struct OpenAppIntent;

#[async_trait]
impl Intent for OpenAppIntent {
  fn name(&self) -> &'static str {
    "open_app"
  }
  fn declaration(&self) -> Value {
    json!({
      "name": "open_app",
      "description": "Launch an installed macOS DESKTOP application by name (e.g., 'Visual Studio Code', 'Figma', 'Slack'). Do NOT use for websites or web services — use open_browser_tab for those.",
      "parameters": {
        "type": "object",
        "properties": {
          "app_name": { "type": "string", "description": "The name of the macOS application" }
        },
        "required": ["app_name"]
      }
    })
  }
  async fn execute(&self, args: Value, _ctx: &mut IntentCtx<'_>) -> Result<Value, String> {
    let app_name = args.get("app_name").and_then(|v| v.as_str()).unwrap_or("");
    system_actions::open_app(app_name)
      .await
      .map(|msg| json!({ "result": msg }))
  }
}

pub struct StartClaudeSessionIntent;

#[async_trait]
impl Intent for StartClaudeSessionIntent {
  fn name(&self) -> &'static str {
    "start_claude_session"
  }
  fn declaration(&self) -> Value {
    json!({
      "name": "start_claude_session",
      "description": "Open a new interactive Claude Code chat session in a Terminal window.",
      "parameters": {
        "type": "object",
        "properties": {
          "directory": { "type": "string", "description": "Optional project directory" }
        }
      }
    })
  }
  async fn execute(&self, args: Value, _ctx: &mut IntentCtx<'_>) -> Result<Value, String> {
    let dir = args.get("directory").and_then(|v| v.as_str());
    system_actions::start_claude_session(dir)
      .await
      .map(|msg| json!({ "result": msg }))
  }
}

pub struct ReadBrowserIntent;

#[async_trait]
impl Intent for ReadBrowserIntent {
  fn name(&self) -> &'static str {
    "read_browser"
  }
  fn declaration(&self) -> Value {
    json!({
      "name": "read_browser",
      "description": "Read the user's CURRENT Google Chrome web page: the active tab's URL, title, and visible page text. Use for 'what am I looking at', 'summarize this page', 'read this page'. For reading a file on disk, use run_shell_command with cat instead.",
      "parameters": { "type": "object", "properties": {} }
    })
  }
  async fn execute(&self, _args: Value, _ctx: &mut IntentCtx<'_>) -> Result<Value, String> {
    let tab = system_actions::read_active_chrome().await?;
    let mut result = json!({ "url": tab.url, "title": tab.title });
    match tab.text {
      Some(text) => {
        result["text"] = json!(text);
      }
      None => {
        result["text"] = json!("");
        result["note"] = json!(
          "Page text is unavailable. Tell the user to enable Chrome menu: View > Developer > Allow JavaScript from Apple Events. Answer from the URL and title for now."
        );
      }
    }
    Ok(result)
  }
}

pub struct OpenBrowserTabIntent;

#[async_trait]
impl Intent for OpenBrowserTabIntent {
  fn name(&self) -> &'static str {
    "open_browser_tab"
  }
  fn declaration(&self) -> Value {
    json!({
      "name": "open_browser_tab",
      "description": "Open a new tab in Google Chrome, optionally navigating it to a website or running a search. Use for 'open a new tab', 'open github.com', 'open a new tab and search for X', 'pull up youtube'.",
      "parameters": {
        "type": "object",
        "properties": {
          "target": {
            "type": "string",
            "description": "Optional: a full URL, a bare domain like 'github.com', or a free-text search query. Omit for a blank new tab."
          }
        }
      }
    })
  }
  async fn execute(&self, args: Value, _ctx: &mut IntentCtx<'_>) -> Result<Value, String> {
    let target = args
      .get("target")
      .and_then(|v| v.as_str())
      .filter(|s| !s.trim().is_empty());
    system_actions::open_chrome_tab(target)
      .await
      .map(|msg| json!({ "result": msg }))
  }
}

pub struct NavigateBrowserIntent;

#[async_trait]
impl Intent for NavigateBrowserIntent {
  fn name(&self) -> &'static str {
    "navigate_browser"
  }
  fn declaration(&self) -> Value {
    json!({
      "name": "navigate_browser",
      "description": "Navigate the user's CURRENT Google Chrome tab to a website, in place (does NOT open a new tab). Use for 'go to X', 'open it here', 'navigate to X', 'take me to github.com'.",
      "parameters": {
        "type": "object",
        "properties": {
          "target": {
            "type": "string",
            "description": "A full URL, a bare domain like 'github.com', or a free-text search query."
          }
        },
        "required": ["target"]
      }
    })
  }
  async fn execute(&self, args: Value, _ctx: &mut IntentCtx<'_>) -> Result<Value, String> {
    let target = args.get("target").and_then(|v| v.as_str()).unwrap_or("");
    system_actions::navigate_chrome(target)
      .await
      .map(|msg| json!({ "result": msg }))
  }
}

pub struct CloseBrowserTabIntent;

#[async_trait]
impl Intent for CloseBrowserTabIntent {
  fn name(&self) -> &'static str {
    "close_browser_tab"
  }
  fn declaration(&self) -> Value {
    json!({
      "name": "close_browser_tab",
      "description": "Close the active tab in Google Chrome. Use for 'close this tab', 'close the current tab'.",
      "parameters": { "type": "object", "properties": {} }
    })
  }
  async fn execute(&self, _args: Value, _ctx: &mut IntentCtx<'_>) -> Result<Value, String> {
    system_actions::close_chrome_tab()
      .await
      .map(|msg| json!({ "result": msg }))
  }
}

pub struct RunShellCommandIntent;

#[async_trait]
impl Intent for RunShellCommandIntent {
  fn name(&self) -> &'static str {
    "run_shell_command"
  }
  fn declaration(&self) -> Value {
    json!({
      "name": "run_shell_command",
      "description": "Run a quick shell command and return the output. Use for ls, pwd, git status, cat, etc.",
      "parameters": {
        "type": "object",
        "properties": {
          "command": { "type": "string", "description": "The shell command to execute" },
          "directory": { "type": "string", "description": "Optional directory to run in" }
        },
        "required": ["command"]
      }
    })
  }
  async fn execute(&self, args: Value, _ctx: &mut IntentCtx<'_>) -> Result<Value, String> {
    let command = args.get("command").and_then(|v| v.as_str()).unwrap_or("");
    let dir = args.get("directory").and_then(|v| v.as_str());
    system_actions::run_shell_command(command, dir)
      .await
      .map(|output| json!({ "result": output }))
  }
}
