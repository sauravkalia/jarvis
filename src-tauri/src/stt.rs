use std::path::Path;
use std::sync::Arc;
use tokio::sync::mpsc;
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

#[derive(Debug, Clone)]
pub struct SttConfig {
  pub model_path: String,
  pub language: Option<String>,
  pub n_threads: i32,
  pub translate: bool,
}

impl Default for SttConfig {
  fn default() -> Self {
    Self {
      model_path: String::new(),
      language: Some("en".to_string()),
      n_threads: 4,
      translate: false,
    }
  }
}

pub struct Stt {
  ctx: Arc<WhisperContext>,
  cfg: SttConfig,
}

impl Stt {
  pub fn new(cfg: SttConfig) -> Result<Self, String> {
    if !Path::new(&cfg.model_path).exists() {
      return Err(format!(
        "whisper model not found at {}. Download e.g. ggml-large-v3-turbo-q5_0.bin from huggingface.co/ggerganov/whisper.cpp",
        cfg.model_path
      ));
    }
    let ctx = WhisperContext::new_with_params(&cfg.model_path, WhisperContextParameters::default())
      .map_err(|e| format!("whisper context load failed: {}", e))?;
    log::info!("whisper model loaded: {}", cfg.model_path);
    Ok(Self { ctx: Arc::new(ctx), cfg })
  }

  pub fn transcribe(&self, samples_i16: &[i16]) -> Result<String, String> {
    let samples_f32: Vec<f32> = samples_i16.iter().map(|&s| s as f32 / 32768.0).collect();

    let mut state = self
      .ctx
      .create_state()
      .map_err(|e| format!("whisper state create failed: {}", e))?;

    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    params.set_n_threads(self.cfg.n_threads);
    params.set_translate(self.cfg.translate);
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_special(false);
    params.set_print_timestamps(false);
    params.set_no_context(true);
    params.set_suppress_blank(true);
    if let Some(lang) = &self.cfg.language {
      params.set_language(Some(lang.as_str()));
    }

    state
      .full(params, &samples_f32)
      .map_err(|e| format!("whisper inference failed: {}", e))?;

    let n = state
      .full_n_segments()
      .map_err(|e| format!("whisper segment count failed: {}", e))?;

    let mut text = String::new();
    for i in 0..n {
      let seg = state
        .full_get_segment_text(i)
        .map_err(|e| format!("whisper segment read failed: {}", e))?;
      text.push_str(&seg);
    }
    Ok(text.trim().to_string())
  }
}

pub async fn run(
  stt: Arc<Stt>,
  mut utterance_rx: mpsc::UnboundedReceiver<Vec<i16>>,
  text_tx: mpsc::UnboundedSender<String>,
) {
  while let Some(utt) = utterance_rx.recv().await {
    let stt = Arc::clone(&stt);
    let started = std::time::Instant::now();
    let result = tokio::task::spawn_blocking(move || stt.transcribe(&utt)).await;

    match result {
      Ok(Ok(text)) => {
        let elapsed = started.elapsed();
        if text.is_empty() {
          log::debug!("stt: empty transcript ({:?})", elapsed);
          continue;
        }
        log::info!("stt: \"{}\" ({:?})", text, elapsed);
        if text_tx.send(text).is_err() {
          return;
        }
      }
      Ok(Err(e)) => log::error!("stt error: {}", e),
      Err(e) => log::error!("stt task join error: {}", e),
    }
  }
}
