use serde::Deserialize;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

pub const DEFAULT_CONFIG: &str = r#"[general]
wake_word = "jarvis"
silence_timeout_secs = 30

[llm]
# Jarvis's brain — any OpenAI-compatible chat endpoint. Default is Groq (free,
# fast, great at tool-calls; get a key at console.groq.com/keys). Switch to a
# local model by pointing base_url at Ollama:
#   base_url = "http://localhost:11434/v1"
#   model    = "gemma3:12b"
#   api_key_env = "OLLAMA_API_KEY"   # any non-empty value; Ollama ignores it
base_url = "https://api.groq.com/openai/v1"
model = "llama-3.3-70b-versatile"
api_key_env = "GROQ_API_KEY"

[stt]
# Download e.g. ggml-large-v3-turbo-q5_0.bin from huggingface.co/ggerganov/whisper.cpp
# and place it at the path below.
model_path = ""

[tts]
voice = "Samantha"
rate = 220

[kokoro]
# Local Kokoro-82M TTS — Jarvis's voice. Runs as a small warm Python server
# (run scripts/setup-kokoro.sh once, then scripts/start-kokoro.sh). macOS `say`
# is only a backstop used if the Kokoro server is unreachable.
enabled = true
url = "http://127.0.0.1:8765/tts"
# Voice — 54 options on the model card (af_heart, af_bella, am_michael, bf_emma…).
voice = "af_heart"
# Speaking pace. 1.0 = normal, >1 faster, <1 slower.
speed = 1.0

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
  #[serde(default)]
  pub llm: LlmConfig,
  #[serde(default)]
  pub stt: SttConfig,
  #[serde(default)]
  pub tts: TtsConfig,
  #[serde(default)]
  pub kokoro: KokoroConfig,
  #[serde(default)]
  pub agents: HashMap<String, AgentConfig>,
}

#[derive(Debug, Deserialize, Clone)]
pub struct KokoroConfig {
  #[serde(default = "default_kokoro_enabled")]
  pub enabled: bool,
  #[serde(default = "default_kokoro_url")]
  pub url: String,
  #[serde(default = "default_kokoro_voice")]
  pub voice: String,
  #[serde(default = "default_kokoro_speed")]
  pub speed: f32,
}

impl Default for KokoroConfig {
  fn default() -> Self {
    Self {
      enabled: default_kokoro_enabled(),
      url: default_kokoro_url(),
      voice: default_kokoro_voice(),
      speed: default_kokoro_speed(),
    }
  }
}

fn default_kokoro_enabled() -> bool { true }
fn default_kokoro_url() -> String { "http://127.0.0.1:8765/tts".into() }
fn default_kokoro_voice() -> String { "af_heart".into() }
fn default_kokoro_speed() -> f32 { 1.0 }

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
  #[serde(default = "default_silence_timeout")]
  pub silence_timeout_secs: u64,
}

fn default_silence_timeout() -> u64 {
  30
}

#[derive(Debug, Deserialize, Clone)]
pub struct LlmConfig {
  #[serde(default = "default_llm_base_url")]
  pub base_url: String,
  #[serde(default = "default_llm_model")]
  pub model: String,
  #[serde(default = "default_llm_api_key_env")]
  pub api_key_env: String,
}

impl Default for LlmConfig {
  fn default() -> Self {
    Self {
      base_url: default_llm_base_url(),
      model: default_llm_model(),
      api_key_env: default_llm_api_key_env(),
    }
  }
}

fn default_llm_base_url() -> String { "https://api.groq.com/openai/v1".into() }
fn default_llm_model() -> String { "llama-3.3-70b-versatile".into() }
fn default_llm_api_key_env() -> String { "GROQ_API_KEY".into() }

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

  /// Reads the LLM API key from the env var named in config (e.g. GROQ_API_KEY).
  pub fn llm_api_key(&self) -> Result<String, String> {
    std::env::var(&self.llm.api_key_env).map_err(|_| {
      format!(
        "Environment variable '{}' not set (your brain provider's API key)",
        self.llm.api_key_env
      )
    })
  }

  fn config_path() -> Result<PathBuf, String> {
    let home = dirs::home_dir().ok_or("Could not determine home directory")?;
    Ok(home.join(".jarvis").join("config.toml"))
  }
}
