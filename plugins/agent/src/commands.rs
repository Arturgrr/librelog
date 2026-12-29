use std::path::PathBuf;

use crate::AgentPluginExt;
use anlg_agent_terminal::{CodingAgent, InstalledAgent, OpenTerminal, TerminalEvent, Terminals};

#[tauri::command]
#[specta::specta]
pub fn health_check<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<anlg_agent_core::HealthCheckResponse, String> {
    Ok(app.agent().health_check())
}

#[tauri::command]
#[specta::specta]
pub fn install_cli<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    payload: anlg_agent_core::InstallCliRequest,
) -> Result<anlg_agent_core::InstallCliResponse, String> {
    app.agent().install_cli(payload)
}

#[tauri::command]
#[specta::specta]
pub fn uninstall_cli<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    payload: anlg_agent_core::UninstallCliRequest,
) -> Result<anlg_agent_core::UninstallCliResponse, String> {
    app.agent().uninstall_cli(payload)
}

/// The answer of `claude -p`, `codex exec` or `agy`, signed in with the person's own subscription, to one
/// prompt, such as cleaning up a dictation.
#[tauri::command]
#[specta::specta]
pub async fn run_prompt(payload: anlg_agent_core::PromptRequest) -> Result<String, String> {
    anlg_agent_core::run_prompt(payload).await
}

/// Stops the prompt `run_prompt` started with `request_id`, and whatever its tool started.
#[tauri::command]
#[specta::specta]
pub fn cancel_prompt(request_id: String) -> Result<(), String> {
    anlg_agent_core::cancel_prompt(&request_id);
    Ok(())
}

/// Whether Google's Antigravity command-line tool is installed and signed in.
#[tauri::command]
#[specta::specta]
pub async fn antigravity_status() -> Result<anlg_agent_core::AntigravityStatus, String> {
    Ok(anlg_agent_core::antigravity_status().await)
}

/// The models the Antigravity command-line tool offers its account.
#[tauri::command]
#[specta::specta]
pub async fn antigravity_models() -> Result<Vec<String>, String> {
    anlg_agent_core::antigravity_models().await
}

/// The tools of one of the person's MCP servers, starting it if it isn't running.
#[tauri::command]
#[specta::specta]
pub async fn mcp_list_tools(
    manager: tauri::State<'_, anlg_mcp_client::Manager>,
    server: anlg_mcp_client::McpServerConfig,
) -> Result<Vec<anlg_mcp_client::McpTool>, String> {
    manager
        .list_tools(&server)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn mcp_call_tool(
    manager: tauri::State<'_, anlg_mcp_client::Manager>,
    server: anlg_mcp_client::McpServerConfig,
    tool: String,
    args: serde_json::Value,
) -> Result<anlg_mcp_client::McpCallResult, String> {
    manager
        .call_tool(&server, &tool, args)
        .await
        .map_err(|error| error.to_string())
}

/// Stops a server that was removed or turned off.
#[tauri::command]
#[specta::specta]
pub async fn mcp_disconnect(
    manager: tauri::State<'_, anlg_mcp_client::Manager>,
    server_id: String,
) -> Result<(), String> {
    manager.disconnect(&server_id).await;
    Ok(())
}

/// The servers set up in Codex and Claude Code, to offer for import.
#[tauri::command]
#[specta::specta]
pub fn mcp_import_servers() -> Result<Vec<anlg_mcp_client::ImportedServer>, String> {
    Ok(dirs::home_dir()
        .map(|home| anlg_mcp_client::import_servers(&home))
        .unwrap_or_default())
}

pub(crate) fn context_folder<R: tauri::Runtime>(
    app: &impl tauri::Manager<R>,
) -> tauri::Result<PathBuf> {
    Ok(app.path().app_cache_dir()?.join("agent-sessions"))
}

/// The coding agents installed on this computer.
#[tauri::command]
#[specta::specta]
pub async fn coding_agents() -> Result<Vec<InstalledAgent>, String> {
    Ok(CodingAgent::installed())
}

/// Runs a coding agent in a terminal, in the folder the person chose and asking them before it
/// changes anything. What it prints comes through `events` until it ends.
#[tauri::command]
#[specta::specta]
pub async fn open_terminal<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    terminals: tauri::State<'_, Terminals>,
    request: OpenTerminal,
    events: tauri::ipc::Channel<TerminalEvent>,
) -> Result<(), String> {
    let folder = context_folder(&app).map_err(|error| error.to_string())?;
    terminals.open(request, &folder, move |event| {
        let _ = events.send(event);
    })
}

/// What the person typed in the terminal.
#[tauri::command]
#[specta::specta]
pub async fn write_terminal(
    terminals: tauri::State<'_, Terminals>,
    id: String,
    data: String,
) -> Result<(), String> {
    terminals.write(&id, data.as_bytes())
}

#[tauri::command]
#[specta::specta]
pub async fn resize_terminal(
    terminals: tauri::State<'_, Terminals>,
    id: String,
    cols: u16,
    rows: u16,
) -> Result<(), String> {
    terminals.resize(&id, cols, rows)
}

/// Ends the agent and everything it started.
#[tauri::command]
#[specta::specta]
pub async fn close_terminal(
    terminals: tauri::State<'_, Terminals>,
    id: String,
) -> Result<(), String> {
    terminals.close(&id);
    Ok(())
}
