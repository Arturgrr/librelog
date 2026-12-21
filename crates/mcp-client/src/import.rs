//! Reads the MCP servers the person already set up for Codex (`~/.codex/config.toml`) and
//! Claude Code (`~/.claude.json`), so they don't have to type them again.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{McpServerConfig, McpTransport};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ImportedServer {
    /// `codex` or `claude`.
    pub source: String,
    pub server: McpServerConfig,
}

/// Every server found in the person's Codex and Claude Code settings. A missing or unreadable
/// file adds nothing: neither app has to be installed.
pub fn import_servers(home: &Path) -> Vec<ImportedServer> {
    let codex = std::fs::read_to_string(home.join(".codex").join("config.toml"))
        .map(|text| parse_codex(&text))
        .unwrap_or_default();
    let claude = std::fs::read_to_string(home.join(".claude.json"))
        .map(|text| parse_claude(&text))
        .unwrap_or_default();
    codex
        .into_iter()
        .map(|server| ImportedServer {
            source: "codex".into(),
            server,
        })
        .chain(claude.into_iter().map(|server| ImportedServer {
            source: "claude".into(),
            server,
        }))
        .collect()
}

#[derive(Deserialize)]
struct CodexConfig {
    #[serde(default)]
    mcp_servers: BTreeMap<String, CodexServer>,
}

#[derive(Deserialize)]
struct CodexServer {
    command: Option<String>,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    url: Option<String>,
    #[serde(default)]
    http_headers: BTreeMap<String, String>,
    /// The variable holding the token, read now since the app doesn't share Codex's shell.
    bearer_token_env_var: Option<String>,
    enabled: Option<bool>,
}

pub fn parse_codex(text: &str) -> Vec<McpServerConfig> {
    let Ok(config) = toml::from_str::<CodexConfig>(text) else {
        return Vec::new();
    };
    config
        .mcp_servers
        .into_iter()
        .filter(|(_, server)| server.enabled != Some(false))
        .filter_map(|(name, server)| {
            let transport = if let Some(command) = server.command {
                McpTransport::Stdio {
                    command,
                    args: server.args,
                    env: server.env,
                }
            } else {
                let mut headers = server.http_headers;
                if let Some(token) = server
                    .bearer_token_env_var
                    .and_then(|name| std::env::var(name).ok())
                {
                    headers.insert("Authorization".into(), format!("Bearer {token}"));
                }
                McpTransport::Http {
                    url: server.url?,
                    headers,
                }
            };
            Some(config_for("codex", name, transport))
        })
        .collect()
}

#[derive(Deserialize)]
struct ClaudeConfig {
    #[serde(default, rename = "mcpServers")]
    mcp_servers: BTreeMap<String, ClaudeServer>,
}

#[derive(Deserialize)]
struct ClaudeServer {
    #[serde(rename = "type")]
    kind: Option<String>,
    command: Option<String>,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    url: Option<String>,
    #[serde(default)]
    headers: BTreeMap<String, String>,
}

/// The user-scope servers of `~/.claude.json`. Legacy SSE servers are left out: the client
/// speaks stdio and streamable HTTP only.
pub fn parse_claude(text: &str) -> Vec<McpServerConfig> {
    let Ok(config) = serde_json::from_str::<ClaudeConfig>(text) else {
        return Vec::new();
    };
    config
        .mcp_servers
        .into_iter()
        .filter_map(|(name, server)| {
            let transport = match server.kind.as_deref() {
                None | Some("stdio") => McpTransport::Stdio {
                    command: server.command?,
                    args: server.args,
                    env: server.env,
                },
                Some("http") => McpTransport::Http {
                    url: server.url?,
                    headers: server.headers,
                },
                Some(_) => return None,
            };
            Some(config_for("claude", name, transport))
        })
        .collect()
}

fn config_for(source: &str, name: String, transport: McpTransport) -> McpServerConfig {
    McpServerConfig {
        id: format!("{source}-{name}"),
        name,
        transport,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_servers_keep_command_and_url_and_skip_disabled_ones() {
        let servers = parse_codex(
            r#"
model = "gpt-5"

[mcp_servers.docs]
command = "npx"
args = ["-y", "docs-mcp"]
env = { TOKEN = "x" }

[mcp_servers.linear]
url = "https://mcp.linear.app/mcp"
http_headers = { "X-Team" = "a" }

[mcp_servers.off]
command = "off"
enabled = false
"#,
        );
        assert_eq!(
            servers,
            vec![
                McpServerConfig {
                    id: "codex-docs".into(),
                    name: "docs".into(),
                    transport: McpTransport::Stdio {
                        command: "npx".into(),
                        args: vec!["-y".into(), "docs-mcp".into()],
                        env: BTreeMap::from([("TOKEN".into(), "x".into())]),
                    },
                },
                McpServerConfig {
                    id: "codex-linear".into(),
                    name: "linear".into(),
                    transport: McpTransport::Http {
                        url: "https://mcp.linear.app/mcp".into(),
                        headers: BTreeMap::from([("X-Team".into(), "a".into())]),
                    },
                },
            ]
        );
    }

    #[test]
    fn claude_servers_drop_legacy_sse_and_broken_entries() {
        let servers = parse_claude(
            r#"{
              "numStartups": 3,
              "mcpServers": {
                "fs": { "command": "mcp-fs", "args": ["/tmp"] },
                "notion": { "type": "http", "url": "https://mcp.notion.com/mcp", "headers": { "Authorization": "Bearer t" } },
                "old": { "type": "sse", "url": "https://example.com/sse" },
                "broken": { "type": "http" }
              }
            }"#,
        );
        let names: Vec<_> = servers.iter().map(|server| server.id.as_str()).collect();
        assert_eq!(names, ["claude-fs", "claude-notion"]);
        assert!(matches!(
            &servers[1].transport,
            McpTransport::Http { headers, .. } if headers["Authorization"] == "Bearer t"
        ));
    }

    #[test]
    fn unreadable_settings_import_nothing() {
        assert!(parse_codex("not = [toml").is_empty());
        assert!(parse_claude("{").is_empty());
        let empty = std::env::temp_dir().join("anlg-mcp-import-none");
        assert!(import_servers(&empty).is_empty());
    }
}
