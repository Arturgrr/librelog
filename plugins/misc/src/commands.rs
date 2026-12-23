use crate::MiscPluginExt;

#[tauri::command]
#[specta::specta]
pub async fn get_git_hash<R: tauri::Runtime>(app: tauri::AppHandle<R>) -> Result<String, String> {
    Ok(app.misc().get_git_hash())
}

#[tauri::command]
#[specta::specta]
pub async fn get_fingerprint<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<String, String> {
    Ok(app.misc().get_fingerprint())
}

#[tauri::command]
#[specta::specta]
pub async fn get_device_info<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    locale: Option<String>,
) -> Result<crate::DeviceInfo, String> {
    Ok(app.misc().get_device_info(locale))
}

#[tauri::command]
#[specta::specta]
pub async fn get_process_memory_bytes<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<u64, String> {
    app.misc().get_process_memory_bytes()
}

#[tauri::command]
#[specta::specta]
pub async fn opinionated_md_to_html<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    text: String,
) -> Result<String, String> {
    app.misc().opinionated_md_to_html(&text)
}

#[derive(serde::Serialize, specta::Type)]
pub struct RedactedTexts {
    pub texts: Vec<String>,
    /// The labels in `texts` and the values they stand for, to put back in the answer.
    pub replacements: Vec<anlg_pii::Replacement>,
}

/// Replaces private values by labels in the texts of one request, before it leaves this computer.
#[tauri::command]
#[specta::specta]
pub async fn redact_private_data(
    texts: Vec<String>,
    kinds: Vec<anlg_pii::Kind>,
) -> Result<RedactedTexts, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (texts, replacements) = anlg_pii::redact_all(&texts, &kinds);
        RedactedTexts {
            texts,
            replacements,
        }
    })
    .await
    .map_err(|error| error.to_string())
}
