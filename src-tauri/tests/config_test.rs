use jarvis_lib::config::{Config, DEFAULT_CONFIG};

#[test]
fn test_parse_default_config() {
  let config = Config::from_str(DEFAULT_CONFIG).expect("should parse default config");

  assert_eq!(config.general.wake_word, "jarvis");
  assert_eq!(config.general.silence_timeout_secs, 30);
  assert_eq!(config.gemini.model, "gemini-2.0-flash-live");
  assert!((config.porcupine.sensitivity - 0.5).abs() < f32::EPSILON);

  let default_agent = config.default_agent().expect("should have a default agent");
  assert_eq!(default_agent.command, "claude");
  assert!(default_agent.default);
}

#[test]
fn test_missing_optional_fields() {
  let minimal = r#"
[general]
wake_word = "hey"

[gemini]
api_key_env = "MY_KEY"
model = "gemini-pro"

[porcupine]
access_key_env = "PV_KEY"
"#;

  let config = Config::from_str(minimal).expect("should parse minimal config");

  // Verify defaults are applied
  assert_eq!(config.general.keyword_path, "");
  assert_eq!(config.general.silence_timeout_secs, 30);
  assert!((config.porcupine.sensitivity - 0.5).abs() < f32::EPSILON);
  assert!(config.agents.is_empty());
  assert!(config.default_agent().is_none());
}

#[test]
fn test_porcupine_sensitivity_valid() {
  let config_str = r#"
[general]
wake_word = "jarvis"

[gemini]
api_key_env = "MY_KEY"
model = "gemini-pro"

[porcupine]
access_key_env = "PV_KEY"
sensitivity = 0.5
"#;

  let config = Config::from_str(config_str).expect("should parse config with valid sensitivity");
  config.validate().expect("validation should pass for sensitivity = 0.5");
}

#[test]
fn test_porcupine_sensitivity_out_of_range() {
  let config_str = r#"
[general]
wake_word = "jarvis"

[gemini]
api_key_env = "MY_KEY"
model = "gemini-pro"

[porcupine]
access_key_env = "PV_KEY"
sensitivity = 1.5
"#;

  let config = Config::from_str(config_str).expect("should parse config with out-of-range sensitivity");
  let result = config.validate();
  
  assert!(result.is_err());
  let err_msg = result.unwrap_err();
  assert!(err_msg.contains("sensitivity"), "error message should mention 'sensitivity': {}", err_msg);
}
