//! Line-delimited JSON-RPC 2.0 transport over `BufRead` / `Write` streams.

use crate::error::Result;
use crate::protocol::{IncomingMessage, JsonRpcError, JsonRpcResponse, ERR_INVALID_REQUEST, ERR_PARSE};
use serde_json::Value;
use std::io::{BufRead, Write};

/// Handles a single JSON-RPC request value and returns an optional response.
/// Notifications (`"id"` omitted) return `None`.
pub trait RpcHandler {
    fn handle_message(&self, msg: IncomingMessage) -> Option<JsonRpcResponse>;
}

/// Processes a single raw JSON line (which may be a single JSON-RPC object or a JSON-RPC batch array)
/// and returns zero or more JSON-RPC responses serialized as a single response line (if any responses exist).
pub fn process_raw_line<H: RpcHandler>(line: &str, handler: &H) -> Option<String> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }

    let parsed: Value = match serde_json::from_str(trimmed) {
        Ok(v) => v,
        Err(e) => {
            let resp = JsonRpcResponse::err(
                Value::Null,
                JsonRpcError::new(ERR_PARSE, format!("Parse error: {e}")),
            );
            return serde_json::to_string(&resp).ok();
        }
    };

    match parsed {
        Value::Array(items) => {
            if items.is_empty() {
                let resp = JsonRpcResponse::err(
                    Value::Null,
                    JsonRpcError::new(ERR_INVALID_REQUEST, "Empty JSON-RPC batch"),
                );
                return serde_json::to_string(&resp).ok();
            }

            let mut responses = Vec::new();
            for item in items {
                match IncomingMessage::parse_value(item) {
                    Ok(msg) => {
                        if let Some(resp) = handler.handle_message(msg) {
                            responses.push(resp);
                        }
                    }
                    Err((id_opt, err)) => {
                        let id = id_opt.unwrap_or(Value::Null);
                        responses.push(JsonRpcResponse::err(id, err));
                    }
                }
            }

            if responses.is_empty() {
                None
            } else {
                serde_json::to_string(&responses).ok()
            }
        }
        other => match IncomingMessage::parse_value(other) {
            Ok(msg) => handler
                .handle_message(msg)
                .and_then(|resp| serde_json::to_string(&resp).ok()),
            Err((id_opt, err)) => {
                let id = id_opt.unwrap_or(Value::Null);
                let resp = JsonRpcResponse::err(id, err);
                serde_json::to_string(&resp).ok()
            }
        },
    }
}

/// Runs the synchronous line-delimited stdio JSON-RPC 2.0 event loop over arbitrary reader/writer streams.
pub fn serve_streams<R: BufRead, W: Write, H: RpcHandler>(
    reader: R,
    mut writer: W,
    handler: &H,
) -> Result<()> {
    for line_res in reader.lines() {
        let line = line_res?;
        if let Some(json_out) = process_raw_line(&line, handler) {
            // Single compact line per JSON-RPC response (MCP stdio framing invariant: no embedded newlines).
            writer.write_all(json_out.as_bytes())?;
            writer.write_all(b"\n")?;
            writer.flush()?;
        }
    }
    Ok(())
}
