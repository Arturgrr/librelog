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
        anlg_agent_access::commit_semantic_index(pool, MODEL.id, job)
            .await
            .map_err(|error| error.to_string())?;
        emit_progress(app, pool, true).await;
    }
    state.indexing.store(false, Ordering::Relaxed);
    emit_progress(app, pool, false).await;
    Ok(())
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
