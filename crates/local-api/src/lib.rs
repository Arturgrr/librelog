//! What other programs on this computer reach the app through, and hear from it: the
//! local transcription API, the MCP server over HTTP and the webhooks.

pub mod mcp_server;
pub mod transcription_api;
mod types;
pub mod webhooks;

pub use types::*;
