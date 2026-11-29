use crate::server;

#[tauri::command]
#[specta::specta]
pub async fn start_callback_server<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    scheme: String,
    port: Option<u16>,
) -> Result<u16, String> {
    server::start(app, scheme, port).await
}

/// The settings link that opened or reached the app, once.
#[tauri::command]
#[specta::specta]
pub async fn take_pending_settings_link<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<Option<crate::types::SettingsSearch>, String> {
    use tauri::Manager;
    Ok(app
        .try_state::<crate::PendingSettingsLink>()
        .and_then(|pending| pending.0.lock().unwrap_or_else(|e| e.into_inner()).take()))
}

#[tauri::command]
#[specta::specta]
pub async fn stop_callback_server<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<(), String> {
    server::stop(app).await
}
