use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::StreamConfig;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

pub const SAMPLE_RATE: u32 = 16000;       // Input (mic) sample rate
pub const OUTPUT_SAMPLE_RATE: u32 = 24000; // Output PCM rate (Kokoro TTS emits 24kHz)
pub const CHANNELS: u16 = 1;

type BoxError = Box<dyn std::error::Error + Send + Sync>;

pub struct AudioCapture {
  stream: Option<cpal::Stream>,
}

impl AudioCapture {
  pub fn start(frame_size: usize) -> Result<(Self, mpsc::UnboundedReceiver<Vec<i16>>), BoxError> {
    let host = cpal::default_host();
    let device = host
      .default_input_device()
      .ok_or("no default input device available")?;

    // Try 16kHz first, fall back to device default and downsample
    let default_config = device.default_input_config()?;
    let device_sample_rate = default_config.sample_rate().0;
    let device_channels = default_config.channels() as usize;

    let (actual_rate, actual_channels) = if device
      .supported_input_configs()?
      .any(|r| {
        r.min_sample_rate().0 <= SAMPLE_RATE
          && r.max_sample_rate().0 >= SAMPLE_RATE
          && r.channels() >= 1
      })
    {
      (SAMPLE_RATE, CHANNELS as usize)
    } else {
      log::info!(
        "Device doesn't support {}Hz mono, using native {}Hz {}ch and downsampling",
        SAMPLE_RATE,
        device_sample_rate,
        device_channels,
      );
      (device_sample_rate, device_channels)
    };

    let config = StreamConfig {
      channels: actual_channels as u16,
      sample_rate: cpal::SampleRate(actual_rate),
      buffer_size: cpal::BufferSize::Default,
    };

    let (tx, rx) = mpsc::unbounded_channel::<Vec<i16>>();
    let buffer: Arc<Mutex<Vec<i16>>> = Arc::new(Mutex::new(Vec::with_capacity(frame_size)));

    let downsample_ratio = actual_rate as f64 / SAMPLE_RATE as f64;
    let need_downsample = actual_rate != SAMPLE_RATE;
    let need_mono = actual_channels > 1;

    let buffer_clone = Arc::clone(&buffer);
    let stream = device.build_input_stream(
      &config,
      move |data: &[f32], _: &cpal::InputCallbackInfo| {
        // Step 1: Convert to mono if needed (take first channel)
        let mono: Vec<f32> = if need_mono {
          data.chunks(actual_channels).map(|ch| ch[0]).collect()
        } else {
          data.to_vec()
        };

        // Step 2: Downsample if needed (simple decimation)
        let resampled: Vec<i16> = if need_downsample {
          let mut result = Vec::new();
          let mut accum = 0.0f64;
          for &s in &mono {
            accum += 1.0;
            if accum >= downsample_ratio {
              accum -= downsample_ratio;
              result.push((s * 32767.0).clamp(-32768.0, 32767.0) as i16);
            }
          }
          result
        } else {
          mono.iter()
            .map(|&s| (s * 32767.0).clamp(-32768.0, 32767.0) as i16)
            .collect()
        };

        let mut buf = buffer_clone.lock().unwrap();
        buf.extend_from_slice(&resampled);

        while buf.len() >= frame_size {
          let frame: Vec<i16> = buf.drain(..frame_size).collect();
          let _ = tx.send(frame);
        }
      },
      |err| {
        log::error!("audio input stream error: {}", err);
      },
      None,
    )?;

    stream.play()?;

    Ok((Self { stream: Some(stream) }, rx))
  }

  pub fn stop(&mut self) {
    self.stream.take();
  }
}

/// Persistent streaming audio player.
/// Create once, feed chunks continuously — no gaps between chunks.
pub struct StreamingPlayer {
  buffer: Arc<Mutex<VecDeque<i16>>>,
  _stream_keepalive: std::sync::mpsc::Sender<()>,
}

impl StreamingPlayer {
  /// Start a persistent output stream on a background thread.
  /// The stream pulls from an internal buffer. Feed it with `push()`.
  pub fn start() -> Result<Self, BoxError> {
    let buffer: Arc<Mutex<VecDeque<i16>>> = Arc::new(Mutex::new(VecDeque::new()));
    let buffer_clone = Arc::clone(&buffer);
    let (keepalive_tx, keepalive_rx) = std::sync::mpsc::channel::<()>();

    std::thread::spawn(move || {
      let host = cpal::default_host();
      let device = match host.default_output_device() {
        Some(d) => d,
        None => {
          log::error!("No output audio device");
          return;
        }
      };

      // Try native sample rate, fall back to 16kHz
      let default_config = device.default_output_config().ok();
      let (out_rate, out_channels) = default_config
        .as_ref()
        .map(|c| (c.sample_rate().0, c.channels()))
        .unwrap_or((OUTPUT_SAMPLE_RATE, CHANNELS));

      let config = StreamConfig {
        channels: out_channels,
        sample_rate: cpal::SampleRate(out_rate),
        buffer_size: cpal::BufferSize::Default,
      };

      // Kokoro outputs at 24kHz, device might be 48kHz — upsample if needed
      let upsample_ratio = out_rate as f64 / OUTPUT_SAMPLE_RATE as f64;
      let need_upsample = out_rate != SAMPLE_RATE;
      let ch = out_channels as usize;

      let buf = buffer_clone;
      let mut frac_index = 0.0f64;

      let stream = device.build_output_stream(
        &config,
        move |output: &mut [f32], _: &cpal::OutputCallbackInfo| {
          let mut locked = buf.lock().unwrap();
          // Output is interleaved channels
          for frame in output.chunks_mut(ch) {
            let sample = if need_upsample {
              // Upsample: repeat samples to match output rate
              frac_index += 1.0;
              if frac_index >= upsample_ratio {
                frac_index -= upsample_ratio;
                locked.pop_front().unwrap_or(0) as f32 / 32767.0
              } else {
                // Hold last sample
                locked.front().copied().unwrap_or(0) as f32 / 32767.0
              }
            } else {
              locked.pop_front().unwrap_or(0) as f32 / 32767.0
            };

            for ch_sample in frame.iter_mut() {
              *ch_sample = sample;
            }
          }
        },
        |err| log::error!("Audio output error: {}", err),
        None,
      );

      match stream {
        Ok(s) => {
          if let Err(e) = s.play() {
            log::error!("Failed to play output stream: {}", e);
            return;
          }
          log::info!("Audio output stream started ({}Hz, {}ch)", out_rate, out_channels);
          // Keep stream alive until keepalive sender is dropped
          let _ = keepalive_rx.recv();
          drop(s);
        }
        Err(e) => log::error!("Failed to build output stream: {}", e),
      }
    });

    Ok(Self {
      buffer,
      _stream_keepalive: keepalive_tx,
    })
  }

  /// Push PCM samples (16kHz mono i16) into the playback buffer.
  /// The output stream continuously drains this buffer.
  pub fn push(&self, samples: &[i16]) {
    let mut buf = self.buffer.lock().unwrap();
    buf.extend(samples.iter());
  }

  /// Check how many samples are buffered (for flow control).
  pub fn buffered_samples(&self) -> usize {
    self.buffer.lock().unwrap().len()
  }
}

/// Legacy single-shot playback (kept for compatibility).
pub struct AudioPlayback;

impl AudioPlayback {
  pub async fn play_pcm(data: Vec<i16>) -> Result<(), BoxError> {
    let handle = tokio::task::spawn_blocking(move || -> Result<(), BoxError> {
      let player = StreamingPlayer::start()?;
      // Deadline scales with the clip's real duration (+ margin) so long replies
      // aren't silently truncated by a fixed cap.
      let audio_secs = data.len() as f64 / OUTPUT_SAMPLE_RATE as f64;
      let deadline = std::time::Instant::now()
        + std::time::Duration::from_secs_f64(audio_secs + 5.0);
      player.push(&data);
      loop {
        if player.buffered_samples() == 0 {
          // The in-process buffer is empty but the device still has audio
          // queued; wait out device/render latency so word-final sounds aren't
          // clipped before we tear the stream down.
          std::thread::sleep(std::time::Duration::from_millis(250));
          break;
        }
        if std::time::Instant::now() >= deadline {
          log::warn!(
            "play_pcm hit deadline with {} samples still buffered; truncating",
            player.buffered_samples()
          );
          break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
      }
      Ok(())
    });
    handle.await??;
    Ok(())
  }
}
