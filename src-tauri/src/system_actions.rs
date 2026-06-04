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

/// A snapshot of the user's active Google Chrome tab.
pub struct ChromeTab {
  pub url: String,
  pub title: String,
  /// Visible page text, or `None` when Chrome's "Allow JavaScript from Apple
  /// Events" toggle is off (URL/title still work without it).
  pub text: Option<String>,
}

const CHROME_SEP: &str = "<<<JVSEP>>>";
const CHROME_NOJS: &str = "<<<NOJS>>>";
const CHROME_TEXT_CAP: usize = 6000; // chars — enough to summarise, keeps tokens sane

const CHROME_READ_SCRIPT: &str = r#"if application "Google Chrome" is not running then
  return "ERROR::Chrome is not running"
end if
tell application "Google Chrome"
  if (count of windows) is 0 then return "ERROR::No Chrome window is open"
  set theURL to URL of active tab of front window
  set theTitle to title of active tab of front window
  set theText to "<<<NOJS>>>"
  try
    set theText to (execute active tab of front window javascript "document.body.innerText")
  end try
  return theURL & "<<<JVSEP>>>" & theTitle & "<<<JVSEP>>>" & theText
end tell"#;

/// Read the URL, title, and visible text of the active Google Chrome tab.
/// Requires Automation permission for Chrome; page text additionally requires
/// Chrome ▸ View ▸ Developer ▸ "Allow JavaScript from Apple Events".
pub async fn read_active_chrome() -> Result<ChromeTab, String> {
  let out = run_osascript(CHROME_READ_SCRIPT).await?;
  parse_chrome_output(&out)
}

fn parse_chrome_output(out: &str) -> Result<ChromeTab, String> {
  let out = out.trim();
  if let Some(err) = out.strip_prefix("ERROR::") {
    return Err(err.trim().to_string());
  }
  // splitn(3): the page text is the third field and may itself contain the
  // separator string — keep it intact rather than splitting/truncating on it.
  let parts: Vec<&str> = out.splitn(3, CHROME_SEP).collect();
  if parts.len() < 3 {
    return Err(format!("unexpected Chrome read response: {out}"));
  }
  let raw_text = parts[2].trim();
  let text = if raw_text == CHROME_NOJS || raw_text.is_empty() {
    None
  } else {
    Some(raw_text.chars().take(CHROME_TEXT_CAP).collect())
  };
  Ok(ChromeTab {
    url: parts[0].trim().to_string(),
    title: parts[1].trim().to_string(),
    text,
  })
}

/// Open a new tab in Google Chrome, optionally navigating it to `target`
/// (a full URL, a bare domain, or a free-text search query).
pub async fn open_chrome_tab(target: Option<&str>) -> Result<String, String> {
  let url = target.map(normalize_target);
  let make = match &url {
    Some(u) => format!("make new tab with properties {{URL:\"{}\"}}", shell_escape(u)),
    None => "make new tab".to_string(),
  };
  let script = format!(
    r#"tell application "Google Chrome"
  activate
  if (count of windows) is 0 then make new window
  tell front window to {make}
end tell"#,
    make = make
  );
  run_osascript(&script).await?;
  Ok(match url {
    Some(u) => format!("Opened {u} in a new Chrome tab"),
    None => "Opened a new Chrome tab".to_string(),
  })
}

/// Navigate the active Google Chrome tab to `target` (in place, no new tab).
pub async fn navigate_chrome(target: &str) -> Result<String, String> {
  let url = normalize_target(target);
  let script = format!(
    r#"if application "Google Chrome" is not running then
  return "ERROR::Chrome is not running"
end if
tell application "Google Chrome"
  if (count of windows) is 0 then return "ERROR::No Chrome window is open"
  set URL of active tab of front window to "{}"
  activate
end tell"#,
    shell_escape(&url)
  );
  let out = run_osascript(&script).await?;
  if let Some(err) = out.trim().strip_prefix("ERROR::") {
    return Err(err.trim().to_string());
  }
  Ok(format!("Navigated to {url}"))
}

/// Close the active tab in Google Chrome's front window.
pub async fn close_chrome_tab() -> Result<String, String> {
  let script = r#"if application "Google Chrome" is not running then
  return "ERROR::Chrome is not running"
end if
tell application "Google Chrome"
  if (count of windows) is 0 then return "ERROR::No Chrome window is open"
  close active tab of front window
end tell"#;
  let out = run_osascript(script).await?;
  if let Some(err) = out.trim().strip_prefix("ERROR::") {
    return Err(err.trim().to_string());
  }
  Ok("Closed the current Chrome tab".to_string())
}

/// Turn a spoken target into a URL. Real http(s) URLs pass through (validated);
/// host-like tokens (`github.com`, `localhost:3000`, `192.168.0.1`, `youtube`)
/// become a navigable URL with a sensible scheme; everything else, and any
/// foreign scheme (`chrome://`, `file://`, …), becomes a Google search.
/// Going through `url::Url` also normalises IDN→punycode and strips control
/// characters, so nothing malformed reaches AppleScript.
fn normalize_target(target: &str) -> String {
  let t = target.trim();
  if t.is_empty() {
    return search_url("");
  }

  // Explicit http(s) URL — trust it if it parses, else search the literal.
  if t.starts_with("http://") || t.starts_with("https://") {
    return match url::Url::parse(t) {
      Ok(u) => u.to_string(),
      Err(_) => search_url(t),
    };
  }

  // A non-http(s) scheme (chrome://, file://, javascript:, mailto:, …) is not
  // something we navigate to from voice — search the literal text instead.
  if has_explicit_scheme(t) {
    return search_url(t);
  }

  // A single host-like token → navigate; anything else → web search.
  if !t.contains(char::is_whitespace) {
    if let Some(url) = host_candidate(t) {
      return url;
    }
  }
  search_url(t)
}

fn search_url(query: &str) -> String {
  let q: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
  format!("https://www.google.com/search?q={q}")
}

/// True if `t` begins with a non-http(s) URL scheme we should NOT navigate to
/// (chrome://, file://, javascript:, mailto:, …). Deliberately does NOT fire for
/// `host:port` (e.g. `localhost:3000`), where the colon precedes a port.
fn has_explicit_scheme(t: &str) -> bool {
  let scheme_like = |s: &str| {
    let b = s.as_bytes();
    !b.is_empty()
      && b[0].is_ascii_alphabetic()
      && b.iter().all(|&c| c.is_ascii_alphanumeric() || c == b'+' || c == b'-' || c == b'.')
  };
  // Hierarchical scheme: chrome://, file://
  if let Some(idx) = t.find("://") {
    return scheme_like(&t[..idx]);
  }
  // Opaque scheme: mailto:x, javascript:alert(1). A trailing all-digit part is a
  // port (host:port), not a scheme.
  if let Some(idx) = t.find(':') {
    let (scheme, rest) = (&t[..idx], &t[idx + 1..]);
    let rest_is_port = !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit());
    return scheme_like(scheme) && !rest_is_port;
  }
  false
}

/// Resolve a single host-like token to a navigable URL, or `None` if it looks
/// more like free text (a bare number, a filename-ish all-numeric TLD, etc.).
fn host_candidate(t: &str) -> Option<String> {
  let host_part = t.split('/').next().unwrap_or(t);
  let bare_host = host_part.split(':').next().unwrap_or(host_part);
  let is_localhost = bare_host.eq_ignore_ascii_case("localhost");
  let has_port = host_part.contains(':');
  let has_dot = bare_host.contains('.');

  // A token of only digits and dots is a number ("3.14") — not a site — unless
  // it is a valid 4-octet IPv4 address. (url::Url would otherwise parse "3.14"
  // as the IPv4 shorthand 3.0.0.14.)
  if bare_host.chars().all(|c| c.is_ascii_digit() || c == '.')
    && bare_host.parse::<std::net::Ipv4Addr>().is_err()
  {
    return None;
  }

  // Bare single word ("youtube", "reddit") → assume a .com site.
  let candidate = if !has_dot && !is_localhost && !has_port {
    let brandlike = bare_host.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
      && bare_host.chars().any(|c| c.is_ascii_alphabetic());
    if brandlike {
      format!("{t}.com")
    } else {
      return None; // weird dotless token → let the caller search
    }
  } else {
    t.to_string()
  };

  // Local / private endpoints overwhelmingly speak http and have no TLS cert.
  let scheme = if is_localhost
    || has_port
    || bare_host.ends_with(".local")
    || is_private_ip(bare_host)
  {
    "http"
  } else {
    "https"
  };

  match url::Url::parse(&format!("{scheme}://{candidate}")) {
    Ok(u) if u.host().is_some() => {
      // Reject things like "3.14" or "v1.2": a domain whose final label is all
      // digits is almost certainly a number, not a site (real IPs parse as Host::Ipv4).
      if let Some(url::Host::Domain(d)) = u.host() {
        if d.rsplit('.').next().is_some_and(|last| last.chars().all(|c| c.is_ascii_digit())) {
          return None;
        }
      }
      Some(u.to_string())
    }
    _ => None,
  }
}

fn is_private_ip(host: &str) -> bool {
  host
    .parse::<std::net::Ipv4Addr>()
    .map(|ip| ip.is_private() || ip.is_loopback() || ip.is_link_local())
    .unwrap_or(false)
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

  #[test]
  fn parse_chrome_output_with_text() {
    let raw = "https://example.com<<<JVSEP>>>Example Domain<<<JVSEP>>>Hello world body text";
    let t = parse_chrome_output(raw).unwrap();
    assert_eq!(t.url, "https://example.com");
    assert_eq!(t.title, "Example Domain");
    assert_eq!(t.text.as_deref(), Some("Hello world body text"));
  }

  #[test]
  fn parse_chrome_output_js_blocked_yields_none() {
    let raw = "https://example.com<<<JVSEP>>>Example<<<JVSEP>>><<<NOJS>>>";
    let t = parse_chrome_output(raw).unwrap();
    assert_eq!(t.url, "https://example.com");
    assert!(t.text.is_none(), "blocked JS must yield no text, not the sentinel");
  }

  #[test]
  fn parse_chrome_output_propagates_error() {
    assert!(parse_chrome_output("ERROR::Chrome is not running").is_err());
  }

  #[test]
  fn normalize_target_validated_http_url_passes() {
    assert_eq!(normalize_target("https://x.com/a?b=1"), "https://x.com/a?b=1");
  }

  #[test]
  fn normalize_target_bare_domain_gets_https() {
    assert_eq!(normalize_target("github.com"), "https://github.com/");
    assert_eq!(normalize_target(" github.com/rust-lang "), "https://github.com/rust-lang");
  }

  #[test]
  fn normalize_target_bare_word_assumes_dotcom() {
    assert_eq!(normalize_target("youtube"), "https://youtube.com/");
  }

  #[test]
  fn normalize_target_localhost_and_lan_use_http() {
    assert_eq!(normalize_target("localhost"), "http://localhost/");
    assert_eq!(normalize_target("localhost:3000"), "http://localhost:3000/");
    assert_eq!(normalize_target("192.168.1.1"), "http://192.168.1.1/");
  }

  #[test]
  fn normalize_target_numbers_and_foreign_schemes_search() {
    assert!(normalize_target("3.14").contains("google.com/search"));
    assert!(normalize_target("chrome://settings").contains("google.com/search"));
  }

  #[test]
  fn normalize_target_free_text_searches() {
    assert_eq!(
      normalize_target("rust async book"),
      "https://www.google.com/search?q=rust+async+book"
    );
  }

  #[test]
  fn parse_chrome_output_keeps_sentinel_in_page_text() {
    let raw = "https://e.com<<<JVSEP>>>Title<<<JVSEP>>>before<<<JVSEP>>>after";
    let t = parse_chrome_output(raw).unwrap();
    assert_eq!(t.url, "https://e.com");
    assert_eq!(t.title, "Title");
    assert_eq!(t.text.as_deref(), Some("before<<<JVSEP>>>after"));
  }

  #[test]
  fn shell_escape_keeps_quotes_escaped() {
    assert_eq!(shell_escape("a\"b"), "a\\\"b");
    assert_eq!(shell_escape("a\\b"), "a\\\\b");
    // No attacker quote can survive unescaped to close an AppleScript literal.
    let escaped = shell_escape("x\"} & (do shell script \"boom\")");
    assert!(
      escaped.replace("\\\"", "").find('"').is_none(),
      "unescaped quote survived: {escaped}"
    );
  }
}
