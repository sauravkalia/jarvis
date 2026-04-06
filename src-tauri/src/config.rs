use serde::Deserialize;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

pub const DEFAULT_CONFIG: &str = r#"[general]
wake_word = "jarvis"
keyword_path = ""
silence_timeout_secs = 30

[gemini]
api_key_env = "GEMINI_API_KEY"
model = "gemini-2.0-flash-live"

[porcupine]
access_key_env = "PORCUPINE_ACCESS_KEY"
sensitivity = 0.5

[agents.default]
command = "claude"
args = ["-p", "You are Jarvis, a voice assistant. Be concise."]
resume = false
cwd = ""
allowed_tools = []
default = true
"#;

#[derive(Debug, Deserialize, Clone)]
pub struct Config {
  pub general: GeneralConfig,
  pub gemini: GeminiConfig,
  pub porcupine: PorcupineConfig,
  #[serde(default)]
  pub agents: HashMap<String, AgentConfig>,
}

#[derive(Debug, Deserialize, Clone)]
pub struct GeneralConfig {
  pub wake_word: String,
  #[serde(default)]
  pub keyword_path: String,
  #[serde(default = "default_silence_timeout")]
  pub silence_timeout_secs: u64,
}

fn default_silence_timeout() -> u64 {
  30
}

#[derive(Debug, Deserialize, Clone)]
pub struct GeminiConfig {
  pub api_key_env: String,
  pub model: String,
}

#[derive(Debug, Deserialize, Clone)]
pub struct PorcupineConfig {
  pub access_key_env: String,
  #[serde(default = "default_sensitivity")]
  pub sensitivity: f32,
}

fn default_sensitivity() -> f32 {
  0.5
}

#[derive(Debug, Deserialize, Clone)]
pub struct AgentConfig {
  pub command: String,
  #[serde(default)]
  pub args: Vec<String>,
  #[serde(default)]
  pub resume: bool,
  #[serde(default)]
  pub cwd: String,
  #[serde(default)]
  pub allowed_tools: Vec<String>,
  #[serde(default)]
  pub default: bool,
}

impl Config {
  /// Load config from `~/.jarvis/config.toml`.
  /// Creates the default config file if it doesn't exist and returns an error
  /// telling the user to set API keys.
  pub fn load() -> Result<Self, String> {
    let config_path = Self::config_path()?;

    if !config_path.exists() {
      let parent = config_path.parent().unwrap();
      fs::create_dir_all(parent)
        .map_err(|e| format!("Failed to create config dir: {e}"))?;
      fs::write(&config_path, DEFAULT_CONFIG)
        .map_err(|e| format!("Failed to write default config: {e}"))?;
      return Err(format!(
        "Created default config at {}. Please set your API keys in environment variables.",
        config_path.display()
      ));
    }

    let contents = fs::read_to_string(&config_path)
      .map_err(|e| format!("Failed to read config: {e}"))?;

    toml::from_str(&contents)
      .map_err(|e| format!("Failed to parse config: {e}"))
  }

  /// Parse config from a TOML string directly.
  pub fn from_str(s: &str) -> Result<Self, String> {
    toml::from_str(s).map_err(|e| format!("Failed to parse config: {e}"))
  }

  /// Returns the agent config where `default = true`, if any.
  pub fn default_agent(&self) -> Option<&AgentConfig> {
    self.agents.values().find(|a| a.default)
  }

  /// Reads the Gemini API key from the env var specified in config.
  pub fn gemini_api_key(&self) -> Result<String, String> {
    std::env::var(&self.gemini.api_key_env).map_err(|_| {
      format!(
        "Environment variable '{}' not set",
        self.gemini.api_key_env
      )
    })
  }

  /// Reads the Porcupine access key from the env var specified in config.
  pub fn porcupine_access_key(&self) -> Result<String, String> {
    std::env::var(&self.porcupine.access_key_env).map_err(|_| {
      format!(
        "Environment variable '{}' not set",
        self.porcupine.access_key_env
      )
    })
  }

  fn config_path() -> Result<PathBuf, String> {
    let home = dirs::home_dir().ok_or("Could not determine home directory")?;
    Ok(home.join(".jarvis").join("config.toml"))
  }
}
