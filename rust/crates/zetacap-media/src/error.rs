use thiserror::Error;

/// Errors produced by the `zetacap-media` FFmpeg decode/composite/encode pipeline.
#[derive(Debug, Error)]
pub enum MediaError {
    #[error("Core error: {0}")]
    Core(#[from] zetacap_core::CoreError),

    #[error("VFX error: {0}")]
    Vfx(#[from] zetacap_vfx::VfxError),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON parse error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("Image error: {0}")]
    Image(#[from] image::ImageError),

    #[error("FFmpeg failed during {stage}: {message}")]
    FfmpegFailed { stage: String, message: String },

    #[error("FFprobe failed: {0}")]
    FfprobeFailed(String),

    #[error("Invalid media input: {0}")]
    InvalidInput(String),

    #[error("Render cancelled by user")]
    Cancelled,

    #[error("Requested video codec is unavailable: {0}")]
    CodecUnavailable(String),
}

pub type Result<T> = std::result::Result<T, MediaError>;
