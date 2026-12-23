//! The MCP server over HTTP while the person has it on: the CLI the app
//! ships, run as `librelog mcp --http`, so agents get the same tools and the
//! same access rules over HTTP as over stdio. It stops with the app: its
//! standard input closes when the app goes away, however that happens.

use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use tauri::Manager;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::{Child, Command};

use crate::transcription_api::token;

/// The CLI in this build, which the desktop app names at startup.
pub struct LibrelogCli(pub PathBuf);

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
pub(crate) struct McpServer(tokio::sync::Mutex<Inner>);

impl McpServer {
    pub(crate) fn stop_blocking(&self) {
        if let Ok(mut inner) = self.0.try_lock()
            && let Some(mut running) = inner.running.take()
        {
            let _ = running.child.start_kill();
        }
    }
}

fn command(cli: &std::path::Path) -> Command {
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

fn cli<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> Result<PathBuf, String> {
    app.try_state::<LibrelogCli>()
        .map(|cli| cli.0.clone())
        .ok_or_else(|| "The CLI is not included in this build of Librelog.".into())
}

async fn start<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    inner: &mut Inner,
    port: u16,
) -> Result<(), String> {
    let token = token::load_or_create_for(app, token::MCP_SECRET_KEY).await?;
    if inner.status().running
        && let Some(running) = &inner.running
        && running.port == port
        && running.token == token
    {
        return Ok(());
    }
    inner.stop().await;
    let database = app
        .try_state::<tauri_plugin_db::ManagedState>()
        .map(|db| db.pool().connect_options().get_filename().to_path_buf())
        .ok_or("The database is not open yet.")?;
    let mut command = command(&cli(app)?);
    command
        .arg("--db-path")
        .arg(database)
        .args(["mcp", "--http", "--until-stdin-closes", "--port"])
        .arg(port.to_string());
    inner.running = Some(spawn(command, port, token).await?);
    Ok(())
}

/// Starts the server, or restarts it when its port or token changed.
#[tauri::command]
#[specta::specta]
pub(crate) async fn start_mcp_server<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    server: tauri::State<'_, McpServer>,
    port: u16,
) -> Result<McpServerStatus, String> {
    let mut inner = server.0.lock().await;
    inner.error = start(&app, &mut inner, port).await.err();
    Ok(inner.status())
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn stop_mcp_server(server: tauri::State<'_, McpServer>) -> Result<(), String> {
    let mut inner = server.0.lock().await;
    inner.stop().await;
    inner.error = None;
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn mcp_server_status(
    server: tauri::State<'_, McpServer>,
) -> Result<McpServerStatus, String> {
    Ok(server.0.lock().await.status())
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn mcp_server_token<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<String, String> {
    token::load_or_create_for(&app, token::MCP_SECRET_KEY).await
}

/// A new token, which a running server uses at once.
#[tauri::command]
#[specta::specta]
pub(crate) async fn regenerate_mcp_server_token<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    server: tauri::State<'_, McpServer>,
) -> Result<String, String> {
    let token = token::regenerate_for(&app, token::MCP_SECRET_KEY).await?;
    let mut inner = server.0.lock().await;
    if let Some(port) = inner.running.as_ref().map(|running| running.port) {
        inner.error = start(&app, &mut inner, port).await.err();
    }
    Ok(token)
}

/// Writes the .mcpb bundle to `path`; `installed_cli` is the command it runs.
#[tauri::command]
#[specta::specta]
pub(crate) async fn write_mcp_bundle<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    path: String,
    installed_cli: String,
) -> Result<(), String> {
    let output = command(&cli(&app)?)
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
