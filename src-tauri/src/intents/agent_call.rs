use async_trait::async_trait;
use serde_json::{json, Value};

use super::{Intent, IntentCtx};

pub struct SendToAgentIntent;

#[async_trait]
impl Intent for SendToAgentIntent {
  fn name(&self) -> &'static str {
    "send_to_agent"
  }
  fn declaration(&self) -> Value {
    json!({
      "name": "send_to_agent",
      "description": "Send a task prompt to the coding agent for execution",
      "parameters": {
        "type": "object",
        "properties": {
          "prompt": { "type": "string", "description": "The task description to send to the agent" }
        },
        "required": ["prompt"]
      }
    })
  }
  async fn execute(&self, args: Value, ctx: &mut IntentCtx<'_>) -> Result<Value, String> {
    let prompt = args.get("prompt").and_then(|v| v.as_str()).unwrap_or("");
    ctx
      .agent
      .send(prompt)
      .await
      .map(|text| json!({ "result": text }))
  }
}

pub struct ReadAgentStatusIntent;

#[async_trait]
impl Intent for ReadAgentStatusIntent {
  fn name(&self) -> &'static str {
    "read_agent_status"
  }
  fn declaration(&self) -> Value {
    json!({
      "name": "read_agent_status",
      "description": "Read the current status or result of the coding agent",
      "parameters": { "type": "object", "properties": {} }
    })
  }
  async fn execute(&self, _args: Value, ctx: &mut IntentCtx<'_>) -> Result<Value, String> {
    let text = match ctx.agent.session_id() {
      Some(sid) => format!("Agent session active: {}", sid),
      None => "No active agent session".to_string(),
    };
    Ok(json!({ "result": text }))
  }
}
