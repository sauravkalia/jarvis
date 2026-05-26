//! System-level actions that Jarvis can perform directly (no coding agent needed).
//! These handle opening apps, terminals, running quick commands, etc.

use std::process::Stdio;
use tokio::process::Command;

/// Open a new Terminal.app window, optionally running a command in it.
pub async fn open_terminal(command: Option<&str>, directory: Option<&str>) -> Result<String, String> {
  let script = match (command, directory) {
    (Some(cmd), Some(dir)) => format!(
      r#"tell application "Terminal"
        activate
        do script "cd {} && {}"
      end tell"#,
      shell_escape(dir),
      cmd
    ),
    (Some(cmd), None) => format!(
      r#"tell application "Terminal"
        activate
        do script "{}"
      end tell"#,
      cmd
    ),
    (None, Some(dir)) => format!(
      r#"tell application "Terminal"
        activate
        do script "cd {}"
      end tell"#,
      shell_escape(dir)
    ),
    (None, None) => r#"tell application "Terminal"
        activate
        do script ""
      end tell"#
      .to_string(),
  };

  run_osascript(&script).await?;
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
  let cmd = match directory {
    Some(dir) => format!("cd {} && claude", shell_escape(dir)),
    None => "claude".to_string(),
  };

  let script = format!(
    r#"tell application "Terminal"
      activate
      do script "{}"
    end tell"#,
    cmd
  );

  run_osascript(&script).await?;
  Ok("Claude Code session started in Terminal".to_string())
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
