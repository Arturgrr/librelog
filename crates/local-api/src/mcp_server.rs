//! The MCP server over HTTP while the person has it on: the CLI the app
//! ships, run as `librelog mcp --http`, so agents get the same tools and the
//! same access rules over HTTP as over stdio. It stops with the app: its
//! standard input closes when the app goes away, however that happens.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::{Child, Command};

const START_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct McpServerStatus {
    pub running: bool,
    pub url: Option<String>,
    /// Why the server could not start, such as a port another app uses.
    pub error: Option<String>,
}

struct Running {
    child: Child,
    port: u16,
    token: String,
    url: String,
}

#[derive(Default)]
struct Inner {
    running: Option<Running>,
    error: Option<String>,
}

impl Inner {
    fn status(&mut self) -> McpServerStatus {
        if let Some(running) = &mut self.running
            && let Ok(Some(status)) = running.child.try_wait()
        {
            self.error = Some(format!("The MCP server stopped ({status})."));
            self.running = None;
        }
        McpServerStatus {
            running: self.running.is_some(),
            url: self.running.as_ref().map(|running| running.url.clone()),
            error: self.error.clone(),
        }
    }

    async fn stop(&mut self) {
        if let Some(mut running) = self.running.take() {
            let _ = running.child.kill().await;
        }
    }
}

#[derive(Default)]
pub struct McpServer(tokio::sync::Mutex<Inner>);

impl McpServer {
    /// Starts the server, or restarts it when its port or token changed.
    pub async fn start(&self, cli: &Path, database: &Path, port: u16, token: String) {
        let mut inner = self.0.lock().await;
        inner.error = start(&mut inner, cli, database, port, token).await.err();
    }

    /// Says why it could not even be tried.
    pub async fn could_not_start(&self, error: String) {
        self.0.lock().await.error = Some(error);
    }

    pub async fn stop(&self) {
        let mut inner = self.0.lock().await;
        inner.stop().await;
        inner.error = None;
    }

    pub async fn status(&self) -> McpServerStatus {
        self.0.lock().await.status()
    }

    /// The port of the server, when it runs.
    pub async fn port(&self) -> Option<u16> {
        self.0.lock().await.running.as_ref().map(|it| it.port)
    }

    /// For when the app ends.
    pub fn stop_blocking(&self) {
        if let Ok(mut inner) = self.0.try_lock()
            && let Some(mut running) = inner.running.take()
        {
            let _ = running.child.start_kill();
        }
    }
}

fn command(cli: &Path) -> Command {
    let mut command = Command::new(cli);
    command.kill_on_drop(true);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

async fn spawn(mut command: Command, port: u16, token: String) -> Result<Running, String> {
    let mut child = command
        .env("LIBRELOG_MCP_TOKEN", &token)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("Could not start the MCP server: {error}"))?;
    let (Some(stdout), Some(mut stderr)) = (child.stdout.take(), child.stderr.take()) else {
        return Err("Could not start the MCP server.".into());
    };
    let mut lines = BufReader::new(stdout).lines();
    let first = tokio::time::timeout(START_TIMEOUT, lines.next_line()).await;
    let url = match first {
        Ok(Ok(Some(line))) => serde_json::from_str::<serde_json::Value>(&line)
            .ok()
            .and_then(|line| line["url"].as_str().map(str::to_owned)),
        _ => None,
    };
    let Some(url) = url else {
        let _ = child.start_kill();
        let mut reason = String::new();
        let _ = tokio::time::timeout(
            Duration::from_secs(1),
            (&mut stderr).take(4096).read_to_string(&mut reason),
        )
        .await;
        let reason = reason.trim();
        return Err(if reason.is_empty() {
            "The MCP server did not start.".into()
        } else {
            reason.to_string()
        });
    };
    // Read to the end, or a full pipe would block the server.
    tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
    tokio::spawn(async move {
        let mut stderr = BufReader::new(stderr).lines();
        while let Ok(Some(line)) = stderr.next_line().await {
            tracing::debug!(line, "mcp_server");
        }
    });
    Ok(Running {
        child,
        port,
        token,
        url,
    })
}

async fn start(
    inner: &mut Inner,
    cli: &Path,
    database: &Path,
    port: u16,
    token: String,
) -> Result<(), String> {
    if inner.status().running
        && let Some(running) = &inner.running
        && running.port == port
        && running.token == token
    {
        return Ok(());
    }
    inner.stop().await;
    let mut command = command(cli);
    command
        .arg("--db-path")
        .arg(database)
        .args(["mcp", "--http", "--until-stdin-closes", "--port"])
        .arg(port.to_string());
    inner.running = Some(spawn(command, port, token).await?);
    Ok(())
}

/// Writes the .mcpb bundle to `path`; `installed_cli` is the command it runs.
pub async fn write_bundle(cli: &Path, path: &str, installed_cli: &str) -> Result<(), String> {
    let output = command(cli)
        .env("LIBRELOG_CLI", installed_cli)
        .args(["mcp", "--bundle"])
        .arg(path)
        .stdin(Stdio::null())
        .output()
        .await
        .map_err(|error| error.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
    }
}
