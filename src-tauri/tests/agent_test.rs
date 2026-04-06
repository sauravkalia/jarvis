use jarvis_lib::agent::AgentManager;
use jarvis_lib::config::AgentConfig;
use std::path::PathBuf;

fn echo_agent_config() -> AgentConfig {
  AgentConfig {
    command: "echo".into(),
    args: vec![],
    resume: false,
    cwd: String::new(),
    allowed_tools: vec![],
    default: false,
  }
}

#[test]
fn test_truncate_short_response() {
  let input = "Hello, world!";
  let result = AgentManager::truncate_response(input, 4000);
  assert_eq!(result, input);
}

#[test]
fn test_truncate_long_response() {
  let input = "x".repeat(5000);
  let result = AgentManager::truncate_response(&input, 4000);
  assert!(result.starts_with(&"x".repeat(4000)));
  assert!(result.contains("[truncated — full output in terminal]"));
  assert!(result.len() < 5000);
}

#[tokio::test]
async fn test_agent_send_echo() {
  let config = echo_agent_config();
  let mut manager = AgentManager::new(config, PathBuf::from("/tmp"));
  let result = manager.send("hello jarvis").await.unwrap();
  assert!(
    result.contains("hello jarvis"),
    "Expected output to contain the prompt, got: {result}"
  );
}
