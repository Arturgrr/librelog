use std::collections::HashMap;
use std::process::Stdio;
use std::time::Duration;

use rmcp::model::{CallToolRequestParams, Tool};
use rmcp::service::{RoleClient, RunningService};
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::{Peer, ServiceExt};
use tokio::process::{Child, Command};
use tokio::sync::Mutex;

use crate::{Error, McpCallResult, McpServerConfig, McpTool, McpTransport, Result};

/// Starting a server can mean `npx` downloading it first.
const CONNECT_WITHIN: Duration = Duration::from_secs(60);
const LIST_WITHIN: Duration = Duration::from_secs(30);
const CALL_WITHIN: Duration = Duration::from_secs(120);

struct Connection {
    config: McpServerConfig,
    service: RunningService<RoleClient, ()>,
    /// A stdio server's process, killed when the connection is dropped.
    _child: Option<Child>,
}

/// The live connections, one per server id. A server is started on its first use and kept
/// until its configuration changes, a call finds it gone, or it is disconnected.
#[derive(Default)]
pub struct Manager {
    connections: Mutex<HashMap<String, Connection>>,
}

impl Manager {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn list_tools(&self, config: &McpServerConfig) -> Result<Vec<McpTool>> {
        let peer = self.peer(config).await?;
        let tools = within(LIST_WITHIN, peer.list_all_tools()).await;
        let tools = self.forget_on_error(&config.id, tools).await?;
        Ok(tools.into_iter().map(to_tool).collect())
    }

    pub async fn call_tool(
        &self,
        config: &McpServerConfig,
        name: &str,
        arguments: serde_json::Value,
    ) -> Result<McpCallResult> {
        let arguments = match arguments {
            serde_json::Value::Object(map) => Some(map),
            serde_json::Value::Null => None,
            _ => return Err(Error::Arguments),
        };
        let peer = self.peer(config).await?;
        let mut params = CallToolRequestParams::new(name.to_owned());
        params.arguments = arguments;
        let result = within(CALL_WITHIN, peer.call_tool(params)).await;
        let result = self.forget_on_error(&config.id, result).await?;
        Ok(McpCallResult {
            content: result
                .content
                .iter()
                .filter_map(|block| serde_json::to_value(block).ok())
                .collect(),
            structured_content: result.structured_content,
            is_error: result.is_error.unwrap_or(false),
        })
    }

    /// Stops a server, for one that was removed or turned off.
    pub async fn disconnect(&self, id: &str) {
        let connection = self.connections.lock().await.remove(id);
        if let Some(connection) = connection {
            let _ = connection.service.cancel().await;
        }
    }

    pub async fn disconnect_all(&self) {
        let connections: Vec<_> = self.connections.lock().await.drain().collect();
        for (_, connection) in connections {
            let _ = connection.service.cancel().await;
        }
    }

    async fn peer(&self, config: &McpServerConfig) -> Result<Peer<RoleClient>> {
        let mut connections = self.connections.lock().await;
        if let Some(connection) = connections.get(&config.id) {
            if connection.config == *config && !connection.service.is_closed() {
                return Ok(connection.service.peer().clone());
            }
        }
        if let Some(stale) = connections.remove(&config.id) {
            let _ = stale.service.cancel().await;
        }
        let connection = connect(config).await?;
        let peer = connection.service.peer().clone();
        connections.insert(config.id.clone(), connection);
        Ok(peer)
    }

    /// Drops the connection after a failed request, so the next one starts the server again
    /// instead of reusing one that may have died.
    async fn forget_on_error<T>(&self, id: &str, result: Result<T>) -> Result<T> {
        if result.is_err() {
            self.disconnect(id).await;
        }
        result
    }
}

async fn within<T, E: std::fmt::Display>(
    limit: Duration,
    work: impl Future<Output = std::result::Result<T, E>>,
) -> Result<T> {
    tokio::time::timeout(limit, work)
        .await
        .map_err(|_| Error::Timeout(limit.as_secs()))?
        .map_err(|error| Error::Service(error.to_string()))
}

async fn connect(config: &McpServerConfig) -> Result<Connection> {
    match &config.transport {
        McpTransport::Stdio { command, args, env } => {
            let search =
                anlg_agent_core::search_path(std::env::var_os("PATH"), dirs::home_dir().as_deref());
            let binary = if std::path::Path::new(command).components().count() > 1 {
                command.into()
            } else {
                anlg_agent_core::find(command, &search)
                    .ok_or_else(|| Error::CommandNotFound(command.clone()))?
            };
            let mut child = Command::new(&binary)
                .args(args)
                .envs(env)
                // Servers started with `npx` or `uvx` look for node and python on the PATH,
                // which an app opened from the Dock doesn't have.
                .env("PATH", std::env::join_paths(&search).unwrap_or_default())
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .spawn()
                .map_err(|source| Error::Spawn {
                    command: command.clone(),
                    source,
                })?;
            let (Some(stdout), Some(stdin)) = (child.stdout.take(), child.stdin.take()) else {
                return Err(Error::Service(
                    "The server's pipes could not be opened.".into(),
                ));
            };
            let service = within(CONNECT_WITHIN, ().serve((stdout, stdin))).await?;
            Ok(Connection {
                config: config.clone(),
                service,
                _child: Some(child),
            })
        }
        McpTransport::Http { url, headers } => {
            let mut transport = StreamableHttpClientTransportConfig::with_uri(url.as_str());
            let mut custom = HashMap::new();
            for (name, value) in headers {
                if name.eq_ignore_ascii_case("authorization")
                    && let Some(token) = value.strip_prefix("Bearer ")
                {
                    transport = transport.auth_header(token.trim());
                    continue;
                }
                let name = http::HeaderName::try_from(name.as_str())
                    .map_err(|_| Error::Header(name.clone()))?;
                let value = http::HeaderValue::try_from(value.as_str())
                    .map_err(|_| Error::Header(name.to_string()))?;
                custom.insert(name, value);
            }
            let transport = transport.custom_headers(custom);
            let service = within(
                CONNECT_WITHIN,
                ().serve(StreamableHttpClientTransport::from_config(transport)),
            )
            .await?;
            Ok(Connection {
                config: config.clone(),
                service,
                _child: None,
            })
        }
    }
}

fn to_tool(tool: Tool) -> McpTool {
    let annotations = tool.annotations.as_ref();
    McpTool {
        read_only: annotations.and_then(|a| a.read_only_hint).unwrap_or(false),
        title: tool
            .title
            .clone()
            .or_else(|| annotations.and_then(|a| a.title.clone())),
        description: tool.description.as_ref().map(|text| text.to_string()),
        input_schema: serde_json::Value::Object((*tool.input_schema).clone()),
        name: tool.name.into_owned(),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// A tiny stdio MCP server in POSIX shell: it answers `initialize`, lists one read-only
    /// tool and echoes a call's `text` argument back, which is enough to drive the client.
    const SERVER: &str = r#"
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"echo","version":"1"}}}\n' "$id" ;;
    *'"tools/list"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"echo","description":"Echoes","inputSchema":{"type":"object","properties":{"text":{"type":"string"}}},"annotations":{"readOnlyHint":true}}]}}\n' "$id" ;;
    *'"tools/call"'*)
      text=$(printf '%s' "$line" | sed -n 's/.*"text":"\([^"]*\)".*/\1/p')
      printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"%s"}]}}\n' "$id" "$text" ;;
  esac
done
"#;

    fn config(script: &str) -> McpServerConfig {
        McpServerConfig {
            id: "echo".into(),
            name: "Echo".into(),
            transport: McpTransport::Stdio {
                command: "/bin/sh".into(),
                args: vec!["-c".into(), script.into()],
                env: Default::default(),
            },
        }
    }

    #[tokio::test]
    async fn a_stdio_server_lists_its_tools_and_answers_a_call() {
        let manager = Manager::new();
        let server = config(SERVER);

        let tools = manager.list_tools(&server).await.unwrap();
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].name, "echo");
        assert!(tools[0].read_only);
        assert_eq!(tools[0].input_schema["type"], "object");

        let result = manager
            .call_tool(&server, "echo", serde_json::json!({ "text": "hello" }))
            .await
            .unwrap();
        assert!(!result.is_error);
        assert_eq!(result.content[0]["text"], "hello");

        assert!(matches!(
            manager
                .call_tool(&server, "echo", serde_json::json!([1]))
                .await,
            Err(Error::Arguments)
        ));
        manager.disconnect_all().await;
    }

    #[tokio::test]
    async fn a_missing_command_says_so() {
        let manager = Manager::new();
        let mut server = config("");
        server.transport = McpTransport::Stdio {
            command: "anlg-no-such-mcp-server".into(),
            args: vec![],
            env: Default::default(),
        };
        assert!(matches!(
            manager.list_tools(&server).await,
            Err(Error::CommandNotFound(_))
        ));
    }
}
