use std::sync::Arc;
use std::time::{Duration, Instant};

use anlg_audio_retention::Recordings;
use sqlx::SqlitePool;
use tauri::Manager;
use tauri_plugin_fs_sync::FsSyncPluginExt;
use tauri_specta::Event;

use crate::{BatchSessionRegistry, ListenerPluginExt};

const SWEEP_INTERVAL: Duration = Duration::from_secs(60);
const VOICEPRINT_CLEANUP_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum SessionAudioRetentionPhase {
    Deleting,
    Deleted,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, specta::Type, tauri_specta::Event)]
pub struct SessionAudioRetentionEvent {
    pub session_id: String,
    pub phase: SessionAudioRetentionPhase,
}

pub(crate) fn db_pool<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> Option<SqlitePool> {
    app.try_state::<tauri_plugin_db::ManagedState>()
        .map(|state| state.pool().clone())
}

fn batch_session_belongs_to(batch_session_id: &str, session_id: &str) -> bool {
    batch_session_id
        .strip_prefix(session_id)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(':'))
}

/// Conservative: any uncertainty about capture or batch state keeps the audio.
async fn session_audio_is_idle<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    session_id: &str,
) -> bool {
    let Ok(snapshot) = app.listener().get_capture_snapshot().await else {
        return false;
    };
    if snapshot.active_session_id.as_deref() == Some(session_id)
        || snapshot
            .finalizing_session_ids
            .iter()
            .any(|id| id == session_id)
    {
        return false;
    }

    let registry = app.state::<Arc<BatchSessionRegistry>>();
    registry.sessions.lock().is_ok_and(|sessions| {
        !sessions
            .keys()
            .any(|id| batch_session_belongs_to(id, session_id))
    })
}

/// The recordings of this app, for the rules that delete them.
pub(crate) struct AppRecordings<'a, R: tauri::Runtime>(pub &'a tauri::AppHandle<R>);

impl<R: tauri::Runtime> AppRecordings<'_, R> {
    fn emit(&self, session_id: &str, phase: SessionAudioRetentionPhase) {
        let _ = SessionAudioRetentionEvent {
            session_id: session_id.to_string(),
            phase,
        }
        .emit(self.0);
    }
}

impl<R: tauri::Runtime> Recordings for AppRecordings<'_, R> {
    type Guard = tokio::sync::OwnedMutexGuard<()>;

    async fn lock(&self, session_id: &str) -> Self::Guard {
        self.0.fs_sync().lock_session_audio(session_id).await
    }

    async fn is_idle(&self, session_id: &str) -> bool {
        session_audio_is_idle(self.0, session_id).await
    }

    fn delete(&self, session_id: &str) -> Result<bool, String> {
        self.0.fs_sync().delete_session_audio_locked(session_id)
    }

    fn deleting(&self, session_id: &str) {
        self.emit(session_id, SessionAudioRetentionPhase::Deleting);
    }

    fn deleted(&self, session_id: &str) {
        self.emit(session_id, SessionAudioRetentionPhase::Deleted);
    }
}

pub(crate) fn spawn<R: tauri::Runtime>(app: tauri::AppHandle<R>) {
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(SWEEP_INTERVAL);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut last_voiceprint_cleanup: Option<Instant> = None;
        loop {
            interval.tick().await;
            let Some(pool) = db_pool(&app) else {
                continue;
            };
            if let Err(error) = anlg_audio_retention::sweep(&AppRecordings(&app), &pool).await {
                tracing::warn!(%error, "audio_retention_sweep_failed");
            }
            if last_voiceprint_cleanup.is_none_or(|at| at.elapsed() >= VOICEPRINT_CLEANUP_INTERVAL)
            {
                last_voiceprint_cleanup = Some(Instant::now());
                if let Err(error) =
                    crate::voiceprint::cleanup_expired_voiceprint_candidates(&app, &pool).await
                {
                    tracing::warn!(%error, "voiceprint_candidate_cleanup_failed");
                }
            }
        }
    });
}

/// Deletes local audio right after processing when the retention policy is `none`.
#[tauri::command]
#[specta::specta]
pub async fn delete_processed_session_audio<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    session_id: String,
) -> Result<bool, String> {
    let pool = db_pool(&app).ok_or_else(|| "database is not ready yet".to_string())?;
    anlg_audio_retention::delete_processed(&AppRecordings(&app), &pool, &session_id).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_sessions_match_their_capture_session_only() {
        assert!(batch_session_belongs_to("s1", "s1"));
        assert!(batch_session_belongs_to("s1:recovery", "s1"));
        assert!(!batch_session_belongs_to("s10", "s1"));
    }
}
