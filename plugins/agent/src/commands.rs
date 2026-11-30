use crate::AgentPluginExt;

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

/// The answer of `claude -p` or `codex exec`, signed in with the person's own subscription, to one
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
