use jarvis_lib::config::{Config, DEFAULT_CONFIG};

#[test]
fn test_parse_default_config() {
  let config = Config::from_str(DEFAULT_CONFIG).expect("should parse default config");

  assert_eq!(config.general.wake_word, "jarvis");
  assert_eq!(config.general.silence_timeout_secs, 30);
  assert_eq!(config.llm.model, "llama-3.3-70b-versatile");
  assert_eq!(config.llm.api_key_env, "GROQ_API_KEY");

  let default_agent = config.default_agent().expect("should have a default agent");
  assert_eq!(default_agent.command, "claude");
  assert!(default_agent.default);
}

#[test]
fn test_missing_optional_fields() {
  // Only [general] is required now; everything else has serde defaults.
  let minimal = r#"
[general]
wake_word = "hey"
"#;

  let config = Config::from_str(minimal).expect("should parse minimal config");

  assert_eq!(config.general.wake_word, "hey");
  assert_eq!(config.general.silence_timeout_secs, 30);
  // llm has #[serde(default)] -> Groq defaults apply
  assert_eq!(config.llm.model, "llama-3.3-70b-versatile");
  assert_eq!(config.llm.base_url, "https://api.groq.com/openai/v1");
  assert!(config.agents.is_empty());
  assert!(config.default_agent().is_none());
}
