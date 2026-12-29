//! Transcriptions and summaries that failed or stopped, as the current app
//! lists them.

use anlg_db_core::Db;
use sqlx::Row as _;

const PENDING: &str = "auto_enhance_pending:";
const DISMISSED: &str = "recovery_dismissed:";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Stage {
    Transcript,
    Summary,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Unfinished {
    /// `import`, `transcription` or `summary`.
    pub kind: String,
    pub key: String,
    pub note: String,
    pub title: String,
    pub stage: Stage,
    pub at: String,
}

/// Work without progress for ten minutes, and failed imports at once. One for
/// each note and stage.
pub async fn unfinished(db: &Db) -> anyhow::Result<Vec<Unfinished>> {
    let rows = sqlx::query(
        "SELECT * FROM (
           SELECT 'import' AS kind, job.id AS key, job.meeting_id AS note, session.title,
             CASE WHEN job.summary_status = 'failed' OR job.error LIKE 'summarizing%'
               THEN 'summary' ELSE 'transcript' END AS stage,
             strftime('%Y-%m-%dT%H:%M:%SZ', job.updated_at, 'unixepoch') AS at
           FROM local_recording_import_jobs AS job
           JOIN sessions AS session ON session.id = job.meeting_id AND session.deleted_at IS NULL
           WHERE job.processing_status = 'failed'
           UNION ALL
           SELECT 'transcription', audio.session_id, audio.session_id, session.title,
             'transcript', audio.updated_at
           FROM session_attachments AS audio
           JOIN sessions AS session ON session.id = audio.session_id AND session.deleted_at IS NULL
           WHERE audio.source_type = 'session_audio' AND audio.source_id = 'primary'
             AND audio.deleted_at IS NULL AND json_valid(audio.metadata_json)
             AND json_extract(audio.metadata_json, '$.transcript_status') = 'processing'
             AND audio.updated_at < strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-10 minutes')
           UNION ALL
           SELECT 'summary', session.id, session.id, session.title, 'summary', setting.updated_at
           FROM app_settings AS setting
           JOIN sessions AS session ON session.id = substr(setting.id, length(?1) + 1)
             AND session.deleted_at IS NULL
           WHERE setting.id LIKE ?1 || '%'
             AND setting.updated_at < strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-10 minutes')
         ) AS item
         WHERE NOT EXISTS (SELECT 1 FROM app_settings AS dismissed
           WHERE dismissed.id = ?2 || item.kind || ':' || item.key)
         ORDER BY item.at DESC LIMIT 200",
    )
    .bind(PENDING)
    .bind(DISMISSED)
    .fetch_all(db.pool())
    .await?;
    let mut found: Vec<Unfinished> = Vec::new();
    for row in rows {
        let stage: String = row.try_get("stage")?;
        let item = Unfinished {
            kind: row.try_get("kind")?,
            key: row.try_get("key")?,
            note: row.try_get("note")?,
            title: row.try_get("title")?,
            stage: if stage == "summary" {
                Stage::Summary
            } else {
                Stage::Transcript
            },
            at: row.try_get("at")?,
        };
        if !(found.iter()).any(|it| it.note == item.note && it.stage == item.stage) {
            found.push(item);
        }
    }
    Ok(found)
}

/// Leaves one out of the list, and stops a summary from being tried again.
pub async fn dismiss_unfinished(db: &Db, item: &Unfinished) -> anyhow::Result<()> {
    let mut transaction = db.pool().begin().await?;
    sqlx::query(
        "INSERT INTO app_settings (id, value_json, updated_at)
           VALUES (?, ?, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
         ON CONFLICT(id) DO UPDATE SET value_json = excluded.value_json,
           updated_at = excluded.updated_at",
    )
    .bind(format!("{DISMISSED}{}:{}", item.kind, item.key))
    .bind(serde_json::to_string(&item.at)?)
    .execute(&mut *transaction)
    .await?;
    if item.kind == "summary" {
        sqlx::query("DELETE FROM app_settings WHERE id = ?")
            .bind(format!("{PENDING}{}", item.note))
            .execute(&mut *transaction)
            .await?;
    }
    transaction.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    #[test]
    fn what_stopped_is_listed_until_it_is_dismissed() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        store.block_on(|db| async move {
            sqlx::raw_sql(
                r#"INSERT INTO sessions (id, title, owner_user_id) VALUES ('a', 'Stuck', 'me'), ('b', 'Working', 'me');
                INSERT INTO session_attachments (id, session_id, filename, relative_path, source_type, source_id, metadata_json, updated_at) VALUES
                  ('x', 'a', 'audio.mp3', 'audio.mp3', 'session_audio', 'primary', '{"transcript_status":"processing"}', '2026-01-01T00:00:00.000Z'),
                  ('y', 'b', 'audio.mp3', 'audio.mp3', 'session_audio', 'primary', '{"transcript_status":"processing"}', strftime('%Y-%m-%dT%H:%M:%fZ', 'now'));
                INSERT INTO app_settings (id, value_json, updated_at) VALUES ('auto_enhance_pending:a', '1', '2026-01-02T00:00:00.000Z');"#,
            )
            .execute(db.pool())
            .await
            .unwrap();
            let found = unfinished(&db).await.unwrap();
            let stages: Vec<_> = found.iter().map(|it| (&*it.title, it.stage)).collect();
            assert_eq!(stages, [("Stuck", Stage::Summary), ("Stuck", Stage::Transcript)]);
            for item in &found {
                dismiss_unfinished(&db, item).await.unwrap();
            }
            assert!(unfinished(&db).await.unwrap().is_empty());
            let pending: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM app_settings WHERE id LIKE 'auto_enhance%'")
                .fetch_one(db.pool())
                .await
                .unwrap();
            assert_eq!(pending, 0);
        });
    }
}
