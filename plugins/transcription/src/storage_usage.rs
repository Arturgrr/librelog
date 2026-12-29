use tauri_plugin_settings::SettingsPluginExt;

use crate::audio_retention::{AppRecordings, db_pool};

#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize, specta::Type)]
pub struct StorageUsage {
    /// Meeting recordings, with recordings kept for crash recovery.
    pub audio_bytes: u64,
    pub database_bytes: u64,
    /// The size of each folder asked for, in the same order.
    pub folder_bytes: Vec<u64>,
    /// Free space on the disk that holds the notes, when it can be read.
    pub free_bytes: Option<u64>,
}

/// How much space recordings, the database and the given folders (the
/// downloaded models) take.
#[tauri::command]
#[specta::specta]
pub async fn storage_usage<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    folders: Vec<String>,
) -> Result<StorageUsage, String> {
    let sessions = app
        .settings()
        .vault_base()
        .map_err(|error| error.to_string())?
        .join("sessions")
        .into_std_path_buf();
    let database = match db_pool(&app) {
        Some(pool) => anlg_audio_retention::database_file(&pool)
            .await
            .map_err(|error| error.to_string())?,
        None => String::new(),
    };
    tauri::async_runtime::spawn_blocking(move || {
        let usage = anlg_audio_retention::measure(&sessions, &database, &folders);
        StorageUsage {
            audio_bytes: usage.audio_bytes,
            database_bytes: usage.database_bytes,
            folder_bytes: usage.folder_bytes,
            free_bytes: usage.free_bytes,
        }
    })
    .await
    .map_err(|error| error.to_string())
}

/// Deletes the recordings of notes older than `days` whose transcript is
/// saved, keeping the notes and transcripts; returns how many it deleted.
#[tauri::command]
#[specta::specta]
pub async fn delete_session_audio_older_than<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    days: u32,
) -> Result<u32, String> {
    let pool = db_pool(&app).ok_or_else(|| "database is not ready yet".to_string())?;
    anlg_audio_retention::delete_older_than(&AppRecordings(&app), &pool, days).await
}
