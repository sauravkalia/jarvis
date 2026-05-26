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
      "description": "Launch a macOS application by name (e.g., 'Visual Studio Code', 'Slack', 'Safari').",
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
