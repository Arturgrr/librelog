use anlg_local_api::transcription_api::token::{SECRET_KEY, SECRET_SCOPE, generate, is_token};

pub(crate) use anlg_local_api::transcription_api::token::MCP_SECRET_KEY;

/// The saved token, or a new one saved now. It lives in the system's secure
/// store, as the app's other secrets do.
pub(crate) async fn load_or_create<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
) -> Result<String, String> {
    load_or_create_for(app, SECRET_KEY).await
}

pub(crate) async fn load_or_create_for<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    key: &str,
) -> Result<String, String> {
    let saved =
        tauri_plugin_store2::read_secret(app.clone(), SECRET_SCOPE.to_string(), key.to_string())
            .await?;
    match saved {
        Some(token) if is_token(&token) => Ok(token),
        _ => regenerate_for(app, key).await,
    }
}

pub(crate) async fn regenerate<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
) -> Result<String, String> {
    regenerate_for(app, SECRET_KEY).await
}

pub(crate) async fn regenerate_for<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    key: &str,
) -> Result<String, String> {
    let token = generate();
    tauri_plugin_store2::write_secret(
        app.clone(),
        SECRET_SCOPE.to_string(),
        key.to_string(),
        token.clone(),
    )
    .await?;
    Ok(token)
}
