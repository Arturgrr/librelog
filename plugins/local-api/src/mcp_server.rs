use std::path::PathBuf;

use anlg_local_api::mcp_server::{self, McpServer, McpServerStatus};
use tauri::Manager;

use crate::token;

/// The CLI in this build, which the desktop app names at startup.
pub struct LibrelogCli(pub PathBuf);

fn cli<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> Result<PathBuf, String> {
    app.try_state::<LibrelogCli>()
        .map(|cli| cli.0.clone())
        .ok_or_else(|| "The CLI is not included in this build of Librelog.".into())
}

async fn start<R: tauri::Runtime>(app: &tauri::AppHandle<R>, server: &McpServer, port: u16) {
    let ready = async {
        let token = token::load_or_create_for(app, token::MCP_SECRET_KEY).await?;
        let database = app
            .try_state::<tauri_plugin_db::ManagedState>()
            .map(|db| db.pool().connect_options().get_filename().to_path_buf())
            .ok_or("The database is not open yet.")?;
        Ok::<_, String>((cli(app)?, database, token))
    };
    match ready.await {
        Ok((cli, database, token)) => server.start(&cli, &database, port, token).await,
        Err(error) => server.could_not_start(error).await,
    }
}

/// Starts the server, or restarts it when its port or token changed.
#[tauri::command]
#[specta::specta]
pub(crate) async fn start_mcp_server<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    server: tauri::State<'_, McpServer>,
    port: u16,
) -> Result<McpServerStatus, String> {
    start(&app, &server, port).await;
    Ok(server.status().await)
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn stop_mcp_server(server: tauri::State<'_, McpServer>) -> Result<(), String> {
    server.stop().await;
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn mcp_server_status(
    server: tauri::State<'_, McpServer>,
) -> Result<McpServerStatus, String> {
    Ok(server.status().await)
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
    if let Some(port) = server.port().await {
        start(&app, &server, port).await;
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
    mcp_server::write_bundle(&cli(&app)?, &path, &installed_cli).await
}
