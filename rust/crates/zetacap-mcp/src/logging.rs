//! Zero-stdout logger for `zetacap-mcp`.
//!
//! Because MCP communicates over `stdin`/`stdout` using JSON-RPC 2.0 frames,
//! **nothing** in `zetacap-mcp` may ever write logs to `stdout`. All logs go
//! strictly to `stderr` and `~/.zetacap/logs/zetacap.log`.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};
use zetacap_core::AppConfig;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

impl LogLevel {
    fn as_str(self) -> &'static str {
        match self {
            Self::Debug => "DEBUG",
            Self::Info => "INFO",
            Self::Warn => "WARN",
            Self::Error => "ERROR",
        }
    }
}

struct LoggerState {
    file: Option<File>,
    log_path: Option<PathBuf>,
    write_stderr: bool,
}

impl LoggerState {
    fn open_default() -> Self {
        let log_dir = AppConfig::logs_dir();
        let log_path = log_dir.join("zetacap.log");
        let file = open_log_file(&log_path);
        Self {
            file,
            log_path: Some(log_path),
            write_stderr: true,
        }
    }

    fn write_entry(&mut self, level: LogLevel, target: &str, msg: &str) {
        let ts = format_unix_timestamp();
        let line = format!("{ts} - {target} - {} - {msg}\n", level.as_str());

        if self.write_stderr {
            let mut err = std::io::stderr().lock();
            let _ = err.write_all(line.as_bytes());
            let _ = err.flush();
        }

        if let Some(ref mut f) = self.file {
            let _ = f.write_all(line.as_bytes());
            let _ = f.flush();
        }
    }
}

fn open_log_file(path: &Path) -> Option<File> {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    OpenOptions::new().create(true).append(true).open(path).ok()
}

fn global_logger() -> &'static Mutex<LoggerState> {
    static LOGGER: OnceLock<Mutex<LoggerState>> = OnceLock::new();
    LOGGER.get_or_init(|| Mutex::new(LoggerState::open_default()))
}

fn format_unix_timestamp() -> String {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => format!("{}.{:03}", d.as_secs(), d.subsec_millis()),
        Err(_) => "0.000".to_string(),
    }
}

/// Initializes or redirects the file log output path (useful for tests or custom log dirs).
pub fn init_log_file(path: &Path, write_stderr: bool) {
    let mut guard = global_logger().lock().unwrap_or_else(|e| e.into_inner());
    guard.file = open_log_file(path);
    guard.log_path = Some(path.to_path_buf());
    guard.write_stderr = write_stderr;
}

/// Returns the currently configured log file path, if any.
pub fn current_log_path() -> Option<PathBuf> {
    let guard = global_logger().lock().unwrap_or_else(|e| e.into_inner());
    guard.log_path.clone()
}

/// Writes a log entry strictly to `stderr` and the log file (never `stdout`).
pub fn log(level: LogLevel, target: &str, msg: impl AsRef<str>) {
    let mut guard = global_logger().lock().unwrap_or_else(|e| e.into_inner());
    guard.write_entry(level, target, msg.as_ref());
}

pub fn debug(msg: impl AsRef<str>) {
    log(LogLevel::Debug, "zetacap-mcp", msg);
}

pub fn info(msg: impl AsRef<str>) {
    log(LogLevel::Info, "zetacap-mcp", msg);
}

pub fn warn(msg: impl AsRef<str>) {
    log(LogLevel::Warn, "zetacap-mcp", msg);
}

pub fn error(msg: impl AsRef<str>) {
    log(LogLevel::Error, "zetacap-mcp", msg);
}
