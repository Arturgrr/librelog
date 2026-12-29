use anlg_semantic_index::{MULTILINGUAL_E5_SMALL as MODEL, SemanticIndex};
use tauri::Manager;

use crate::{SemanticSearchInput, SemanticSearchPage, SemanticStatus};

fn index<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> SemanticIndex {
    app.state::<SemanticIndex>().inner().clone()
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn status<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<SemanticStatus, String> {
    let status = index(&app).status().await?;
    Ok(SemanticStatus {
        model_name: MODEL.display_name.to_string(),
        model_size_bytes: MODEL.size_bytes(),
        downloaded: status.downloaded,
        downloading: status.downloading,
        indexing: status.indexing,
        index: status.index,
    })
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn download_model<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<(), String> {
    index(&app).download().await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn cancel_download<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<(), String> {
    index(&app).cancel_download().await
}

/// Removes the model and every stored vector.
#[tauri::command]
#[specta::specta]
pub(crate) async fn delete_model<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<(), String> {
    index(&app).delete().await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn search<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    input: SemanticSearchInput,
) -> Result<SemanticSearchPage, String> {
    index(&app).search(input).await
}
