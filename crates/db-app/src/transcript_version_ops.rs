use sqlx::{Row, SqliteConnection, SqlitePool};

use crate::transcript_batch_ops::load_pending_delta_jsons;

/// Versions kept per note; the oldest go first.
const MAX_TRANSCRIPT_VERSIONS: i64 = 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptSnapshotRow {
    pub id: String,
    pub source: String,
    pub provider: String,
    pub model: String,
    pub language: String,
    pub memo: String,
    pub started_at_ms: i64,
    pub ended_at_ms: Option<i64>,
    pub words_json: String,
    pub speaker_hints_json: String,
    pub pending_delta_jsons: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptVersionInsert {
    pub session_id: String,
    pub reason: String,
    pub provider: String,
    pub model: String,
    pub transcripts_json: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoredTranscriptInsert {
    pub session_id: String,
    pub source: String,
    pub provider: String,
    pub model: String,
    pub language: String,
    pub memo: String,
    pub started_at_ms: i64,
    pub ended_at_ms: Option<i64>,
    pub words_json: String,
    pub speaker_hints_json: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptVersionRow {
    pub session_id: String,
    pub transcripts_json: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptHighlightRow {
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
    pub comment: String,
}

/// The note's current transcripts with their unmaterialized live deltas.
pub async fn load_session_transcript_snapshot_rows(
    conn: &mut SqliteConnection,
    session_id: &str,
) -> Result<Vec<TranscriptSnapshotRow>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT id, source, provider, model, language, memo, started_at_ms,
                ended_at_ms, words_json, speaker_hints_json
         FROM transcripts
         WHERE session_id = ? AND deleted_at IS NULL
         ORDER BY started_at_ms, created_at, id",
    )
    .bind(session_id)
    .fetch_all(&mut *conn)
    .await?;

    let mut transcripts = Vec::with_capacity(rows.len());
    for row in rows {
        let id: String = row.try_get("id")?;
        let pending_delta_jsons = load_pending_delta_jsons(conn, &id).await?;
        transcripts.push(TranscriptSnapshotRow {
            id,
            source: row.try_get("source")?,
            provider: row.try_get("provider")?,
            model: row.try_get("model")?,
            language: row.try_get("language")?,
            memo: row.try_get("memo")?,
            started_at_ms: row.try_get("started_at_ms")?,
            ended_at_ms: row.try_get("ended_at_ms")?,
            words_json: row.try_get("words_json")?,
            speaker_hints_json: row.try_get("speaker_hints_json")?,
            pending_delta_jsons,
        });
    }
    Ok(transcripts)
}

pub async fn insert_transcript_version(
    conn: &mut SqliteConnection,
    version: &TranscriptVersionInsert,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO transcript_versions (
            id, session_id, reason, provider, model, transcripts_json
         ) VALUES (lower(hex(randomblob(16))), ?, ?, ?, ?, ?)",
    )
    .bind(&version.session_id)
    .bind(&version.reason)
    .bind(&version.provider)
    .bind(&version.model)
    .bind(&version.transcripts_json)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "DELETE FROM transcript_versions
         WHERE session_id = ?
           AND id NOT IN (
             SELECT id FROM transcript_versions
             WHERE session_id = ?
             ORDER BY created_at DESC, rowid DESC
             LIMIT ?
           )",
    )
    .bind(&version.session_id)
    .bind(&version.session_id)
    .bind(MAX_TRANSCRIPT_VERSIONS)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Removes the version and returns what it held.
pub async fn take_transcript_version(
    conn: &mut SqliteConnection,
    version_id: &str,
) -> Result<Option<TranscriptVersionRow>, sqlx::Error> {
    let row = sqlx::query(
        "DELETE FROM transcript_versions WHERE id = ?
         RETURNING session_id, transcripts_json",
    )
    .bind(version_id)
    .fetch_optional(&mut *conn)
    .await?;
    row.map(|row| {
        Ok(TranscriptVersionRow {
            session_id: row.try_get("session_id")?,
            transcripts_json: row.try_get("transcripts_json")?,
        })
    })
    .transpose()
}

pub async fn soft_delete_session_transcripts(
    conn: &mut SqliteConnection,
    session_id: &str,
) -> Result<u64, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE transcripts
         SET deleted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now'),
             updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         WHERE session_id = ? AND deleted_at IS NULL",
    )
    .bind(session_id)
    .execute(&mut *conn)
    .await?;
    Ok(result.rows_affected())
}

pub async fn insert_restored_transcript(
    conn: &mut SqliteConnection,
    transcript: &RestoredTranscriptInsert,
) -> Result<bool, sqlx::Error> {
    let inserted = sqlx::query(
        "INSERT INTO transcripts (
            id, workspace_id, owner_user_id, session_id, source, provider,
            model, language, started_at_ms, ended_at_ms, audio_attachment_id,
            memo, words_json, speaker_hints_json, metadata_json
         )
         SELECT lower(hex(randomblob(16))), session.workspace_id,
                session.owner_user_id, session.id, ?, ?, ?, ?, ?, ?, '',
                ?, ?, ?, '{}'
         FROM sessions AS session
         WHERE session.id = ? AND session.deleted_at IS NULL",
    )
    .bind(&transcript.source)
    .bind(&transcript.provider)
    .bind(&transcript.model)
    .bind(&transcript.language)
    .bind(transcript.started_at_ms)
    .bind(transcript.ended_at_ms)
    .bind(&transcript.memo)
    .bind(&transcript.words_json)
    .bind(&transcript.speaker_hints_json)
    .bind(&transcript.session_id)
    .execute(&mut *conn)
    .await?;
    Ok(inserted.rows_affected() > 0)
}

pub async fn list_session_transcript_highlights(
    pool: &SqlitePool,
    session_id: &str,
) -> Result<Vec<TranscriptHighlightRow>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT start_ms, end_ms, text, comment
         FROM transcript_highlights
         WHERE session_id = ?
         ORDER BY start_ms, created_at, id",
    )
    .bind(session_id)
    .fetch_all(pool)
    .await?;
    rows.into_iter()
        .map(|row| {
            Ok(TranscriptHighlightRow {
                start_ms: row.try_get("start_ms")?,
                end_ms: row.try_get("end_ms")?,
                text: row.try_get("text")?,
                comment: row.try_get("comment")?,
            })
        })
        .collect()
}
