use crate::config::AgentConfig;
use serde::Deserialize;
use std::path::PathBuf;
use std::process::Stdio;
use tokio::process::Command;

#[derive(Debug, Deserialize)]
pub struct AgentResponse {
  pub result: Option<String>,
  pub session_id: Option<String>,
  pub is_error: Option<bool>,
}

pub struct AgentManager {
  config: AgentConfig,
  session_id: Option<String>,
  cwd: PathBuf,
}

const DEFAULT_MAX_CHARS: usize = 4000;

impl AgentManager {
  /// Create a new AgentManager. Uses `config.cwd` if non-empty, otherwise `launch_dir`.
  pub fn new(config: AgentConfig, launch_dir: PathBuf) -> Self {
    let cwd = if config.cwd.is_empty() {
      launch_dir
    } else {
      PathBuf::from(&config.cwd)
    };
    Self {
      config,
      session_id: None,
      cwd,
    }
  }

  /// Send a prompt to the agent subprocess and return the result text.
  pub async fn send(&mut self, prompt: &str) -> Result<String, String> {
    let mut cmd = Command::new(&self.config.command);
    cmd.current_dir(&self.cwd);
    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::piped());

    // Add configured args
    for arg in &self.config.args {
      cmd.arg(arg);
    }

    // Add the prompt
    cmd.arg(prompt);

    // Resume session if we have one and config allows it
    if self.config.resume {
      if let Some(ref sid) = self.session_id {
        cmd.arg("--resume");
        cmd.arg(sid);
      }
    }

    // Add allowed tools
    for tool in &self.config.allowed_tools {
      cmd.arg("--allowedTools");
      cmd.arg(tool);
    }

    log::info!("Spawning agent: {} {:?}", self.config.command, cmd.as_std().get_args().collect::<Vec<_>>());

    // Timeout after 120 seconds to prevent hanging
    let output = tokio::time::timeout(
      std::time::Duration::from_secs(120),
      cmd.output(),
    )
    .await
    .map_err(|_| "Agent process timed out after 120s".to_string())?
    .map_err(|e| format!("Failed to spawn agent process: {e}"))?;

    if !output.status.success() {
      let stderr = String::from_utf8_lossy(&output.stderr);
      return Err(format!(
        "Agent process exited with {}: {}",
        output.status, stderr
      ));
    }

    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    log::info!("Agent exited with status: {}", output.status);
    if !stderr.is_empty() {
      log::debug!("Agent stderr: {}", &stderr[..stderr.len().min(500)]);
    }
    log::debug!("Agent stdout (first 500 chars): {}", &stdout[..stdout.len().min(500)]);

    // Try to parse as JSON AgentResponse
    if let Ok(resp) = serde_json::from_str::<AgentResponse>(&stdout) {
      if let Some(sid) = resp.session_id {
        self.session_id = Some(sid);
      }
      if resp.is_error == Some(true) {
        return Err(resp.result.unwrap_or_else(|| "Unknown agent error".into()));
      }
      let text = resp.result.unwrap_or_default();
      Ok(Self::truncate_response(&text, DEFAULT_MAX_CHARS))
    } else {
      // Not JSON — return raw stdout (e.g. echo-based agents)
      Ok(Self::truncate_response(&stdout, DEFAULT_MAX_CHARS))
    }
  }

  /// Truncate a response to `max_chars`, appending a note if truncated.
  pub fn truncate_response(response: &str, max_chars: usize) -> String {
    if response.len() <= max_chars {
      response.to_string()
    } else {
      let truncated = &response[..max_chars];
      format!("{truncated}\n\n[truncated — full output in terminal]")
    }
  }

  /// Get the current session ID, if any.
  pub fn session_id(&self) -> Option<&str> {
    self.session_id.as_deref()
  }
}
