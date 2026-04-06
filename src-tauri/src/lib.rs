pub mod agent;
pub mod audio;
pub mod config;
pub mod gemini;
pub mod state;
pub mod tray;
pub mod wake_word;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
