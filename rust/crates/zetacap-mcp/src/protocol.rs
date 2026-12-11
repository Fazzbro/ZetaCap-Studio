//! JSON-RPC 2.0 and Model Context Protocol (MCP) wire structures.

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const JSONRPC_VERSION: &str = "2.0";
pub const DEFAULT_PROTOCOL_VERSION: &str = "2024-11-05";
pub const SUPPORTED_PROTOCOL_VERSIONS: &[&str] = &["2025-03-26", "2024-11-05"];

// Standard JSON-RPC 2.0 error codes.
pub const ERR_PARSE: i64 = -32700;
pub const ERR_INVALID_REQUEST: i64 = -32600;
pub const ERR_METHOD_NOT_FOUND: i64 = -32601;
pub const ERR_INVALID_PARAMS: i64 = -32602;
pub const ERR_INTERNAL: i64 = -32603;

/// Parsed incoming JSON-RPC 2.0 message distinguishing requests from notifications.
#[derive(Debug, Clone, PartialEq)]
pub struct IncomingMessage {
    pub jsonrpc: String,
    /// `Some(id)` for a request (even if `id` is `Value::Null`); `None` when `"id"` key was omitted (notification).
    pub id: Option<Value>,
    pub method: String,
    pub params: Option<Value>,
}

impl IncomingMessage {
    pub fn is_notification(&self) -> bool {
        self.id.is_none()
    }

    pub fn parse_value(value: Value) -> Result<Self, (Option<Value>, JsonRpcError)> {
        let Some(obj) = value.as_object() else {
            return Err((
                None,
                JsonRpcError::new(ERR_INVALID_REQUEST, "JSON-RPC message must be an object"),
            ));
        };

        let id = obj.get("id").cloned();

        // Validate id type if present (JSON-RPC 2.0 allows string, number, or null).
        if let Some(ref id_val) = id {
            if !(id_val.is_string() || id_val.is_number() || id_val.is_null()) {
                return Err((
                    Some(Value::Null),
                    JsonRpcError::new(
                        ERR_INVALID_REQUEST,
                        "JSON-RPC id must be a string, number, or null",
                    ),
                ));
            }
        }

        let jsonrpc = obj
            .get("jsonrpc")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if jsonrpc != JSONRPC_VERSION {
            return Err((
                id,
                JsonRpcError::new(ERR_INVALID_REQUEST, "jsonrpc field must be \"2.0\""),
            ));
        }

        let Some(method) = obj.get("method").and_then(|v| v.as_str()) else {
            return Err((
                id,
                JsonRpcError::new(ERR_INVALID_REQUEST, "missing or non-string method field"),
            ));
        };
        if method.trim().is_empty() {
            return Err((
                id,
                JsonRpcError::new(ERR_INVALID_REQUEST, "method name cannot be empty"),
            ));
        }

        let params = obj.get("params").cloned();

        Ok(Self {
            jsonrpc,
            id,
            method: method.to_string(),
            params,
        })
    }
}

/// Outgoing JSON-RPC 2.0 response envelope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JsonRpcResponse {
    pub jsonrpc: String,
    pub id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<JsonRpcError>,
}

impl JsonRpcResponse {
    pub fn ok(id: Value, result: Value) -> Self {
        Self {
            jsonrpc: JSONRPC_VERSION.to_string(),
            id,
            result: Some(result),
            error: None,
        }
    }

    pub fn err(id: Value, error: JsonRpcError) -> Self {
        Self {
            jsonrpc: JSONRPC_VERSION.to_string(),
            id,
            result: None,
            error: Some(error),
        }
    }
}

/// JSON-RPC 2.0 error object.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JsonRpcError {
    pub code: i64,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl JsonRpcError {
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }

    pub fn with_data(code: i64, message: impl Into<String>, data: Value) -> Self {
        Self {
            code,
            message: message.into(),
            data: Some(data),
        }
    }
}

/// MCP `initialize` request parameters.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct InitializeParams {
    pub protocol_version: Option<String>,
    pub capabilities: Value,
    pub client_info: Option<ImplementationInfo>,
}

/// Client or server implementation metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImplementationInfo {
    pub name: String,
    pub version: String,
}

/// MCP `initialize` result payload.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InitializeResult {
    pub protocol_version: String,
    pub capabilities: ServerCapabilities,
    pub server_info: ImplementationInfo,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerCapabilities {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tools: Option<ToolsCapability>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolsCapability {
    pub list_changed: bool,
}

/// MCP Tool descriptor returned by `tools/list`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpToolDefinition {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

/// MCP `tools/list` result payload.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolsListResult {
    pub tools: Vec<McpToolDefinition>,
}

/// MCP `tools/call` request parameters.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ToolCallParams {
    pub name: String,
    #[serde(default)]
    pub arguments: Option<Value>,
}

/// MCP tool content item.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ToolContent {
    Text { text: String },
}

/// MCP `tools/call` result payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolCallResult {
    pub content: Vec<ToolContent>,
    pub is_error: bool,
}

impl ToolCallResult {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            content: vec![ToolContent::Text { text: text.into() }],
            is_error: false,
        }
    }

    pub fn error_text(text: impl Into<String>) -> Self {
        Self {
            content: vec![ToolContent::Text { text: text.into() }],
            is_error: true,
        }
    }
}

pub fn negotiate_protocol_version(requested: Option<&str>) -> String {
    if let Some(req) = requested {
        if SUPPORTED_PROTOCOL_VERSIONS.contains(&req) {
            return req.to_string();
        }
    }
    DEFAULT_PROTOCOL_VERSION.to_string()
}
