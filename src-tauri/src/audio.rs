use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::StreamConfig;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

pub const SAMPLE_RATE: u32 = 16000;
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

    let config = StreamConfig {
      channels: CHANNELS,
      sample_rate: cpal::SampleRate(SAMPLE_RATE),
      buffer_size: cpal::BufferSize::Default,
    };

    let (tx, rx) = mpsc::unbounded_channel::<Vec<i16>>();
    let buffer: Arc<Mutex<Vec<i16>>> = Arc::new(Mutex::new(Vec::with_capacity(frame_size)));

    let buffer_clone = Arc::clone(&buffer);
    let stream = device.build_input_stream(
      &config,
      move |data: &[f32], _: &cpal::InputCallbackInfo| {
        let samples: Vec<i16> = data
          .iter()
          .map(|&s| (s * 32767.0).clamp(-32768.0, 32767.0) as i16)
          .collect();

        let mut buf = buffer_clone.lock().unwrap();
        buf.extend_from_slice(&samples);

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

pub struct AudioPlayback;

impl AudioPlayback {
  pub async fn play_pcm(data: Vec<i16>) -> Result<(), BoxError> {
    let handle = tokio::task::spawn_blocking(move || -> Result<(), BoxError> {
      let host = cpal::default_host();
      let device = host
        .default_output_device()
        .ok_or("no default output device available")?;

      let config = StreamConfig {
        channels: CHANNELS,
        sample_rate: cpal::SampleRate(SAMPLE_RATE),
        buffer_size: cpal::BufferSize::Default,
      };

      let samples: Arc<Mutex<VecDeque<i16>>> =
        Arc::new(Mutex::new(VecDeque::from(data)));
      let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
      let done_clone = Arc::clone(&done);
      let samples_clone = Arc::clone(&samples);

      let stream = device.build_output_stream(
        &config,
        move |output: &mut [f32], _: &cpal::OutputCallbackInfo| {
          let mut buf = samples_clone.lock().unwrap();
          for sample in output.iter_mut() {
            if let Some(s) = buf.pop_front() {
              *sample = s as f32 / 32767.0;
            } else {
              *sample = 0.0;
              done_clone.store(true, std::sync::atomic::Ordering::Relaxed);
            }
          }
        },
        |err| {
          log::error!("audio output stream error: {}", err);
        },
        None,
      )?;

      stream.play()?;

      let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
      while !done.load(std::sync::atomic::Ordering::Relaxed) {
        if std::time::Instant::now() >= deadline {
          return Err("audio playback timed out after 30s".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
      }

      // Brief pause to let the final buffer drain
      std::thread::sleep(std::time::Duration::from_millis(50));

      Ok(())
    });

    handle.await??;
    Ok(())
  }
}
