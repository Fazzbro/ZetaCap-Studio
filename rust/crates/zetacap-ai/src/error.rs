use thiserror::Error;

/// Errors returned by `zetacap-ai` face detection, auto-zoom choreography, and Whisper transcription.
#[derive(Debug, Error)]
pub enum AiError {
    #[error("Core error: {0}")]
    Core(#[from] zetacap_core::CoreError),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("Image error: {0}")]
    Image(#[from] image::ImageError),

    #[error("Model load error: {0}")]
    ModelLoad(String),

    #[error("Inference error: {0}")]
    Inference(String),

    #[error("FFmpeg error: {0}")]
    Ffmpeg(String),

    #[error("Transcription error: {0}")]
    Transcription(String),

    #[error("Media file not found: {0}")]
    MediaNotFound(String),

    #[error("Invalid input: {0}")]
    InvalidInput(String),
}

pub type Result<T> = std::result::Result<T, AiError>;
