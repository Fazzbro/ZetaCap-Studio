use thiserror::Error;

/// Errors produced by `zetacap-vfx`.
#[derive(Debug, Error)]
pub enum VfxError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Core error: {0}")]
    Core(#[from] zetacap_core::CoreError),

    #[error("Image error: {0}")]
    Image(#[from] image::ImageError),

    #[error("Font resolution/loading failed: {0}")]
    FontLoad(String),

    #[error("Invalid color literal '{0}'")]
    InvalidColor(String),

    #[error("Invalid 3D LUT (.cube): {0}")]
    InvalidLut(String),

    #[error("Render error: {0}")]
    Render(String),
}

pub type Result<T> = std::result::Result<T, VfxError>;
