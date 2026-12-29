use std::sync::Arc;

use anlg_known_voices::{KnownVoices, Vault, Voices};
use tauri::Manager;
use tauri_plugin_store2::Store2PluginExt;

const MIC_ISOLATION_STORE_SCOPE: &str = "transcription.mic_isolation";

struct Keyring<R: tauri::Runtime>(tauri::AppHandle<R>);

impl<R: tauri::Runtime> Vault for Keyring<R> {
    fn read(&self, scope: &str, key: &str) -> Result<Option<String>, String> {
        tauri_plugin_store2::read_secret_blocking(&self.0, scope, key)
    }

    fn write(&self, scope: &str, key: &str, value: &str) -> Result<(), String> {
        tauri_plugin_store2::write_secret_blocking(&self.0, scope, key, value)
    }

    fn delete(&self, scope: &str, key: &str) -> Result<(), String> {
        tauri_plugin_store2::delete_secret_blocking(&self.0, scope, key)
    }
}

fn voices<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> Result<Voices, String> {
    let pool = app
        .try_state::<tauri_plugin_db::ManagedState>()
        .map(|state| state.pool().clone())
        .ok_or_else(|| "database is not ready yet".to_string())?;
    Ok(Voices::new(pool, Arc::new(Keyring(app.clone()))))
}

#[tauri::command]
#[specta::specta]
pub async fn extract_voiceprint_candidates<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    session_id: String,
    transcript_id: String,
    audio_path: String,
) -> Result<u32, String> {
    let isolated = mic_isolated_for_session(&app, &session_id) == Some(true);
    let voices = voices(&app)?;
    anlg_known_voices::extract_voiceprint_candidates(
        &voices,
        session_id,
        transcript_id,
        audio_path,
        isolated,
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn promote_voiceprint_candidates<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    transcript_id: String,
    speaker_channel: i32,
    speaker_index: Option<i32>,
    human_id: String,
) -> Result<u32, String> {
    anlg_known_voices::promote_voiceprint_candidates(
        &voices(&app)?,
        transcript_id,
        speaker_channel,
        speaker_index,
        human_id,
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn list_known_voices<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<KnownVoices, String> {
    anlg_known_voices::list_known_voices(&voices(&app)?).await
}

/// Forgets the voice of `human_id`, or every voiceprint and unnamed sample when `None`:
/// the rows and the keychain entries holding the embeddings. Later meetings no longer
/// recognize them; names already in transcripts stay.
#[tauri::command]
#[specta::specta]
pub async fn forget_known_voices<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    human_id: Option<String>,
) -> Result<u32, String> {
    anlg_known_voices::forget_known_voices(&voices(&app)?, human_id).await
}

/// Gets "Keep only my voice" ready for dictation. `false` while `human_id` has no voiceprint.
#[tauri::command]
#[specta::specta]
pub async fn load_own_voice<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    human_id: String,
) -> Result<bool, String> {
    Ok(load_owner(&app, &human_id).await)
}

pub(crate) async fn load_owner<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    human_id: &str,
) -> bool {
    match voices(app) {
        Ok(voices) => anlg_known_voices::load_owner(&voices, human_id).await,
        Err(error) => {
            tracing::warn!(%error, "own_voice_voiceprint_unavailable");
            false
        }
    }
}

pub(crate) async fn known_speakers_for_session<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    session_id: &str,
) -> Vec<anlg_transcription_core::listener2::KnownSpeaker> {
    let Ok(voices) = voices(app) else {
        return Vec::new();
    };
    anlg_known_voices::known_speakers_for_session(&voices, session_id)
        .await
        .into_iter()
        .map(|speaker| anlg_transcription_core::listener2::KnownSpeaker {
            id: speaker.id,
            embedding: speaker.embedding,
        })
        .collect()
}

pub(crate) async fn cleanup_expired_voiceprint_candidates<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    pool: &sqlx::SqlitePool,
) -> Result<(), sqlx::Error> {
    let voices = Voices::new(pool.clone(), Arc::new(Keyring(app.clone())));
    anlg_known_voices::cleanup_expired_voiceprint_candidates(&voices).await
}

/// Remembers a stopped session's mic isolation on disk so extraction after a relaunch or crash
/// recovery still sees it; the in-memory cache alone dies with the process.
pub(crate) fn persist_mic_isolation<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    session_id: &str,
    value: Option<bool>,
) {
    let store = match app
        .store2()
        .scoped_store::<String>(MIC_ISOLATION_STORE_SCOPE)
    {
        Ok(store) => store,
        Err(error) => {
            tracing::warn!(%error, "mic_isolation_store_unavailable");
            return;
        }
    };
    let result = match value {
        Some(value) => store.set(session_id.to_string(), value),
        None => store.delete(session_id.to_string()),
    };
    if let Err(error) = result {
        tracing::warn!(%error, "mic_isolation_persist_failed");
    }
}

fn mic_isolated_for_session<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    session_id: &str,
) -> Option<bool> {
    let cached = app
        .try_state::<crate::MicIsolationCache>()
        .and_then(|cache| cache.lock().ok()?.get(session_id).copied());
    if cached.is_some() {
        return cached;
    }
    app.store2()
        .scoped_store::<String>(MIC_ISOLATION_STORE_SCOPE)
        .ok()?
        .get::<bool>(session_id.to_string())
        .ok()
        .flatten()
}
