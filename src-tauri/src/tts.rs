use serde_json::json;
use tokio::process::Command;

use crate::audio::AudioPlayback;

#[derive(Debug, Clone)]
pub struct TtsConfig {
  /// macOS voice name. Run `say -v ?` to list. Good picks: "Samantha", "Daniel", "Karen", "Alex".
  pub voice: String,
  /// Words per minute. macOS default is ~200. Higher = snappier replies.
  pub rate: u32,
}

impl Default for TtsConfig {
  fn default() -> Self {
    Self { voice: "Samantha".into(), rate: 220 }
  }
}

/// macOS `say` engine. Kept ONLY as a backstop for when the Kokoro server is
/// unreachable, so Jarvis never goes silent mid-conversation.
pub struct Tts {
  cfg: TtsConfig,
}

impl Tts {
  pub fn new(cfg: TtsConfig) -> Self {
    Self { cfg }
  }

  /// Speak text and return when speech finishes.
  pub async fn speak(&self, text: &str) -> Result<(), String> {
    let text = text.trim();
    if text.is_empty() {
      return Ok(());
    }
    log::info!("say: speaking ({} chars, voice={}, rate={})", text.len(), self.cfg.voice, self.cfg.rate);
    let started = std::time::Instant::now();

    let status = Command::new("say")
      .arg("-v").arg(&self.cfg.voice)
      .arg("-r").arg(self.cfg.rate.to_string())
      .arg(text)
      .status()
      .await
      .map_err(|e| format!("say spawn failed: {}", e))?;

    if !status.success() {
      return Err(format!("say exited non-zero: {:?}", status.code()));
    }
    log::debug!("say: done in {:?}", started.elapsed());
    Ok(())
  }

  /// Pre-warm the backstop. macOS loads the voice on first use; this hides that cost.
  pub async fn warm_up(&self) {
    let _ = Command::new("say")
      .arg("-v").arg(&self.cfg.voice)
      .arg("")
      .status()
      .await;
  }
}

/// Local Kokoro-82M TTS — Jarvis's voice. Talks to the warm Python server
/// (`scripts/kokoro_server.py`) over HTTP and plays back the returned PCM.
#[derive(Debug)]
pub struct KokoroTts {
  url: String,
  voice: String,
  speed: f32,
  http: reqwest::Client,
}

impl KokoroTts {
  pub fn new(url: String, voice: String, speed: f32) -> Self {
    let http = reqwest::Client::builder()
      // Generous: a long sentence or a GC stall on the Kokoro server can take a
      // while; we'd rather wait than drop to the robotic `say` backstop.
      .timeout(std::time::Duration::from_secs(60))
      .build()
      .expect("reqwest client build");
    Self { url, voice, speed, http }
  }

  /// Synthesise `text` via the local Kokoro server and play it back.
  /// The server returns raw 16-bit little-endian PCM at 24kHz mono.
  pub async fn speak(&self, text: &str) -> Result<(), String> {
    let text = text.trim();
    if text.is_empty() {
      return Ok(());
    }
    log::info!("kokoro: synthesising ({} chars, voice={})", text.len(), self.voice);
    let started = std::time::Instant::now();

    let resp = self
      .http
      .post(&self.url)
      .json(&json!({ "text": text, "voice": self.voice, "speed": self.speed }))
      .send()
      .await
      .map_err(|e| format!("kokoro http error ({}): {e}", self.url))?;

    if !resp.status().is_success() {
      return Err(format!("kokoro http {}", resp.status()));
    }

    let bytes = resp
      .bytes()
      .await
      .map_err(|e| format!("kokoro body read: {e}"))?;

    // Raw PCM: 16-bit little-endian, mono, 24kHz (audio::OUTPUT_SAMPLE_RATE).
    let samples: Vec<i16> = bytes
      .chunks_exact(2)
      .map(|b| i16::from_le_bytes([b[0], b[1]]))
      .collect();

    if samples.is_empty() {
      return Err("kokoro produced no audio".into());
    }

    let audio_secs = samples.len() as f32 / 24_000.0;
    log::info!("kokoro: synth done in {:?}, {:.2}s of audio", started.elapsed(), audio_secs);

    AudioPlayback::play_pcm(samples)
      .await
      .map_err(|e| format!("kokoro playback failed: {e}"))?;
    Ok(())
  }
}
