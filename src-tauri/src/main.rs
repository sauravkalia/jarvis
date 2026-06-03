// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use jarvis_lib::agent::AgentManager;
use jarvis_lib::audio::AudioCapture;
use jarvis_lib::config::Config;
use jarvis_lib::gemini::{FunctionCall, FunctionResult, GeminiClient, Turn};
use jarvis_lib::intents::{default_registry, IntentCtx, IntentRegistry};
use jarvis_lib::memory::{self, MemoryStore, TraceEntry};
use jarvis_lib::state::{AppState, AppStatus};
use jarvis_lib::stt::{self, Stt, SttConfig};
use jarvis_lib::tray::{create_tray, update_tray_icon};
use jarvis_lib::tts::{GeminiTts, GeminiTtsConfig, PiperConfig, PiperTts, Tts, TtsConfig};
use jarvis_lib::vad::{self, VadConfig};
use jarvis_lib::wake_word::{EnergyDetector, WakeWordDetector, WakeWordEngine};
use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::mpsc;

/// Start audio capture on a blocking thread so the non-Send cpal::Stream
/// stays on that thread. Returns just the Send-safe receiver.
/// The capture runs until the returned `Sender` is dropped (stop signal).
fn start_audio_capture_thread(
  frame_size: usize,
) -> Result<(mpsc::UnboundedReceiver<Vec<i16>>, std::sync::mpsc::Sender<()>), String> {
  let (ready_tx, ready_rx) = std::sync::mpsc::channel();
  let (stop_tx, stop_rx) = std::sync::mpsc::channel::<()>();

  std::thread::spawn(move || match AudioCapture::start(frame_size) {
    Ok((capture, rx)) => {
      ready_tx.send(Ok(rx)).ok();
      let _ = stop_rx.recv();
      drop(capture);
    }
    Err(e) => {
      ready_tx.send(Err(format!("{e}"))).ok();
    }
  });

  let rx = ready_rx
    .recv()
    .map_err(|e| format!("Audio thread died: {e}"))??;
  Ok((rx, stop_tx))
}

fn update_status(app: &AppHandle, _state: &Arc<AppState>, status: AppStatus) {
  if let Err(e) = update_tray_icon(app, status) {
    log::error!("Failed to update tray icon: {e}");
  }
  let status_str = match status {
    AppStatus::Idle => "idle",
    AppStatus::Active => "listening",
    AppStatus::Processing => "processing",
    AppStatus::Error => "error",
  };
  let _ = app.emit("jarvis-status", status_str);
}

/// Emit a UI state directly (richer than the tray's 4 AppStatus variants:
/// idle/sleeping/listening/processing/working/speaking/notification/error).
fn emit_ui(app: &AppHandle, status: &str) {
  let _ = app.emit("jarvis-status", status);
}

/// Push the assistant's spoken text to the frontend speech bubble.
fn emit_speech(app: &AppHandle, text: &str) {
  let _ = app.emit("jarvis-speech", text);
}

fn main() {
  let env_path = std::env::current_dir()
    .ok()
    .map(|p| p.join(".env"))
    .or_else(|| {
      std::env::current_exe().ok().and_then(|p| {
        p.parent()
          .and_then(|p| p.parent())
          .and_then(|p| p.parent())
          .map(|p| p.join(".env"))
      })
    });
  if let Some(path) = &env_path {
    let _ = dotenvy::from_path(path);
  }
  let _ = dotenvy::dotenv();

  if std::env::var("RUST_LOG").is_err() {
    std::env::set_var("RUST_LOG", "jarvis=info,jarvis_lib=info");
  }
  env_logger::init();

  let config = match Config::load() {
    Ok(c) => c,
    Err(e) => {
      log::error!("Config error: {e}");
      eprintln!("Config error: {e}");
      std::process::exit(1);
    }
  };

  let api_key = match config.gemini_api_key() {
    Ok(k) => k,
    Err(e) => {
      log::error!("{e}");
      eprintln!("{e}");
      std::process::exit(1);
    }
  };

  let agent_config = config.default_agent().cloned().unwrap_or_else(|| {
    log::warn!("No default agent configured, using built-in defaults");
    jarvis_lib::config::AgentConfig {
      command: "claude".into(),
      args: vec!["-p".into(), "You are Jarvis, a voice assistant. Be concise.".into()],
      resume: false,
      cwd: String::new(),
      allowed_tools: vec![],
      default: true,
    }
  });

  let model = config.gemini.model.clone();
  let silence_timeout_secs = config.general.silence_timeout_secs;
  let stt_cfg = SttConfig {
    model_path: if config.stt.model_path.trim().is_empty() {
      jarvis_lib::config::default_stt_model()
    } else {
      config.stt.model_path.clone()
    },
    ..Default::default()
  };
  let tts_cfg = TtsConfig {
    voice: config.tts.voice.clone(),
    rate: config.tts.rate,
  };
  let gemini_tts_enabled = config.gemini_tts.enabled;
  let gemini_tts_cfg = GeminiTtsConfig {
    api_key: api_key.clone(),
    model: config.gemini_tts.model.clone(),
    voice: config.gemini_tts.voice.clone(),
  };
  let piper_enabled = config.piper.enabled;
  let piper_cfg = PiperConfig {
    binary: config.piper.binary.clone(),
    model_path: config.piper.model_path.clone(),
    sample_rate: config.piper.sample_rate,
  };
  let state = AppState::new(config);

  tauri::Builder::default()
    .plugin(tauri_plugin_opener::init())
    .setup(move |app| {
      let app_handle = app.handle().clone();
      let state = Arc::clone(&state);
      let api_key = api_key.clone();
      let model = model.clone();
      let agent_config = agent_config.clone();
      let stt_cfg = stt_cfg.clone();
      let tts_cfg = tts_cfg.clone();
      let gemini_tts_cfg = gemini_tts_cfg.clone();
      let piper_cfg = piper_cfg.clone();

      create_tray(&app_handle)?;

      // Full-width transparent strip across the bottom of the primary monitor.
      // The character lives centered in this strip; the rest of the strip is
      // click-through. Because Tauri transparent windows receive no mousemove,
      // a cursor-position poll toggles set_ignore_cursor_events so the sprite
      // region is interactive (eye-tracking + clicks) and everything else
      // passes clicks through to the apps beneath.
      if let Some(window) = app.get_webview_window("main") {
        if let Ok(Some(monitor)) = window.primary_monitor() {
          let scale = monitor.scale_factor();
          let screen = monitor.size(); // physical
          let screen_w = (screen.width as f64 / scale) as i32; // logical
          let screen_h = (screen.height as f64 / scale) as i32; // logical
          let strip_h = 340; // logical px — tall enough for sprite + speech bubble above it
          let _ = window.set_size(tauri::Size::Logical(tauri::LogicalSize::new(
            screen_w as f64,
            strip_h as f64,
          )));
          let _ = window.set_position(tauri::Position::Logical(tauri::LogicalPosition::new(
            0.0,
            (screen_h - strip_h) as f64,
          )));
          log::info!("Overlay strip {}x{} anchored at screen bottom", screen_w, strip_h);
        }
        // Start fully click-through; the poll task carves out the sprite region.
        let _ = window.set_ignore_cursor_events(true);
        spawn_cursor_passthrough(app.handle().clone(), window.clone());
      }

      tauri::async_runtime::spawn(async move {
        orchestration_loop(
          app_handle,
          state,
          api_key,
          model,
          agent_config,
          stt_cfg,
          tts_cfg,
          gemini_tts_cfg,
          gemini_tts_enabled,
          piper_cfg,
          piper_enabled,
          silence_timeout_secs,
        )
        .await;
      });

      Ok(())
    })
    .on_window_event(|_window, event| {
      if let tauri::WindowEvent::Destroyed = event {
        log::info!("Window destroyed, cleaning up");
      }
    })
    .run(tauri::generate_context!())
    .expect("error while running tauri application");
}

/// Poll the global cursor ~30x/sec and make the overlay interactive only while
/// the cursor is over the centered character column; click-through elsewhere.
/// Tauri transparent windows get no mousemove, so this is how the sprite stays
/// clickable while the rest of the full-width strip lets clicks fall through.
fn spawn_cursor_passthrough(app: AppHandle, window: tauri::WebviewWindow) {
  tauri::async_runtime::spawn(async move {
    const HIT_HALF_W: f64 = 150.0; // logical px each side of screen center
    let mut interactive = false;
    let mut tick = tokio::time::interval(Duration::from_millis(33));
    loop {
      tick.tick().await;
      let scale = window.scale_factor().unwrap_or(1.0);
      let (pos, size) = match (window.outer_position(), window.outer_size()) {
        (Ok(p), Ok(s)) => (p, s),
        _ => continue,
      };
      let cursor = match app.cursor_position() {
        Ok(c) => c,
        Err(_) => continue,
      };
      // All in physical pixels.
      let center_x = pos.x as f64 + size.width as f64 / 2.0;
      let half_w = HIT_HALF_W * scale;
      let within_x = (cursor.x - center_x).abs() <= half_w;
      let within_y =
        cursor.y >= pos.y as f64 && cursor.y <= pos.y as f64 + size.height as f64;
      let over_sprite = within_x && within_y;
      if over_sprite != interactive {
        interactive = over_sprite;
        let _ = window.set_ignore_cursor_events(!interactive);
      }
    }
  });
}

async fn orchestration_loop(
  app: AppHandle,
  state: Arc<AppState>,
  api_key: String,
  model: String,
  agent_config: jarvis_lib::config::AgentConfig,
  stt_cfg: SttConfig,
  tts_cfg: TtsConfig,
  gemini_tts_cfg: GeminiTtsConfig,
  gemini_tts_enabled: bool,
  piper_cfg: PiperConfig,
  piper_enabled: bool,
  silence_timeout_secs: u64,
) {
  // One-time init: load whisper, prepare TTS, build Gemini client
  let stt = match Stt::new(stt_cfg) {
    Ok(s) => Arc::new(s),
    Err(e) => {
      log::error!("STT init failed: {e}");
      eprintln!("STT init failed: {e}");
      *state.status.lock().await = AppStatus::Error;
      update_status(&app, &state, AppStatus::Error);
      return;
    }
  };

  let tts = Arc::new(Tts::new(tts_cfg));
  tts.warm_up().await;

  let gemini_tts: Option<Arc<GeminiTts>> = if gemini_tts_enabled {
    log::info!("gemini-tts enabled (voice={}, model={})", gemini_tts_cfg.voice, gemini_tts_cfg.model);
    Some(Arc::new(GeminiTts::new(gemini_tts_cfg)))
  } else {
    log::info!("gemini-tts disabled");
    None
  };

  let piper_tts: Option<Arc<PiperTts>> = if piper_enabled {
    if piper_cfg.model_path.trim().is_empty() {
      log::warn!("piper enabled but model_path is empty; piper disabled");
      None
    } else {
      log::info!("piper enabled (binary={}, model={}, rate={})",
        piper_cfg.binary, piper_cfg.model_path, piper_cfg.sample_rate);
      Some(Arc::new(PiperTts::new(piper_cfg)))
    }
  } else {
    log::info!("piper disabled");
    None
  };

  let registry = Arc::new(default_registry());
  log::info!("intents: registered {:?}", registry.names());
  let declarations = Arc::new(registry.declarations());

  let memory: Option<Arc<MemoryStore>> = match MemoryStore::open() {
    Ok(m) => Some(Arc::new(m)),
    Err(e) => {
      log::error!("memory init failed ({e}); trace logging disabled");
      None
    }
  };

  let gemini = Arc::new(GeminiClient::new(api_key, model));
  let silence_timeout = Duration::from_secs(silence_timeout_secs);

  loop {
    // ------- Wake-word phase -------
    let detector = EnergyDetector::default_config();
    let frame_size = detector.frame_length();

    let (audio_rx, wake_stop_tx) = match start_audio_capture_thread(frame_size) {
      Ok(v) => v,
      Err(e) => {
        log::error!("Failed to start audio capture: {e}");
        *state.status.lock().await = AppStatus::Error;
        update_status(&app, &state, AppStatus::Error);
        tokio::time::sleep(Duration::from_secs(5)).await;
        continue;
      }
    };

    let wake_result = WakeWordDetector::start(Box::new(detector), audio_rx)
      .map_err(|e| format!("Failed to start wake word detector: {e}"));
    let mut wake_rx = match wake_result {
      Ok(rx) => rx,
      Err(msg) => {
        log::error!("{msg}");
        drop(wake_stop_tx);
        *state.status.lock().await = AppStatus::Error;
        update_status(&app, &state, AppStatus::Error);
        tokio::time::sleep(Duration::from_secs(5)).await;
        continue;
      }
    };

    eprintln!("[Jarvis] Listening... speak loudly to activate (energy-based detection)");
    log::info!("Listening for wake word...");
    *state.status.lock().await = AppStatus::Idle;
    update_status(&app, &state, AppStatus::Idle);

    if wake_rx.recv().await.is_none() {
      log::warn!("Wake word channel closed unexpectedly");
      drop(wake_stop_tx);
      continue;
    }

    eprintln!("[Jarvis] Voice detected!");
    log::info!("Wake word detected — entering session");
    drop(wake_rx);
    drop(wake_stop_tx);

    *state.status.lock().await = AppStatus::Active;
    update_status(&app, &state, AppStatus::Active);

    // ------- Session phase -------
    if let Err(e) = run_session(
      &app,
      &state,
      Arc::clone(&stt),
      Arc::clone(&tts),
      gemini_tts.as_ref().map(Arc::clone),
      piper_tts.as_ref().map(Arc::clone),
      Arc::clone(&gemini),
      Arc::clone(&registry),
      Arc::clone(&declarations),
      memory.as_ref().map(Arc::clone),
      &agent_config,
      silence_timeout,
    )
    .await
    {
      log::error!("Session error: {e}");
    }

    log::info!("Session ended, returning to wake word detection");
    *state.status.lock().await = AppStatus::Idle;
    update_status(&app, &state, AppStatus::Idle);
  }
}

async fn run_session(
  app: &AppHandle,
  state: &Arc<AppState>,
  stt: Arc<Stt>,
  tts: Arc<Tts>,
  gemini_tts: Option<Arc<GeminiTts>>,
  piper_tts: Option<Arc<PiperTts>>,
  gemini: Arc<GeminiClient>,
  registry: Arc<IntentRegistry>,
  declarations: Arc<Vec<serde_json::Value>>,
  memory: Option<Arc<MemoryStore>>,
  agent_config: &jarvis_lib::config::AgentConfig,
  silence_timeout: Duration,
) -> Result<(), String> {
  // 1024 sample frames at 16kHz = 64ms — small enough for responsive VAD
  let frame_size = 1024;
  let (audio_rx, audio_stop_tx) = start_audio_capture_thread(frame_size)?;

  let (utt_tx, utt_rx) = mpsc::unbounded_channel::<Vec<i16>>();
  let (text_tx, mut text_rx) = mpsc::unbounded_channel::<String>();
  let (pause_tx, pause_rx) = mpsc::unbounded_channel::<bool>();

  let vad_handle = tokio::spawn(vad::run(VadConfig::default(), audio_rx, utt_tx, pause_rx));
  let stt_handle = tokio::spawn(stt::run(Arc::clone(&stt), utt_rx, text_tx));

  let launch_dir = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
  let mut agent = AgentManager::new(agent_config.clone(), launch_dir);
  let mut history: Vec<Turn> = Vec::new();
  let mut last_active = Instant::now();

  loop {
    let elapsed = last_active.elapsed();
    if elapsed >= silence_timeout {
      log::info!("Silence timeout, ending session");
      break;
    }
    let remaining = silence_timeout - elapsed;

    let user_text = tokio::select! {
      maybe = text_rx.recv() => match maybe {
        Some(t) => t,
        None => break,
      },
      _ = tokio::time::sleep(remaining) => break,
    };

    if user_text.trim().is_empty() {
      continue;
    }

    last_active = Instant::now();
    let _ = pause_tx.send(true);
    history.push(Turn::user_text(&user_text));

    let mut iters = 0;
    loop {
      iters += 1;
      if iters > 8 {
        log::warn!("Too many tool iterations in one turn; cutting off");
        break;
      }

      emit_ui(app, "processing"); // thinking — typing sprite
      let resp = match gemini.step(&history, &declarations).await {
        Ok(r) => r,
        Err(e) => {
          log::error!("Gemini error: {e}");
          emit_ui(app, "error");
          let msg = "Sorry, I had trouble reaching my brain.";
          emit_speech(app, msg);
          speak_with_fallback(piper_tts.as_deref(), gemini_tts.as_deref(), &tts, msg).await;
          break;
        }
      };
      history.push(resp.model_turn.clone());

      if !resp.calls.is_empty() {
        *state.status.lock().await = AppStatus::Processing;
        let _ = update_tray_icon(app, AppStatus::Processing);
        emit_ui(app, "working"); // executing intents — lively activity sprites

        let mut results = Vec::with_capacity(resp.calls.len());
        for call in resp.calls {
          let r = dispatch_intent(call, &registry, &mut agent, memory.as_deref()).await;
          results.push(r);
        }
        history.push(Turn::tool_results(&results));

        *state.status.lock().await = AppStatus::Active;
        let _ = update_tray_icon(app, AppStatus::Active);
        continue; // back to top — re-emits "processing"
      }

      if let Some(text) = resp.text {
        emit_ui(app, "speaking");
        emit_speech(app, &text);
        speak_with_fallback(piper_tts.as_deref(), gemini_tts.as_deref(), &tts, &text).await;
      }
      break;
    }

    *state.status.lock().await = AppStatus::Active;
    update_status(app, state, AppStatus::Active);
    let _ = pause_tx.send(false);
    last_active = Instant::now();
  }

  // Cleanup
  drop(audio_stop_tx);
  vad_handle.abort();
  stt_handle.abort();

  if let Some(sid) = agent.session_id() {
    *state.session_id.lock().await = Some(sid.to_string());
  }

  Ok(())
}

async fn speak_with_fallback(
  piper: Option<&PiperTts>,
  gemini_tts: Option<&GeminiTts>,
  fallback: &Tts,
  text: &str,
) {
  if let Some(p) = piper {
    match p.speak(text).await {
      Ok(()) => return,
      Err(e) => log::warn!("Piper TTS failed ({e}); trying Gemini TTS"),
    }
  }
  if let Some(g) = gemini_tts {
    match g.speak(text).await {
      Ok(()) => return,
      Err(e) => log::warn!("Gemini TTS failed ({e}); falling back to macOS say"),
    }
  }
  let _ = fallback.speak(text).await;
}

async fn dispatch_intent(
  call: FunctionCall,
  registry: &IntentRegistry,
  agent: &mut AgentManager,
  memory: Option<&MemoryStore>,
) -> FunctionResult {
  log::info!("intent dispatch: {} args={}", call.name, call.args);
  let started = std::time::Instant::now();
  let ts = memory::now_ms();

  let response = match registry.get(&call.name) {
    Some(intent) => {
      let mut ctx = IntentCtx { agent };
      match intent.execute(call.args.clone(), &mut ctx).await {
        Ok(v) => v,
        Err(e) => json!({ "error": e }),
      }
    }
    None => {
      log::warn!("Unknown intent: {}", call.name);
      json!({ "error": format!("Unknown intent: {}", call.name) })
    }
  };

  let duration_ms = started.elapsed().as_millis() as i64;
  if let Some(mem) = memory {
    let error_msg = response
      .get("error")
      .and_then(|v| v.as_str())
      .map(String::from);
    let status = if error_msg.is_some() { "error" } else { "ok" };
    let trace = TraceEntry {
      ts,
      intent: call.name.clone(),
      args_json: serde_json::to_string(&call.args).ok(),
      result_status: status.into(),
      error_msg,
      duration_ms,
    };
    if let Err(e) = mem.log_trace(trace) {
      log::warn!("trace log failed: {e}");
    }
  }

  FunctionResult { name: call.name, response }
}
