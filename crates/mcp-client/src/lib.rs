//! A client for the person's own MCP servers, so the chat can call their tools. A server is
//! either a command the app starts and talks to over stdio, or a streamable HTTP endpoint.
//! Servers are configured in the app's settings (or imported from Codex and Claude Code) and
//! passed in with every call: this crate keeps only the live connections, keyed by server id,
//! and reconnects when a server's configuration changes.

mod import;
mod manager;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub use import::{ImportedServer, import_servers, parse_claude, parse_codex};
pub use manager::Manager;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum McpTransport {
    Stdio {
        command: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        env: BTreeMap<String, String>,
    },
    Http {
        url: String,
        #[serde(default)]
        headers: BTreeMap<String, String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct McpServerConfig {
    pub id: String,
    pub name: String,
    pub transport: McpTransport,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct McpTool {
    pub name: String,
    pub title: Option<String>,
    pub description: Option<String>,
    /// The JSON Schema of the tool's arguments.
    pub input_schema: serde_json::Value,
    /// Whether the server says the tool only reads. A hint the server could get wrong, so the
    /// app still lets the person ask before every call.
    pub read_only: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct McpCallResult {
    /// The result's content blocks as MCP sends them (`{ type: "text", text }`, images…).
    pub content: Vec<serde_json::Value>,
    pub structured_content: Option<serde_json::Value>,
    pub is_error: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("`{0}` was not found. Install it, or give its full path.")]
    CommandNotFound(String),
    #[error("Could not start `{command}`: {source}")]
    Spawn {
        command: String,
        source: std::io::Error,
    },
    #[error("The server did not answer within {0} seconds.")]
    Timeout(u64),
    #[error("Invalid header `{0}`.")]
    Header(String),
    #[error("The tool's arguments must be a JSON object.")]
    Arguments,
    #[error("{0}")]
    Service(String),
}

pub type Result<T> = std::result::Result<T, Error>;
