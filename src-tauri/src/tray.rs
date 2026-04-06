use crate::state::AppStatus;
use tauri::{image::Image, tray::TrayIconBuilder, AppHandle, Runtime};

const ICON_IDLE: &[u8] = include_bytes!("../icons/tray-idle.png");
const ICON_ACTIVE: &[u8] = include_bytes!("../icons/tray-active.png");
const ICON_PROCESSING: &[u8] = include_bytes!("../icons/tray-processing.png");
const ICON_ERROR: &[u8] = include_bytes!("../icons/tray-error.png");

pub fn create_tray<R: Runtime>(app: &AppHandle<R>) -> Result<(), Box<dyn std::error::Error>> {
  let icon = Image::from_bytes(ICON_IDLE)?;
  TrayIconBuilder::with_id("main")
    .icon(icon)
    .tooltip("Jarvis — Idle")
    .build(app)?;
  Ok(())
}

pub fn update_tray_icon<R: Runtime>(
  app: &AppHandle<R>,
  status: AppStatus,
) -> Result<(), Box<dyn std::error::Error>> {
  let (icon_bytes, tooltip) = match status {
    AppStatus::Idle => (ICON_IDLE, "Jarvis — Listening for wake word"),
    AppStatus::Active => (ICON_ACTIVE, "Jarvis — Active"),
    AppStatus::Processing => (ICON_PROCESSING, "Jarvis — Agent working..."),
    AppStatus::Error => (ICON_ERROR, "Jarvis — Error"),
  };
  if let Some(tray) = app.tray_by_id("main") {
    let icon = Image::from_bytes(icon_bytes)?;
    tray.set_icon(Some(icon))?;
    tray.set_tooltip(Some(tooltip))?;
  }
  Ok(())
}
