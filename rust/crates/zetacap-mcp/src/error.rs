use thiserror::Error;

#[derive(Debug, Error)]
pub enum McpError {
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("Core error: {0}")]
    Core(#[from] zetacap_core::CoreError),

    #[error("Invalid parameters: {0}")]
    InvalidParams(String),

    #[error("Tool execution failed: {0}")]
    ToolExecution(String),

    #[error("Protocol error ({code}): {message}")]
    Protocol { code: i64, message: String },
}

pub type Result<T> = std::result::Result<T, McpError>;
