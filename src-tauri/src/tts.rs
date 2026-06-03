use base64::Engine;
use serde_json::{json, Value};
use std::process::Stdio;
use tokio::io::AsyncWriteExt;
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
    log::info!("tts: speaking ({} chars, voice={}, rate={})", text.len(), self.cfg.voice, self.cfg.rate);
    let started = std::time::Instant::now();

    let status = Command::new("say")
      .arg("-v").arg(&self.cfg.voice)
      .arg("-r").arg(self.cfg.rate.to_string())
      .arg(text)
      .status()
      .await
      .map_err(|e| format!("tts spawn failed: {}", e))?;

    if !status.success() {
      return Err(format!("say exited non-zero: {:?}", status.code()));
    }
    log::debug!("tts: done in {:?}", started.elapsed());
    Ok(())
  }

  /// Pre-warm the TTS pipeline. macOS loads the voice on first use; this hides that cost.
  pub async fn warm_up(&self) {
    let _ = Command::new("say")
      .arg("-v").arg(&self.cfg.voice)
      .arg("")
      .status()
      .await;
  }
}

const GEMINI_TTS_BASE: &str = "https://generativelanguage.googleapis.com/v1beta";

#[derive(Debug, Clone)]
pub struct GeminiTtsConfig {
  pub api_key: String,
  pub model: String,
  pub voice: String,
}

pub struct GeminiTts {
  cfg: GeminiTtsConfig,
  http: reqwest::Client,
}

impl GeminiTts {
  pub fn new(cfg: GeminiTtsConfig) -> Self {
    let http = reqwest::Client::builder()
      .timeout(std::time::Duration::from_secs(30))
      .build()
      .expect("reqwest client build");
    Self { cfg, http }
  }

  /// Synthesise `text` via Gemini's TTS endpoint and play it back.
  /// Returns once playback completes (or fails).
  pub async fn speak(&self, text: &str) -> Result<(), String> {
    let text = text.trim();
    if text.is_empty() {
      return Ok(());
    }
    log::info!(
      "gemini-tts: synthesising ({} chars, voice={}, model={})",
      text.len(), self.cfg.voice, self.cfg.model
    );
    let started = std::time::Instant::now();

    let url = format!(
      "{}/models/{}:generateContent?key={}",
      GEMINI_TTS_BASE, self.cfg.model, self.cfg.api_key
    );

    let body = json!({
      "contents": [{ "parts": [{ "text": text }] }],
      "generationConfig": {
        "responseModalities": ["AUDIO"],
        "speechConfig": {
          "voiceConfig": {
            "prebuiltVoiceConfig": { "voiceName": self.cfg.voice }
          }
        }
      }
    });

    let resp = self
      .http
      .post(&url)
      .json(&body)
      .send()
      .await
      .map_err(|e| format!("gemini-tts http error: {e}"))?;

    if !resp.status().is_success() {
      let status = resp.status();
      let body = resp.text().await.unwrap_or_default();
      return Err(format!("gemini-tts http {}: {}", status, body));
    }

    let v: Value = resp
      .json()
      .await
      .map_err(|e| format!("gemini-tts json parse: {e}"))?;

    let b64 = v
      .pointer("/candidates/0/content/parts/0/inlineData/data")
      .and_then(|d| d.as_str())
      .ok_or_else(|| {
        format!(
          "gemini-tts response missing inlineData.data: {}",
          serde_json::to_string(&v).unwrap_or_default()
        )
      })?;

    let pcm_bytes = base64::engine::general_purpose::STANDARD
      .decode(b64)
      .map_err(|e| format!("gemini-tts base64 decode: {e}"))?;

    // Response is 16-bit little-endian PCM @ 24kHz mono — matches audio::OUTPUT_SAMPLE_RATE.
    let samples: Vec<i16> = pcm_bytes
      .chunks_exact(2)
      .map(|b| i16::from_le_bytes([b[0], b[1]]))
      .collect();

    let synth_elapsed = started.elapsed();
    let audio_secs = samples.len() as f32 / 24000.0;
    log::info!(
      "gemini-tts: synth done in {:?}, {:.2}s of audio",
      synth_elapsed, audio_secs
    );

    AudioPlayback::play_pcm(samples)
      .await
      .map_err(|e| format!("gemini-tts playback failed: {e}"))?;

    log::debug!("gemini-tts: total elapsed {:?}", started.elapsed());
    Ok(())
  }
}

#[derive(Debug, Clone)]
pub struct PiperConfig {
  pub binary: String,
  pub model_path: String,
  pub sample_rate: u32,
}

pub struct PiperTts {
  cfg: PiperConfig,
}

impl PiperTts {
  pub fn new(cfg: PiperConfig) -> Self {
    Self { cfg }
  }

  /// Synthesise `text` via the local Piper binary and play it back.
  /// Returns once playback completes (or fails).
  pub async fn speak(&self, text: &str) -> Result<(), String> {
    let text = text.trim();
    if text.is_empty() {
      return Ok(());
    }
    log::info!(
      "piper: synthesising ({} chars, model={})",
      text.len(),
      self.cfg.model_path
    );
    let started = std::time::Instant::now();

    let mut child = Command::new(&self.cfg.binary)
      .arg("--model")
      .arg(&self.cfg.model_path)
      .arg("--output-raw")
      .stdin(Stdio::piped())
      .stdout(Stdio::piped())
      .stderr(Stdio::piped())
      .spawn()
      .map_err(|e| format!("piper spawn failed ({}): {e}", self.cfg.binary))?;

    if let Some(mut stdin) = child.stdin.take() {
      stdin
        .write_all(text.as_bytes())
        .await
        .map_err(|e| format!("piper stdin write: {e}"))?;
      stdin.shutdown().await.ok();
    }

    let output = child
      .wait_with_output()
      .await
      .map_err(|e| format!("piper wait: {e}"))?;

    if !output.status.success() {
      let stderr = String::from_utf8_lossy(&output.stderr);
      return Err(format!("piper exited non-zero: {stderr}"));
    }

    // Raw PCM: 16-bit little-endian, mono, at `self.cfg.sample_rate`.
    let mut samples: Vec<i16> = output
      .stdout
      .chunks_exact(2)
      .map(|b| i16::from_le_bytes([b[0], b[1]]))
      .collect();

    if samples.is_empty() {
      return Err("piper produced no audio".into());
    }

    // AudioPlayback expects 24kHz mono (audio::OUTPUT_SAMPLE_RATE).
    // Resample from the model's native rate if different.
    if self.cfg.sample_rate != 24_000 {
      samples = resample_linear(&samples, self.cfg.sample_rate, 24_000);
    }

    let synth_elapsed = started.elapsed();
    let audio_secs = samples.len() as f32 / 24_000.0;
    log::info!(
      "piper: synth done in {:?}, {:.2}s of audio",
      synth_elapsed, audio_secs
    );

    AudioPlayback::play_pcm(samples)
      .await
      .map_err(|e| format!("piper playback failed: {e}"))?;

    log::debug!("piper: total elapsed {:?}", started.elapsed());
    Ok(())
  }
}

/// Linear-interpolation resampler. Good enough for speech; cheap.
fn resample_linear(samples: &[i16], from_rate: u32, to_rate: u32) -> Vec<i16> {
  if from_rate == to_rate || samples.is_empty() {
    return samples.to_vec();
  }
  let ratio = from_rate as f64 / to_rate as f64;
  let out_len = (samples.len() as f64 / ratio) as usize;
  let mut out = Vec::with_capacity(out_len);
  for i in 0..out_len {
    let src = i as f64 * ratio;
    let lo = src.floor() as usize;
    let hi = (lo + 1).min(samples.len() - 1);
    let frac = src - lo as f64;
    let s = samples[lo] as f64 * (1.0 - frac) + samples[hi] as f64 * frac;
    out.push(s.clamp(-32768.0, 32767.0) as i16);
  }
  out
}
