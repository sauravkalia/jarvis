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
model = "gemini-2.5-flash"

[porcupine]
access_key_env = "PORCUPINE_ACCESS_KEY"
sensitivity = 0.5

[stt]
# Download e.g. ggml-large-v3-turbo-q5_0.bin from huggingface.co/ggerganov/whisper.cpp
# and place it at the path below.
model_path = ""

[tts]
voice = "Samantha"
rate = 220

[gemini_tts]
# When enabled, Jarvis uses Gemini's native voice (same as the Gemini app)
# instead of macOS `say`. Falls back to macOS `say` on error.
enabled = true
model = "gemini-2.5-flash-preview-tts"
# Voices: Aoede (warm), Charon (deep), Kore (crisp), Puck (playful),
# Fenrir (gravelly), Leda, Orus, Callirrhoe, Zephyr — full list in Gemini docs.
voice = "Aoede"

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
  pub stt: SttConfig,
  #[serde(default)]
  pub tts: TtsConfig,
  #[serde(default)]
  pub gemini_tts: GeminiTtsConfig,
  #[serde(default)]
  pub agents: HashMap<String, AgentConfig>,
}

#[derive(Debug, Deserialize, Clone)]
pub struct GeminiTtsConfig {
  #[serde(default = "default_gemini_tts_enabled")]
  pub enabled: bool,
  #[serde(default = "default_gemini_tts_model")]
  pub model: String,
  #[serde(default = "default_gemini_tts_voice")]
  pub voice: String,
}

impl Default for GeminiTtsConfig {
  fn default() -> Self {
    Self {
      enabled: default_gemini_tts_enabled(),
      model: default_gemini_tts_model(),
      voice: default_gemini_tts_voice(),
    }
  }
}

fn default_gemini_tts_enabled() -> bool { true }
fn default_gemini_tts_model() -> String { "gemini-2.5-flash-preview-tts".into() }
fn default_gemini_tts_voice() -> String { "Aoede".into() }

#[derive(Debug, Deserialize, Clone)]
pub struct SttConfig {
  #[serde(default = "default_stt_model")]
  pub model_path: String,
}

impl Default for SttConfig {
  fn default() -> Self {
    Self { model_path: default_stt_model() }
  }
}

pub fn default_stt_model() -> String {
  dirs::home_dir()
    .map(|h| h.join(".jarvis/models/ggml-large-v3-turbo-q5_0.bin"))
    .map(|p| p.to_string_lossy().into_owned())
    .unwrap_or_default()
}

#[derive(Debug, Deserialize, Clone)]
pub struct TtsConfig {
  #[serde(default = "default_voice")]
  pub voice: String,
  #[serde(default = "default_rate")]
  pub rate: u32,
}

impl Default for TtsConfig {
  fn default() -> Self {
    Self { voice: default_voice(), rate: default_rate() }
  }
}

fn default_voice() -> String { "Samantha".into() }
fn default_rate() -> u32 { 220 }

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
      let parent = config_path.parent().ok_or_else(|| {
        format!("Config path has no parent directory: {}", config_path.display())
      })?;
      fs::create_dir_all(parent)
        .map_err(|e| format!("Failed to create config dir: {}", e))?;
      fs::write(&config_path, DEFAULT_CONFIG)
        .map_err(|e| format!("Failed to write default config: {}", e))?;
      return Err(format!(
        "Created default config at {}. Please set your API keys in environment variables.",
        config_path.display()
      ));
    }

    let contents = fs::read_to_string(&config_path)
      .map_err(|e| format!("Failed to read config: {}", e))?;

    toml::from_str(&contents)
      .map_err(|e| format!("Failed to parse config: {}", e))
  }

  /// Parse config from a TOML string directly.
  pub fn from_str(s: &str) -> Result<Self, String> {
    toml::from_str(s).map_err(|e| format!("Failed to parse config: {}", e))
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

#[cfg(test)]
mod tests {
  use super::*;
  use std::env;
  use std::fs::{self, File};
  use std::io::Write;
  use tempfile::TempDir;

  #[test]
  fn test_load_missing_config_returns_helpful_error() {
    // Set up a temporary home directory with no config
    let temp_dir = TempDir::new().unwrap();
    let temp_home = temp_dir.path();
    
    // Save original home and set temp
    let original_home = env::var_os("HOME");
    env::set_var("HOME", temp_home);
    
    // Remove any existing config path
    let config_path = temp_home.join(".jarvis").join("config.toml");
    if config_path.exists() {
      fs::remove_file(&config_path).unwrap();
    }
    
    // Also remove the .jarvis dir if it exists
    let jarvis_dir = temp_home.join(".jarvis");
    if jarvis_dir.exists() {
      fs::remove_dir_all(&jarvis_dir).unwrap();
    }
    
    // Call load - it should create default config and return error
    let result = Config::load();
    
    // Should return error with helpful message about config location
    assert!(result.is_err());
    let err = result.unwrap_err();
    assert!(err.contains(".jarvis/config.toml"));
    
    // Restore original home
    if let Some(h) = original_home {
      env::set_var("HOME", h);
    } else {
      env::remove_var("HOME");
    }
  }
}
