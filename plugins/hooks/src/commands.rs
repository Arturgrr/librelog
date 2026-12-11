use anlg_hooks::{HookEvent, HookResult};

use tauri::Manager;

use crate::HooksPluginExt;
use crate::user_hooks::{HookContext, HookTrigger};

#[tauri::command]
#[specta::specta]
pub(crate) async fn run_event_hooks<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    event: HookEvent,
) -> Result<Vec<HookResult>, String> {
    app.hooks()
        .handle_event(event)
        .await
        .map_err(|e| e.to_string())
}

/// Runs the command set in Settings for `trigger`, if hooks are on. `None`
/// when nothing ran.
#[tauri::command]
#[specta::specta]
pub(crate) async fn run_hook<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    trigger: HookTrigger,
    context: HookContext,
) -> Result<Option<HookResult>, String> {
    let pool = app
        .try_state::<tauri_plugin_db::ManagedState>()
        .map(|state| state.pool().clone())
        .ok_or_else(|| "database is not ready yet".to_string())?;
    Ok(crate::user_hooks::run_hook(&pool, trigger, context).await)
}
