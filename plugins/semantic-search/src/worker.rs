use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::Duration;

use anlg_text_embedding::MULTILINGUAL_E5_SMALL as MODEL;
use sqlx::SqlitePool;
use tauri::Manager;
use tauri_specta::Event;

use crate::{SemanticIndexProgress, State};

/// A meeting's content changes in bursts; index once a burst settles.
const DEBOUNCE: Duration = Duration::from_secs(3);
const RECHECK: Duration = Duration::from_secs(5 * 60);
const IDLE_UNLOAD: Duration = Duration::from_secs(10 * 60);
/// Passages embedded per turn with the model, so a search in between waits
/// for one batch at most.
const BATCH: usize = 8;
/// Content and settings changes, and recordings ending (their pending
/// marker lives in `app_settings`).
const WATCHED_TABLES: &[&str] = &["search_index_dirty", "app_settings"];

pub(crate) fn spawn<R: tauri::Runtime>(app: tauri::AppHandle<R>) {
    tauri::async_runtime::spawn(async move { run(app).await });
}

async fn run<R: tauri::Runtime>(app: tauri::AppHandle<R>) {
    if !wait_for_database(&app).await {
        return;
    }
    let state = app.state::<State>();
    let mut changes = state.db.change_notifier().subscribe();
    loop {
        if enabled(state.db.pool()).await && MODEL.is_downloaded(&state.models_base) {
            if let Err(error) = index_pass(&app, &state).await {
                tracing::warn!(%error, "search by meaning indexing failed");
            }
            state.indexing.store(false, Ordering::Relaxed);
            state.embedder.unload_if_idle(IDLE_UNLOAD);
        } else {
            state.embedder.unload_if_idle(Duration::ZERO);
        }

        let wake = state.wake.notified();
        tokio::pin!(wake);
        let keep_running = loop {
            tokio::select! {
                change = changes.recv() => match change {
                    Ok(change) if WATCHED_TABLES.contains(&change.table.as_str()) => {
                        tokio::time::sleep(DEBOUNCE).await;
                        while let Ok(_) | Err(tokio::sync::broadcast::error::TryRecvError::Lagged(_)) =
                            changes.try_recv()
                        {}
                        break true;
                    }
                    Ok(_) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => break true,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break false,
                },
                _ = &mut wake => break true,
                _ = tokio::time::sleep(RECHECK) => break true,
            }
        };
        if !keep_running {
            return;
        }
    }
}

async fn wait_for_database<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> bool {
    loop {
        if let Some(runtime) = app.try_state::<tauri_plugin_db::ManagedState>() {
            return match runtime.wait_until_ready().await {
                Ok(()) => true,
                Err(error) => {
                    tracing::error!(%error, "search by meaning waiting for the database failed");
                    false
                }
            };
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn enabled(pool: &SqlitePool) -> bool {
    anlg_agent_access::semantic_search_enabled(pool)
        .await
        .unwrap_or(false)
}

async fn index_pass<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    state: &State,
) -> Result<(), String> {
    let pool = state.db.pool();
    let backlog = anlg_agent_access::semantic_index_backlog(pool, MODEL.id)
        .await
        .map_err(|error| error.to_string())?;
    if backlog.is_empty() {
        return Ok(());
    }
    state.indexing.store(true, Ordering::Relaxed);
    emit_progress(app, pool, true).await;
    for session_id in backlog {
        if !enabled(pool).await {
            break;
        }
        let Some(mut job) = anlg_agent_access::prepare_semantic_index(pool, MODEL.id, &session_id)
            .await
            .map_err(|error| error.to_string())?
        else {
            continue;
        };
        let mut vectors = Vec::new();
        for batch in job.pending_passages().chunks(BATCH) {
            let batch = batch.to_vec();
            vectors.extend(
                state
                    .embedder
                    .run(move |embedder| embedder.embed_passages(&batch))
                    .await?,
            );
        }
        job.fill(vectors).map_err(|error| error.to_string())?;
        if !commit_unless_deleted(pool, &state.models_base, &state.index_lock, job).await? {
            break;
        }
        emit_progress(app, pool, true).await;
    }
    state.indexing.store(false, Ordering::Relaxed);
    emit_progress(app, pool, false).await;
    Ok(())
}

/// Stores a meeting's vectors, unless the model was deleted while they were
/// computed: `delete_model` holds `index_lock` while it removes the model and
/// clears the index. False when the model is gone.
async fn commit_unless_deleted(
    pool: &SqlitePool,
    models_base: &Path,
    index_lock: &tokio::sync::Mutex<()>,
    job: anlg_agent_access::SemanticIndexJob,
) -> Result<bool, String> {
    let _indexing = index_lock.lock().await;
    if !MODEL.is_downloaded(models_base) {
        return Ok(false);
    }
    anlg_agent_access::commit_semantic_index(pool, MODEL.id, job)
        .await
        .map_err(|error| error.to_string())?;
    Ok(true)
}

async fn emit_progress<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    pool: &SqlitePool,
    indexing: bool,
) {
    if let Ok(index) = anlg_agent_access::semantic_index_status(pool, MODEL.id).await {
        let _ = SemanticIndexProgress { indexing, index }.emit(app);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_meeting_embedded_while_the_model_was_deleted_adds_no_vectors() {
        let db = anlg_db_core::Db::connect_memory_plain().await.unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        let pool = db.pool();
        sqlx::query("INSERT INTO sessions (id, title) VALUES ('m', 'Budget review')")
            .execute(pool)
            .await
            .unwrap();
        let mut job = anlg_agent_access::prepare_semantic_index(pool, MODEL.id, "m")
            .await
            .unwrap()
            .unwrap();
        let pending = job.pending_passages().len();
        job.fill(vec![vec![1.0; MODEL.dimensions]; pending])
            .unwrap();
        let deleted_models = std::env::temp_dir().join("librelog-no-semantic-model");

        let stored =
            commit_unless_deleted(pool, &deleted_models, &tokio::sync::Mutex::new(()), job)
                .await
                .unwrap();

        assert!(!stored);
        let indexed: i64 = sqlx::query_scalar("SELECT count(*) FROM semantic_index_state")
            .fetch_one(pool)
            .await
            .unwrap();
        assert_eq!(indexed, 0);
    }
}
