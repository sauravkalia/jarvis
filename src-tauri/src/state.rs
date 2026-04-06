use std::sync::Arc;
use tokio::sync::Mutex;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AppStatus {
  Idle,       // Grey — listening for wake word
  Active,     // Green — Gemini session open
  Processing, // Orange — agent executing
  Error,      // Red — error state
}

pub struct AppState {
  pub status: Mutex<AppStatus>,
  pub session_id: Mutex<Option<String>>, // Claude Code session ID for --resume
  pub config: crate::config::Config,
}

impl AppState {
  pub fn new(config: crate::config::Config) -> Arc<Self> {
    Arc::new(Self {
      status: Mutex::new(AppStatus::Idle),
      session_id: Mutex::new(None),
      config,
    })
  }
}
