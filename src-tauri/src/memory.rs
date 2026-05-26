use rusqlite::{params, Connection};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

pub struct MemoryStore {
  conn: Mutex<Connection>,
}

pub struct TraceEntry {
  pub ts: i64,
  pub intent: String,
  pub args_json: Option<String>,
  pub result_status: String,
  pub error_msg: Option<String>,
  pub duration_ms: i64,
}

impl MemoryStore {
  pub fn open() -> Result<Self, String> {
    let path = Self::db_path()?;
    if let Some(parent) = path.parent() {
      std::fs::create_dir_all(parent).map_err(|e| format!("create memory dir: {e}"))?;
    }
    let conn = Connection::open(&path).map_err(|e| format!("open {}: {e}", path.display()))?;
    Self::init_schema(&conn)?;
    log::info!("memory: opened {}", path.display());
    Ok(Self { conn: Mutex::new(conn) })
  }

  pub fn db_path() -> Result<PathBuf, String> {
    let home = dirs::home_dir().ok_or("no home dir")?;
    Ok(home.join("Library/Application Support/jarvis/memory.db"))
  }

  fn init_schema(conn: &Connection) -> Result<(), String> {
    conn
      .execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS traces (
          id            INTEGER PRIMARY KEY AUTOINCREMENT,
          ts            INTEGER NOT NULL,
          intent        TEXT NOT NULL,
          args_json     TEXT,
          result_status TEXT NOT NULL,
          error_msg     TEXT,
          duration_ms   INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_traces_ts ON traces(ts DESC);
        CREATE INDEX IF NOT EXISTS idx_traces_intent ON traces(intent);
        "#,
      )
      .map_err(|e| format!("init schema: {e}"))
  }

  pub fn log_trace(&self, t: TraceEntry) -> Result<(), String> {
    let conn = self.conn.lock().map_err(|e| format!("memory lock poisoned: {e}"))?;
    conn
      .execute(
        "INSERT INTO traces (ts, intent, args_json, result_status, error_msg, duration_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
          t.ts,
          t.intent,
          t.args_json,
          t.result_status,
          t.error_msg,
          t.duration_ms
        ],
      )
      .map_err(|e| format!("insert trace: {e}"))?;
    Ok(())
  }
}

pub fn now_ms() -> i64 {
  SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .map(|d| d.as_millis() as i64)
    .unwrap_or(0)
}
