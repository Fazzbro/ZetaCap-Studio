use thiserror::Error;

/// Errors produced by `zetacap-core`.
#[derive(Debug, Error)]
pub enum CoreError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("ZIP archive error: {0}")]
    Zip(#[from] zip::result::ZipError),

    #[error("Base64 decode error: {0}")]
    Base64(#[from] base64::DecodeError),

    #[error("Invalid preset '{path}': {reason}")]
    InvalidPreset { path: String, reason: String },

    #[error("Invalid configuration: {0}")]
    InvalidConfig(String),

    #[error("FFmpeg execution failed: {0}")]
    FfmpegError(String),

    #[error("Media file not found: {0}")]
    MediaNotFound(String),
}

pub type Result<T> = std::result::Result<T, CoreError>;
