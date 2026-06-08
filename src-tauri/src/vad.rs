use std::collections::VecDeque;
use tokio::sync::mpsc;
use voice_activity_detector::VoiceActivityDetector;

use crate::audio::SAMPLE_RATE;

const VAD_CHUNK: usize = 512;

#[derive(Debug, Clone, Copy)]
pub struct VadConfig {
  pub speech_threshold: f32,
  pub silence_ms: u32,
  pub min_speech_ms: u32,
  pub max_utterance_ms: u32,
}

impl Default for VadConfig {
  fn default() -> Self {
    Self {
      speech_threshold: 0.5,
      silence_ms: 700,
      min_speech_ms: 250,
      max_utterance_ms: 30_000,
    }
  }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
  Silent,
  Speaking,
}

pub struct Vad {
  detector: VoiceActivityDetector,
  cfg: VadConfig,
  utterance: Vec<i16>,
  silent_chunks: u32,
  state: State,
  paused: bool,
}

impl Vad {
  pub fn new(cfg: VadConfig) -> Result<Self, String> {
    let detector = VoiceActivityDetector::builder()
      .sample_rate(SAMPLE_RATE as i64)
      .chunk_size(VAD_CHUNK)
      .build()
      .map_err(|e| format!("vad init failed: {}", e))?;
    Ok(Self {
      detector,
      cfg,
      utterance: Vec::with_capacity(SAMPLE_RATE as usize * 5),
      silent_chunks: 0,
      state: State::Silent,
      paused: false,
    })
  }

  pub fn set_paused(&mut self, paused: bool) {
    if paused && self.state == State::Speaking {
      self.utterance.clear();
      self.silent_chunks = 0;
      self.state = State::Silent;
    }
    self.paused = paused;
  }

  fn silence_chunks_threshold(&self) -> u32 {
    (self.cfg.silence_ms * SAMPLE_RATE / 1000) / VAD_CHUNK as u32
  }

  fn min_speech_samples(&self) -> usize {
    (self.cfg.min_speech_ms as usize * SAMPLE_RATE as usize) / 1000
  }

  fn max_utterance_samples(&self) -> usize {
    (self.cfg.max_utterance_ms as usize * SAMPLE_RATE as usize) / 1000
  }

  fn process_chunk(&mut self, chunk: Vec<i16>) -> Option<Vec<i16>> {
    if self.paused {
      return None;
    }

    let prob = self.detector.predict(chunk.iter().copied());
    let is_speech = prob >= self.cfg.speech_threshold;

    match self.state {
      State::Silent => {
        if is_speech {
          self.state = State::Speaking;
          self.silent_chunks = 0;
          self.utterance.extend_from_slice(&chunk);
        }
      }
      State::Speaking => {
        self.utterance.extend_from_slice(&chunk);
        if is_speech {
          self.silent_chunks = 0;
        } else {
          self.silent_chunks += 1;
        }

        let trailed = self.silent_chunks >= self.silence_chunks_threshold();
        let too_long = self.utterance.len() >= self.max_utterance_samples();

        if trailed || too_long {
          let captured = std::mem::take(&mut self.utterance);
          self.silent_chunks = 0;
          self.state = State::Silent;
          if captured.len() >= self.min_speech_samples() {
            return Some(captured);
          }
        }
      }
    }
    None
  }
}

pub async fn run(
  cfg: VadConfig,
  mut audio_rx: mpsc::UnboundedReceiver<Vec<i16>>,
  utterance_tx: mpsc::UnboundedSender<Vec<i16>>,
  mut pause_rx: mpsc::UnboundedReceiver<bool>,
) -> Result<(), String> {
  let mut vad = Vad::new(cfg)?;
  let mut staging: VecDeque<i16> = VecDeque::with_capacity(VAD_CHUNK * 4);

  loop {
    tokio::select! {
      maybe_pause = pause_rx.recv() => {
        match maybe_pause {
          Some(p) => {
            vad.set_paused(p);
            // Drop any partial sub-chunk audio buffered before the pause so it
            // doesn't prefix (and corrupt the start of) the next utterance.
            if p {
              staging.clear();
            }
          }
          None => {}
        }
      }
      maybe_frame = audio_rx.recv() => {
        let Some(frame) = maybe_frame else { return Ok(()); };
        staging.extend(frame);
        while staging.len() >= VAD_CHUNK {
          let chunk: Vec<i16> = staging.drain(..VAD_CHUNK).collect();
          if let Some(utt) = vad.process_chunk(chunk) {
            log::info!("vad: utterance captured ({} samples, {:.2}s)", utt.len(), utt.len() as f32 / SAMPLE_RATE as f32);
            if utterance_tx.send(utt).is_err() {
              return Ok(());
            }
          }
        }
      }
    }
  }
}
