pub mod agent_call;
pub mod system;

use async_trait::async_trait;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;

use crate::agent::AgentManager;

pub struct IntentCtx<'a> {
  pub agent: &'a mut AgentManager,
}

#[async_trait]
pub trait Intent: Send + Sync {
  fn name(&self) -> &'static str;
  fn declaration(&self) -> Value;
  async fn execute(&self, args: Value, ctx: &mut IntentCtx<'_>) -> Result<Value, String>;
}

pub struct IntentRegistry {
  intents: Vec<Arc<dyn Intent>>,
  by_name: HashMap<&'static str, usize>,
}

impl IntentRegistry {
  pub fn new() -> Self {
    Self {
      intents: Vec::new(),
      by_name: HashMap::new(),
    }
  }

  pub fn register(&mut self, intent: Arc<dyn Intent>) {
    let name = intent.name();
    if self.by_name.contains_key(name) {
      log::warn!("intent '{}' already registered; ignoring duplicate", name);
      return;
    }
    self.by_name.insert(name, self.intents.len());
    self.intents.push(intent);
  }

  pub fn declarations(&self) -> Vec<Value> {
    self.intents.iter().map(|i| i.declaration()).collect()
  }

  pub fn get(&self, name: &str) -> Option<&Arc<dyn Intent>> {
    self.by_name.get(name).map(|&i| &self.intents[i])
  }

  pub fn names(&self) -> Vec<&'static str> {
    self.intents.iter().map(|i| i.name()).collect()
  }
}

impl Default for IntentRegistry {
  fn default() -> Self {
    Self::new()
  }
}

pub fn default_registry() -> IntentRegistry {
  let mut r = IntentRegistry::new();
  r.register(Arc::new(system::OpenTerminalIntent));
  r.register(Arc::new(system::OpenAppIntent));
  r.register(Arc::new(system::StartClaudeSessionIntent));
  r.register(Arc::new(system::RunShellCommandIntent));
  r.register(Arc::new(system::ReadBrowserIntent));
  r.register(Arc::new(system::OpenBrowserTabIntent));
  r.register(Arc::new(system::NavigateBrowserIntent));
  r.register(Arc::new(system::CloseBrowserTabIntent));
  r.register(Arc::new(agent_call::SendToAgentIntent));
  r.register(Arc::new(agent_call::ReadAgentStatusIntent));
  r
}
