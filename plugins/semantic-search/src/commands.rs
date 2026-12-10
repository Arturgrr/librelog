use std::sync::atomic::Ordering;

use anlg_text_embedding::MULTILINGUAL_E5_SMALL as MODEL;
use tauri::Manager;

use crate::{ModelPart, SemanticSearchInput, SemanticSearchPage, SemanticStatus, State};

fn state<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> tauri::State<'_, State> {
    app.state::<State>()
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn status<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<SemanticStatus, String> {
    let state = state(&app);
    let mut downloading = false;
    for part in ModelPart::all() {
        downloading |= state.downloader.is_downloading(&part).await;
    }
    let index = anlg_agent_access::semantic_index_status(state.db.pool(), MODEL.id)
        .await
        .map_err(|error| error.to_string())?;
    Ok(SemanticStatus {
        model_name: MODEL.display_name.to_string(),
        model_size_bytes: MODEL.size_bytes(),
        downloaded: MODEL.is_downloaded(&state.models_base),
        downloading,
        indexing: state.indexing.load(Ordering::Relaxed),
        index,
    })
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn download_model<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<(), String> {
    let state = state(&app);
    for part in ModelPart::all() {
        let downloaded = state
            .downloader
            .is_downloaded(&part)
            .await
            .map_err(|error| error.to_string())?;
        if !downloaded && !state.downloader.is_downloading(&part).await {
            state
                .downloader
                .download(&part)
                .await
                .map_err(|error| error.to_string())?;
        }
    }
    state.wake.notify_one();
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn cancel_download<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<(), String> {
    let state = state(&app);
    for part in ModelPart::all() {
        state
            .downloader
            .cancel_download(&part)
            .await
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

/// Removes the model and every stored vector.
#[tauri::command]
#[specta::specta]
pub(crate) async fn delete_model<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<(), String> {
    let state = state(&app);
    let _indexing = state.index_lock.lock().await;
    state.embedder.unload_if_idle(std::time::Duration::ZERO);
    for part in ModelPart::all() {
        state
            .downloader
            .cancel_download(&part)
            .await
            .map_err(|error| error.to_string())?;
        if state
            .downloader
            .is_downloaded(&part)
            .await
            .map_err(|error| error.to_string())?
        {
            state
                .downloader
                .delete(&part)
                .await
                .map_err(|error| error.to_string())?;
        }
    }
    anlg_agent_access::clear_semantic_index(state.db.pool())
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn search<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    input: SemanticSearchInput,
) -> Result<SemanticSearchPage, String> {
    let state = state(&app);
    if !MODEL.is_downloaded(&state.models_base) {
        return Err("The search by meaning model is not downloaded".into());
    }
    let pool = state.db.pool();
    let index = anlg_agent_access::semantic_index_status(pool, MODEL.id)
        .await
        .map_err(|error| error.to_string())?;
    let query = input.query.clone();
    let vector = state
        .embedder
        .run(move |embedder| embedder.embed_query(&query))
        .await?;
    let meetings = anlg_agent_access::semantic_search(pool, MODEL.id, &vector, &input)
        .await
        .map_err(|error| error.to_string())?;
    Ok(SemanticSearchPage { meetings, index })
}
