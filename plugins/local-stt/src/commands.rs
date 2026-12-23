use std::collections::HashMap;

use crate::{LocalModel, LocalSttPluginExt, ServerInfo, SttModelInfo, server::ServerType};

#[tauri::command]
#[specta::specta]
pub async fn models_dir<R: tauri::Runtime>(app: tauri::AppHandle<R>) -> Result<String, String> {
    Ok(app.local_stt().models_dir().to_string_lossy().to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn soniqo_model_dir<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    model: LocalModel,
) -> Result<String, String> {
    Ok(app
        .local_stt()
        .soniqo_model_dir(&model)
        .await
        .map_err(|e| e.to_string())?
        .to_string_lossy()
        .to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn list_supported_models<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<Vec<SttModelInfo>, String> {
    Ok(app.local_stt().supported_models().await)
}

/// The devices on-device transcription can run on, GPUs first.
#[tauri::command]
#[specta::specta]
pub async fn list_stt_devices<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<Vec<crate::SttDevice>, String> {
    app.local_stt()
        .list_stt_devices()
        .await
        .map_err(|error| error.to_string())
}

/// Forgets every GPU that failed, so Auto tries each one again.
#[tauri::command]
#[specta::specta]
pub async fn forget_stt_gpu_failures<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<(), String> {
    app.local_stt().forget_stt_gpu_failures();
    Ok(())
}

/// Speech model files already in the Hugging Face hub cache.
#[tauri::command]
#[specta::specta]
pub async fn find_cached_models<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<Vec<crate::FoundSttModel>, String> {
    app.local_stt()
        .find_cached_models()
        .await
        .map_err(|error| error.to_string())
}

/// Makes a found file the catalog `model`, without downloading it, once its
/// SHA-256 matches.
#[tauri::command]
#[specta::specta]
pub async fn use_cached_model<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    path: String,
    model: anlg_gguf_model::GgufModel,
) -> Result<(), String> {
    app.local_stt()
        .use_cached_model(&path, model)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn inspect_custom_model_path<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    path: String,
) -> Result<crate::CustomSttModelInfo, String> {
    app.local_stt()
        .inspect_custom_model_path(&path)
        .map_err(|error| error.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn is_model_downloaded<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    model: LocalModel,
) -> Result<bool, String> {
    app.local_stt()
        .is_model_downloaded(&model)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn is_model_downloading<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    model: LocalModel,
) -> Result<bool, String> {
    app.local_stt()
        .is_model_downloading(&model)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn download_model<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    model: LocalModel,
) -> Result<(), String> {
    app.local_stt()
        .download_model(model)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn cancel_download<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    model: LocalModel,
) -> Result<bool, String> {
    app.local_stt()
        .cancel_download(model)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn delete_model<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    model: LocalModel,
) -> Result<(), String> {
    app.local_stt()
        .delete_model(&model)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn start_server<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    model: LocalModel,
) -> Result<String, String> {
    app.local_stt()
        .start_server(model)
        .await
        .map_err(|e| e.to_string())
}

/// Serves `model` to one feature, beside the server the others use.
#[tauri::command]
#[specta::specta]
pub async fn start_feature_server<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    server_type: ServerType,
    model: LocalModel,
) -> Result<(), String> {
    app.local_stt()
        .start_feature_server(server_type, model)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn start_server_for_path<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    path: String,
) -> Result<String, String> {
    app.local_stt()
        .start_server_for_path(&path)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn stop_server<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    server_type: Option<ServerType>,
) -> Result<bool, String> {
    app.local_stt()
        .stop_server(server_type)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn get_server_for_model<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    model: LocalModel,
) -> Result<Option<ServerInfo>, String> {
    app.local_stt()
        .get_server_for_model(&model)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn get_servers<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<HashMap<ServerType, ServerInfo>, String> {
    app.local_stt()
        .get_servers()
        .await
        .map_err(|e| e.to_string())
}

/// Starts loading `model` (`null`: the internal server's, as for a picked
/// file) and keeps it loaded for `holdMs` at most, for a recording that will
/// be transcribed when it stops. Returns the hold to release, or `null` when
/// there is nothing to hold: a cloud model, Apple's, or a model not served.
#[tauri::command]
#[specta::specta]
pub async fn hold_model<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    model: Option<LocalModel>,
    hold_ms: u32,
) -> Result<Option<String>, String> {
    app.local_stt()
        .hold_model(model, std::time::Duration::from_millis(u64::from(hold_ms)))
        .await
        .map_err(|e| e.to_string())
}

/// When on-device models unload once idle, from the `local_model_unload`
/// setting: `"immediately"`, `"<minutes>m"` or `"never"`. Applies to the
/// running servers too.
#[tauri::command]
#[specta::specta]
pub async fn set_model_unload(unload: String) -> Result<(), String> {
    let after = crate::hold::parse_idle_unload(&unload);
    tauri::async_runtime::spawn_blocking(move || crate::hold::set_idle_unload(after))
        .await
        .map_err(|error| error.to_string())
}

/// How model downloads reach the internet, from the network setting:
/// `"system"`, `"direct"` or `"custom"` with `proxy_url`.
#[tauri::command]
#[specta::specta]
pub async fn set_network_proxy(mode: String, proxy_url: Option<String>) -> Result<(), String> {
    let mode = match (mode.as_str(), proxy_url.map(|url| url.trim().to_string())) {
        ("direct", _) => anlg_file::ProxyMode::Direct,
        ("custom", Some(url)) if !url.is_empty() => anlg_file::ProxyMode::Custom(url),
        _ => anlg_file::ProxyMode::System,
    };
    anlg_file::set_proxy_mode(mode).map_err(|error| error.to_string())
}

/// The OpenAI-compatible endpoint of Foundry Local when it runs on this
/// Windows computer; None elsewhere or when it isn't running.
#[tauri::command]
#[specta::specta]
pub async fn foundry_local_endpoint() -> Result<Option<String>, String> {
    Ok(crate::foundry::endpoint().await)
}

/// Ends a hold from `holdModel`; the model may then go idle.
#[tauri::command]
#[specta::specta]
pub async fn release_model_hold<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    hold: String,
) -> Result<(), String> {
    app.local_stt().release_model_hold(&hold).await;
    Ok(())
}
