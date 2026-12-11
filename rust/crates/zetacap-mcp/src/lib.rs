//! Model Context Protocol (MCP) stdio JSON-RPC 2.0 server for ZetaCap Studio.

pub mod backend;
pub mod error;
pub mod jobs;
pub mod logging;
pub mod protocol;
pub mod server;
pub mod tools;
pub mod transcript_cache;
pub mod transport;

pub use backend::{CompileSegment, McpBackend, NativeStudioBackend, ProgressCallback, RenderRequest};
pub use error::{McpError, Result};
pub use jobs::{RenderJob, RenderJobRegistry, RenderJobStatus};
pub use protocol::{
    ImplementationInfo, IncomingMessage, InitializeParams, InitializeResult, JsonRpcError,
    JsonRpcResponse, McpToolDefinition, ServerCapabilities, ToolCallParams, ToolCallResult,
    ToolContent, ToolsCapability, ToolsListResult,
};
pub use server::{McpServer, McpServerConfig};
pub use tools::all_tool_definitions;
pub use transcript_cache::{
    clean_path_str, format_captions_markdown, format_rectification_markdown, md5_hex,
    normalize_abs_path, rectify_words, CachedTranscript, TranscriptCache, TranscriptHistoryEntry,
};
pub use transport::{process_raw_line, serve_streams, RpcHandler};
pub use zetacap_core;

use std::io::{BufReader, BufWriter};
use zetacap_core::AppConfig;

/// Launches the synchronous stdio MCP server over `stdin`/`stdout`.
/// All diagnostic logging goes strictly to `stderr` and `~/.zetacap/logs/zetacap.log`.
pub fn run_stdio_server() -> Result<()> {
    run_stdio_server_with_config(AppConfig::load())
}

/// Launches the synchronous stdio MCP server with an explicit `AppConfig`.
pub fn run_stdio_server_with_config(app_config: AppConfig) -> Result<()> {
    let log_file = AppConfig::logs_dir().join("zetacap.log");
    logging::init_log_file(&log_file, true);
    logging::info("--- ZetaCap MCP Stdio Server Started ---");

    let server = McpServer::with_app_config(app_config);
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let reader = BufReader::new(stdin.lock());
    let writer = BufWriter::new(stdout.lock());

    transport::serve_streams(reader, writer, &server)
}
