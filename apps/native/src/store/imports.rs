use anlg_agent_access::{WatchedFolderScan, cleanup_recording_imports};
use anlg_db_core::Db;

use super::Settings;

/// A recording that waits to become a note.
#[derive(Clone, Debug, PartialEq, sqlx::FromRow)]
pub struct Import {
    pub id: String,
    pub note: String,
    pub file: String,
}

/// Says that this app takes the recordings that wait, and ends the ones that it
/// or another one left halfway.
pub async fn keep_importing(db: &Db, worker: &str, vault: &str) -> anyhow::Result<()> {
    let pool = db.pool();
    sqlx::query(
        "INSERT INTO local_recording_import_worker (id, vault_path, updated_at)
         VALUES (?, ?, unixepoch())
         ON CONFLICT(id) DO UPDATE
         SET updated_at = excluded.updated_at, vault_path = excluded.vault_path",
    )
    .bind(worker)
    .bind(vault)
    .execute(pool)
    .await?;
    sqlx::query(
        "UPDATE local_recording_import_jobs SET updated_at = unixepoch()
         WHERE worker_id = ? AND processing_status NOT IN ('done', 'failed')",
    )
    .bind(worker)
    .execute(pool)
    .await?;
    sqlx::query(
        "UPDATE local_recording_import_jobs SET processing_status = 'failed',
           error = 'Desktop processing was interrupted. The meeting and any completed transcript were preserved.',
           updated_at = unixepoch()
         WHERE processing_status IN ('importing', 'transcribing', 'summarizing')
           AND updated_at < unixepoch() - 120",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "UPDATE local_recording_import_jobs
         SET processing_status = 'failed', error = 'Meeting was deleted.', updated_at = unixepoch()
         WHERE processing_status = 'queued' AND NOT EXISTS (
           SELECT 1 FROM sessions WHERE sessions.id = meeting_id AND deleted_at IS NULL
         )",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "UPDATE local_recording_import_jobs SET processing_status = 'failed',
           error = 'Recording import is disabled by managed policy.', updated_at = unixepoch()
         WHERE processing_status = 'queued' AND EXISTS (
           SELECT 1 FROM managed_app_settings
           WHERE id = 'intelligence_disabled' AND value_json = 'true'
         )",
    )
    .execute(pool)
    .await?;
    cleanup_recording_imports(pool, vault).await?;
    let ended: Vec<(String, String)> = sqlx::query_as(
        "SELECT id, file_path FROM local_recording_import_jobs
         WHERE processing_status IN ('done', 'failed') AND file_path != ''",
    )
    .fetch_all(pool)
    .await?;
    for (id, file) in ended {
        match tokio::fs::remove_file(&file).await {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                tracing::warn!(%error, "could not remove an imported file");
            }
            _ => {
                sqlx::query("UPDATE local_recording_import_jobs SET file_path = '' WHERE id = ?")
                    .bind(id)
                    .execute(pool)
                    .await?;
            }
        }
    }
    Ok(())
}

/// Takes the recording that has waited the longest.
pub async fn next_import(db: &Db, worker: &str) -> anyhow::Result<Option<Import>> {
    let taken = sqlx::query_as(
        "UPDATE local_recording_import_jobs
         SET worker_id = ?, processing_status = 'importing', updated_at = unixepoch()
         WHERE processing_status = 'queued' AND id = (
           SELECT id FROM local_recording_import_jobs WHERE processing_status = 'queued'
           ORDER BY updated_at, id LIMIT 1
         )
         RETURNING id, meeting_id AS note, file_path AS file",
    );
    Ok(taken.bind(worker).fetch_optional(db.pool()).await?)
}

/// How far an import is. The words are the ones that whoever asked for it reads.
pub async fn set_import(
    db: &Db,
    id: &str,
    status: &str,
    summary: &str,
    error: Option<&str>,
) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE local_recording_import_jobs
         SET processing_status = ?, summary_status = ?, error = ?, updated_at = unixepoch()
         WHERE id = ? AND processing_status NOT IN ('done', 'failed')",
    )
    .bind(status)
    .bind(summary)
    .bind(error)
    .bind(id)
    .execute(db.pool())
    .await?;
    Ok(())
}

/// The folder whose new files become notes, when there is one.
pub async fn watched_folder(db: &Db) -> anyhow::Result<Option<WatchedFolderScan>> {
    let settings = Settings::load(db).await?;
    let folder = settings.text("watched_folder_path");
    if !settings.is_on("watched_folder_enabled") || folder.trim().is_empty() {
        return Ok(None);
    }
    let destination = settings.text("watched_folder_destination");
    Ok(Some(WatchedFolderScan {
        folder,
        extensions: settings
            .text("watched_folder_extensions")
            .split(|letter: char| letter == ',' || letter.is_whitespace())
            .map(|extension| extension.trim_start_matches('.').to_lowercase())
            .filter(|extension| !extension.is_empty())
            .collect(),
        folder_path: (!destination.is_empty()).then_some(destination),
    }))
}
