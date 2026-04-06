use jarvis_lib::config::Config;
use jarvis_lib::state::{AppState, AppStatus};

#[test]
fn test_app_status_values() {
  let idle = AppStatus::Idle;
  let active = AppStatus::Active;
  let processing = AppStatus::Processing;
  let error = AppStatus::Error;

  assert_eq!(idle, AppStatus::Idle);
  assert_eq!(active, AppStatus::Active);
  assert_eq!(processing, AppStatus::Processing);
  assert_eq!(error, AppStatus::Error);

  // Different variants are not equal
  assert_ne!(idle, active);
  assert_ne!(active, processing);
  assert_ne!(processing, error);
}

#[test]
fn test_app_status_clone() {
  let status = AppStatus::Active;
  let cloned = status;
  assert_eq!(status, cloned);
}

#[test]
fn test_app_status_debug() {
  assert_eq!(format!("{:?}", AppStatus::Idle), "Idle");
  assert_eq!(format!("{:?}", AppStatus::Active), "Active");
  assert_eq!(format!("{:?}", AppStatus::Processing), "Processing");
  assert_eq!(format!("{:?}", AppStatus::Error), "Error");
}

#[tokio::test]
async fn test_state_transitions() {
  let config = Config::from_str(jarvis_lib::config::DEFAULT_CONFIG).unwrap();
  let state = AppState::new(config);

  // Initial state is Idle
  assert_eq!(*state.status.lock().await, AppStatus::Idle);

  // Transition to Active
  *state.status.lock().await = AppStatus::Active;
  assert_eq!(*state.status.lock().await, AppStatus::Active);

  // Transition to Processing
  *state.status.lock().await = AppStatus::Processing;
  assert_eq!(*state.status.lock().await, AppStatus::Processing);

  // Transition to Error
  *state.status.lock().await = AppStatus::Error;
  assert_eq!(*state.status.lock().await, AppStatus::Error);

  // Back to Idle
  *state.status.lock().await = AppStatus::Idle;
  assert_eq!(*state.status.lock().await, AppStatus::Idle);
}

#[tokio::test]
async fn test_session_id_tracking() {
  let config = Config::from_str(jarvis_lib::config::DEFAULT_CONFIG).unwrap();
  let state = AppState::new(config);

  // Initially no session
  assert!(state.session_id.lock().await.is_none());

  // Set a session ID
  *state.session_id.lock().await = Some("session-abc-123".to_string());
  assert_eq!(
    state.session_id.lock().await.as_deref(),
    Some("session-abc-123")
  );

  // Clear the session
  *state.session_id.lock().await = None;
  assert!(state.session_id.lock().await.is_none());
}

#[tokio::test]
async fn test_state_holds_config() {
  let config = Config::from_str(jarvis_lib::config::DEFAULT_CONFIG).unwrap();
  let state = AppState::new(config);

  assert_eq!(state.config.general.wake_word, "jarvis");
  assert_eq!(state.config.gemini.model, "gemini-2.0-flash-live");
}
