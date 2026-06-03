//! System-level actions that Jarvis can perform directly (no coding agent needed).
//! These handle opening apps, terminals, running quick commands, etc.

use std::process::Stdio;
use tokio::process::Command;

/// Open a new Terminal.app window, optionally running a command in it.
pub async fn open_terminal(command: Option<&str>, directory: Option<&str>) -> Result<String, String> {
  let body = match (command, directory) {
    (Some(cmd), Some(dir)) => format!("cd {} && {}", shell_escape(dir), cmd),
    (Some(cmd), None) => cmd.to_string(),
    (None, Some(dir)) => format!("cd {}", shell_escape(dir)),
    (None, None) => String::new(),
  };

  run_osascript(&terminal_script(&body)).await?;
  Ok("Terminal window opened".to_string())
}

/// Launch a macOS application by name.
pub async fn open_app(app_name: &str) -> Result<String, String> {
  let output = Command::new("open")
    .arg("-a")
    .arg(app_name)
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .output()
    .await
    .map_err(|e| format!("Failed to open app: {e}"))?;

  if output.status.success() {
    Ok(format!("Opened {}", app_name))
  } else {
    let stderr = String::from_utf8_lossy(&output.stderr);
    Err(format!("Failed to open {}: {}", app_name, stderr.trim()))
  }
}

/// Open an interactive Claude Code session in a new Terminal window.
pub async fn start_claude_session(directory: Option<&str>) -> Result<String, String> {
  let body = match directory {
    Some(dir) => format!("cd {} && claude", shell_escape(dir)),
    None => "claude".to_string(),
  };

  run_osascript(&terminal_script(&body)).await?;
  Ok("Claude Code session started in Terminal".to_string())
}

/// Build an AppleScript that opens `body` in exactly ONE Terminal window,
/// whether Terminal is already running or cold.
///
/// The bug this fixes: calling `activate` while Terminal is cold launches it
/// (opening its own default window) and the subsequent `do script` then adds a
/// *second* window. When cold we instead reuse the freshly-launched window via
/// `in front window`; when already running we open one clean new window.
fn terminal_script(body: &str) -> String {
  format!(
    r#"tell application "Terminal"
  if it is running then
    do script "{b}"
    activate
  else
    activate
    delay 0.5
    do script "{b}" in front window
  end if
end tell"#,
    b = body
  )
}

/// Run a quick shell command and return its output.
pub async fn run_shell_command(command: &str, directory: Option<&str>) -> Result<String, String> {
  let mut cmd = Command::new("sh");
  cmd.arg("-c").arg(command);
  cmd.stdout(Stdio::piped());
  cmd.stderr(Stdio::piped());

  if let Some(dir) = directory {
    cmd.current_dir(dir);
  }

  let output = tokio::time::timeout(
    std::time::Duration::from_secs(30),
    cmd.output(),
  )
  .await
  .map_err(|_| "Command timed out after 30s".to_string())?
  .map_err(|e| format!("Failed to run command: {e}"))?;

  let stdout = String::from_utf8_lossy(&output.stdout).to_string();
  let stderr = String::from_utf8_lossy(&output.stderr).to_string();

  if output.status.success() {
    let result = if stdout.is_empty() { "(no output)" } else { &stdout };
    // Truncate to 2000 chars for voice summary
    Ok(result.chars().take(2000).collect())
  } else {
    Err(format!("Command failed: {}", if stderr.is_empty() { &stdout } else { &stderr }))
  }
}

/// Helper: run an AppleScript via osascript.
async fn run_osascript(script: &str) -> Result<String, String> {
  let output = Command::new("osascript")
    .arg("-e")
    .arg(script)
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .output()
    .await
    .map_err(|e| format!("Failed to run osascript: {e}"))?;

  if output.status.success() {
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
  } else {
    let stderr = String::from_utf8_lossy(&output.stderr);
    Err(format!("AppleScript error: {}", stderr.trim()))
  }
}

/// Simple shell escaping for paths in AppleScript strings.
fn shell_escape(s: &str) -> String {
  s.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(test)]
mod tests {
  use super::*;

  /// Regression guard for the "one command opens N Terminal windows" bug:
  /// when Terminal is cold, `activate` launches it (default window) and a
  /// following `do script` adds a SECOND window. The builder must gate on the
  /// running state and reuse the launch window when cold.
  #[test]
  fn terminal_script_reuses_window_when_cold() {
    let s = terminal_script("echo hi");
    // running-state gate present
    assert!(s.contains("if it is running"), "missing running-state gate:\n{s}");
    // cold branch reuses the freshly-launched window instead of adding one
    assert!(
      s.contains(r#"do script "echo hi" in front window"#),
      "cold branch must reuse the launch window:\n{s}"
    );
    // warm branch opens one clean new window
    assert!(
      s.contains("do script \"echo hi\"\n"),
      "warm branch must open a new window:\n{s}"
    );
  }
}
