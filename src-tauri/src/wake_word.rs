use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// Trait for swappable wake word detection engines.
pub trait WakeWordEngine: Send + 'static {
  /// Process a single audio frame. Returns `true` if the wake word was detected.
  fn process_frame(&mut self, frame: &[i16]) -> bool;
  /// Expected number of samples per frame.
  fn frame_length(&self) -> usize;
}

/// Energy-threshold based placeholder for wake word detection.
///
/// Calculates RMS energy of each frame and triggers when it exceeds a
/// configurable threshold. Includes a cooldown period to prevent rapid
/// re-triggers.
pub struct EnergyDetector {
  threshold: f64,
  cooldown: Duration,
  last_trigger: Option<Instant>,
  frame_len: usize,
  created_at: Instant,
  grace_period: Duration,
  consecutive: u32,
  min_consecutive: u32,
}

impl EnergyDetector {
  pub fn new(threshold: f64, cooldown: Duration, frame_len: usize) -> Self {
    Self {
      threshold,
      cooldown,
      last_trigger: None,
      frame_len,
      created_at: Instant::now(),
      grace_period: Duration::from_secs(1),
      consecutive: 0,
      min_consecutive: 3,
    }
  }

  /// Sensible defaults: threshold 25.0, cooldown 3s, 512-sample frames.
  /// Background noise is typically 3-10 energy, speech is 15-100+.
  /// 1 second grace period on startup to ignore audio device artifacts.
  pub fn default_config() -> Self {
    Self::new(25.0, Duration::from_secs(3), 512)
  }

  /// Override the startup grace period. Tests use `Duration::ZERO` so a freshly
  /// constructed detector triggers immediately instead of swallowing the first
  /// second of frames.
  pub fn with_grace_period(mut self, grace: Duration) -> Self {
    self.grace_period = grace;
    self
  }

  /// Override how many consecutive above-threshold frames are required to fire.
  /// Tests use 1 to trigger on a single frame.
  pub fn with_min_consecutive(mut self, n: u32) -> Self {
    self.min_consecutive = n.max(1);
    self
  }

  fn rms(frame: &[i16]) -> f64 {
    if frame.is_empty() {
      return 0.0;
    }
    let sum_sq: f64 = frame.iter().map(|&s| (s as f64) * (s as f64)).sum();
    (sum_sq / frame.len() as f64).sqrt()
  }
}

impl WakeWordEngine for EnergyDetector {
  fn process_frame(&mut self, frame: &[i16]) -> bool {
    // Skip frames during startup grace period (audio device artifacts)
    if self.created_at.elapsed() < self.grace_period {
      return false;
    }

    let energy = Self::rms(frame);
    // Log energy every ~1 second (16000/512 ≈ 31 frames/sec, log every 31st)
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let count = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if count % 31 == 0 {
      log::debug!("Audio energy: {:.1} (threshold: {:.1})", energy, self.threshold);
    }
    if energy < self.threshold {
      self.consecutive = 0;
      return false;
    }
    // Require several consecutive above-threshold frames so a single loud
    // transient (door slam, cough, click) can't open a whole session and feed
    // noise to Whisper (which then hallucinates phantom commands).
    self.consecutive += 1;
    if self.consecutive < self.min_consecutive {
      return false;
    }
    if let Some(last) = self.last_trigger {
      if last.elapsed() < self.cooldown {
        return false;
      }
    }
    self.last_trigger = Some(Instant::now());
    self.consecutive = 0;
    true
  }

  fn frame_length(&self) -> usize {
    self.frame_len
  }
}

/// Orchestrator that reads audio frames from a channel and runs the engine.
pub struct WakeWordDetector;

impl WakeWordDetector {
  /// Spawns a tokio task that processes incoming audio frames.
  /// Returns a receiver that emits `()` each time the wake word is detected.
  pub fn start(
    mut engine: Box<dyn WakeWordEngine>,
    mut audio_rx: mpsc::UnboundedReceiver<Vec<i16>>,
  ) -> Result<mpsc::UnboundedReceiver<()>, Box<dyn std::error::Error>> {
    let (wake_tx, wake_rx) = mpsc::unbounded_channel();

    tokio::spawn(async move {
      while let Some(frame) = audio_rx.recv().await {
        if engine.process_frame(&frame) {
          if wake_tx.send(()).is_err() {
            // Receiver dropped, stop processing.
            break;
          }
        }
      }
    });

    Ok(wake_rx)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn silent_frame_does_not_trigger() {
    let mut det = EnergyDetector::default_config().with_grace_period(Duration::ZERO);
    let frame = vec![0i16; 512];
    assert!(!det.process_frame(&frame));
  }

  #[test]
  fn loud_frame_triggers() {
    let mut det = EnergyDetector::default_config()
      .with_grace_period(Duration::ZERO)
      .with_min_consecutive(1);
    let frame = vec![10_000i16; 512];
    assert!(det.process_frame(&frame));
  }

  #[test]
  fn requires_sustained_energy_not_single_transient() {
    // Default requires 3 consecutive loud frames; a lone transient must not fire.
    let mut det = EnergyDetector::default_config().with_grace_period(Duration::ZERO);
    let loud = vec![10_000i16; 512];
    assert!(!det.process_frame(&loud));
    assert!(!det.process_frame(&loud));
    assert!(det.process_frame(&loud)); // 3rd consecutive -> sustained
  }

  #[test]
  fn cooldown_prevents_rapid_retrigger() {
    let mut det = EnergyDetector::new(100.0, Duration::from_secs(10), 512)
      .with_grace_period(Duration::ZERO)
      .with_min_consecutive(1);
    let loud = vec![10_000i16; 512];
    assert!(det.process_frame(&loud));
    // Immediately after, cooldown should block.
    assert!(!det.process_frame(&loud));
  }

  #[test]
  fn grace_period_swallows_early_frames() {
    // With a grace window active, even a loud frame is ignored at startup.
    let mut det = EnergyDetector::default_config().with_grace_period(Duration::from_secs(60));
    assert!(!det.process_frame(&vec![10_000i16; 512]));
  }

  #[test]
  fn rms_calculation() {
    let energy = EnergyDetector::rms(&[3, 4]);
    // sqrt((9 + 16) / 2) = sqrt(12.5) ~ 3.535
    assert!((energy - 3.535).abs() < 0.01);
  }

  #[tokio::test]
  async fn detector_sends_wake_signal() {
    let (audio_tx, audio_rx) = mpsc::unbounded_channel();
    let engine = Box::new(
      EnergyDetector::new(100.0, Duration::from_millis(50), 4)
        .with_grace_period(Duration::ZERO)
        .with_min_consecutive(1),
    );

    let mut wake_rx = WakeWordDetector::start(engine, audio_rx).unwrap();

    // Send a loud frame.
    audio_tx.send(vec![10_000i16; 4]).unwrap();
    // Send a silent frame (should not trigger).
    audio_tx.send(vec![0i16; 4]).unwrap();
    // Drop sender to close the stream.
    drop(audio_tx);

    // Should receive exactly one wake signal.
    assert!(wake_rx.recv().await.is_some());
  }
}
