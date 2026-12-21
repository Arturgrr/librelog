//! Earlier transcripts of a note. Re-transcribing, clearing the transcript and
//! switching to a version each keep what the note showed before as a version,
//! so no transcript is lost; search, exports and the semantic index read only
//! the note's current transcripts.

use anlg_db_app::{
    RestoredTranscriptInsert, TranscriptSnapshotRow, TranscriptVersionInsert,
    insert_restored_transcript, insert_transcript_version, load_session_transcript_snapshot_rows,
    soft_delete_session_transcripts, take_transcript_version,
};
use anlg_transcript::{
    StoredLiveTranscriptDelta, materialize_live_transcript, parse_stored_speaker_hints,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{SqliteConnection, SqlitePool};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct VersionTranscript {
    source: String,
    provider: String,
    model: String,
    language: String,
    memo: String,
    started_at_ms: i64,
    ended_at_ms: Option<i64>,
    words: Value,
    speaker_hints: Value,
}

impl VersionTranscript {
    fn has_words(&self) -> bool {
        self.words.as_array().is_some_and(|words| !words.is_empty())
    }
}

fn snapshot(row: TranscriptSnapshotRow) -> VersionTranscript {
    let parse = |json: &str| serde_json::from_str::<Value>(json).unwrap_or(Value::Array(vec![]));
    let (words, speaker_hints) = if row.pending_delta_jsons.is_empty() {
        (parse(&row.words_json), parse(&row.speaker_hints_json))
    } else {
        let deltas: Vec<StoredLiveTranscriptDelta> = row
            .pending_delta_jsons
            .iter()
            .filter_map(|delta| serde_json::from_str(delta).ok())
            .collect();
        let (words, hints) = anlg_transcript::normalize_stored_transcript(
            &row.id,
            serde_json::from_str(&row.words_json).unwrap_or_default(),
            parse_stored_speaker_hints(&row.speaker_hints_json),
        );
        let (words, hints) = materialize_live_transcript(words, hints, &deltas);
        (
            serde_json::to_value(words).unwrap_or(Value::Array(vec![])),
            serde_json::to_value(hints).unwrap_or(Value::Array(vec![])),
        )
    };
    VersionTranscript {
        source: row.source,
        provider: row.provider,
        model: row.model,
        language: row.language,
        memo: row.memo,
        started_at_ms: row.started_at_ms,
        ended_at_ms: row.ended_at_ms,
        words,
        speaker_hints,
    }
}

/// Keeps the note's current transcripts as a version; nothing is kept when
/// they hold no words.
pub(crate) async fn save_session_version(
    conn: &mut SqliteConnection,
    session_id: &str,
    reason: &str,
) -> Result<(), String> {
    let transcripts: Vec<VersionTranscript> =
        load_session_transcript_snapshot_rows(conn, session_id)
            .await
            .map_err(|error| error.to_string())?
            .into_iter()
            .map(snapshot)
            .collect();
    if !transcripts.iter().any(VersionTranscript::has_words) {
        return Ok(());
    }
    let named = transcripts
        .iter()
        .rev()
        .find(|transcript| !transcript.model.is_empty() || !transcript.provider.is_empty());
    insert_transcript_version(
        conn,
        &TranscriptVersionInsert {
            session_id: session_id.to_owned(),
            reason: reason.to_owned(),
            provider: named.map(|t| t.provider.clone()).unwrap_or_default(),
            model: named.map(|t| t.model.clone()).unwrap_or_default(),
            transcripts_json: serde_json::to_string(&transcripts)
                .map_err(|error| error.to_string())?,
        },
    )
    .await
    .map_err(|error| error.to_string())
}

/// Removes the note's transcript, keeping it as a version. The recording
/// stays, so the note can be transcribed again.
pub async fn clear_session_transcript(pool: &SqlitePool, session_id: &str) -> Result<(), String> {
    let mut transaction = pool
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(|error| error.to_string())?;
    save_session_version(&mut transaction, session_id, "cleared").await?;
    soft_delete_session_transcripts(&mut transaction, session_id)
        .await
        .map_err(|error| error.to_string())?;
    transaction
        .commit()
        .await
        .map_err(|error| error.to_string())
}

/// Makes a version the note's transcript again. What the note showed before
/// becomes a version in its place.
pub async fn restore_transcript_version(pool: &SqlitePool, version_id: &str) -> Result<(), String> {
    let mut transaction = pool
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(|error| error.to_string())?;
    let version = take_transcript_version(&mut transaction, version_id)
        .await
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "transcript version not found".to_string())?;
    let transcripts: Vec<VersionTranscript> =
        serde_json::from_str(&version.transcripts_json).map_err(|error| error.to_string())?;
    save_session_version(&mut transaction, &version.session_id, "replaced").await?;
    soft_delete_session_transcripts(&mut transaction, &version.session_id)
        .await
        .map_err(|error| error.to_string())?;
    for transcript in transcripts {
        let inserted = insert_restored_transcript(
            &mut transaction,
            &RestoredTranscriptInsert {
                session_id: version.session_id.clone(),
                source: transcript.source,
                provider: transcript.provider,
                model: transcript.model,
                language: transcript.language,
                memo: transcript.memo,
                started_at_ms: transcript.started_at_ms,
                ended_at_ms: transcript.ended_at_ms,
                words_json: transcript.words.to_string(),
                speaker_hints_json: transcript.speaker_hints.to_string(),
            },
        )
        .await
        .map_err(|error| error.to_string())?;
        // A deleted note takes no transcript; dropping the transaction keeps
        // the version and the note as they were.
        if !inserted {
            return Err("the note was deleted".to_string());
        }
    }
    transaction
        .commit()
        .await
        .map_err(|error| error.to_string())
}

/// Deletes for good the transcripts, versions and highlights of meetings that
/// ended more than `days` ago, keeping their notes, summaries and recordings.
/// Returns how many meetings lost their transcript.
pub async fn expire_session_transcripts(pool: &SqlitePool, days: u32) -> Result<u64, String> {
    let modifier = format!("-{days} days");
    let mut transaction = pool
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(|error| error.to_string())?;
    sqlx::query(
        "CREATE TEMP TABLE IF NOT EXISTS expired_transcript_sessions (id TEXT PRIMARY KEY)",
    )
    .execute(&mut *transaction)
    .await
    .map_err(|error| error.to_string())?;
    sqlx::query("DELETE FROM expired_transcript_sessions")
        .execute(&mut *transaction)
        .await
        .map_err(|error| error.to_string())?;
    let expired = sqlx::query(
        "INSERT INTO expired_transcript_sessions (id)
         SELECT session.id FROM sessions AS session
         WHERE session.ended_at <> ''
           AND session.ended_at < strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ?)
           AND (
             EXISTS (SELECT 1 FROM transcripts WHERE session_id = session.id)
             OR EXISTS (SELECT 1 FROM transcript_versions WHERE session_id = session.id)
           )",
    )
    .bind(&modifier)
    .execute(&mut *transaction)
    .await
    .map_err(|error| error.to_string())?
    .rows_affected();
    for statement in [
        "DELETE FROM transcript_live_deltas WHERE transcript_id IN (
           SELECT id FROM transcripts
           WHERE session_id IN (SELECT id FROM expired_transcript_sessions))",
        "DELETE FROM transcript_live_state WHERE transcript_id IN (
           SELECT id FROM transcripts
           WHERE session_id IN (SELECT id FROM expired_transcript_sessions))",
        "DELETE FROM transcript_highlights
         WHERE session_id IN (SELECT id FROM expired_transcript_sessions)",
        "DELETE FROM transcript_versions
         WHERE session_id IN (SELECT id FROM expired_transcript_sessions)",
        "DELETE FROM transcripts
         WHERE session_id IN (SELECT id FROM expired_transcript_sessions)",
        "DELETE FROM expired_transcript_sessions",
    ] {
        sqlx::query(statement)
            .execute(&mut *transaction)
            .await
            .map_err(|error| error.to_string())?;
    }
    transaction
        .commit()
        .await
        .map_err(|error| error.to_string())?;
    Ok(expired)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::batch_transcript::{SaveBatchTranscriptRequest, save_batch_transcript};
    use anlg_db_core::Db;
    use anlg_transcript::{BatchTranscriptPromotion, StoredTranscriptWord};

    async fn current_words(db: &Db) -> Vec<String> {
        let rows: Vec<String> = sqlx::query_scalar(
            "SELECT words_json FROM transcripts
             WHERE session_id = 'session-1' AND deleted_at IS NULL
             ORDER BY started_at_ms",
        )
        .fetch_all(db.pool())
        .await
        .unwrap();
        rows.iter()
            .flat_map(|json| serde_json::from_str::<Vec<StoredTranscriptWord>>(json).unwrap())
            .filter_map(|word| word.text)
            .collect()
    }

    async fn versions(db: &Db) -> Vec<(String, String, String)> {
        sqlx::query_as(
            "SELECT id, reason, model FROM transcript_versions
             WHERE session_id = 'session-1' ORDER BY rowid",
        )
        .fetch_all(db.pool())
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn retranscribing_keeps_the_previous_transcript_as_a_version_that_can_be_restored() {
        let db = Db::connect_memory_plain().await.unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        sqlx::query("INSERT INTO sessions (id, workspace_id) VALUES ('session-1', 'workspace-1')")
            .execute(db.pool())
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO transcripts (id, session_id, model, started_at_ms, words_json)
             VALUES ('live', 'session-1', 'live-model', 1000,
                     '[{\"id\":\"old\",\"text\":\" first\",\"start_ms\":0,\"end_ms\":90}]')",
        )
        .execute(db.pool())
        .await
        .unwrap();

        save_batch_transcript(
            db.pool(),
            SaveBatchTranscriptRequest {
                session_id: "session-1".into(),
                transcript_id: Some("batch".into()),
                owner_user_id: String::new(),
                created_at: "2026-12-14T12:00:00.000Z".into(),
                started_at: 1000.0,
                memo: String::new(),
                provider: "local".into(),
                model: "batch-model".into(),
                words: vec![StoredTranscriptWord {
                    id: "new".into(),
                    text: Some(" second".into()),
                    start_ms: Some(0.0),
                    end_ms: Some(90.0),
                    channel: None,
                    speaker: None,
                    metadata: None,
                }],
                hints: vec![],
                promotion: BatchTranscriptPromotion::WholeSession,
                mark_audio_complete: true,
                vocabulary: vec![],
                fuzzy: Default::default(),
                keep_version: true,
            },
        )
        .await
        .unwrap();
        assert_eq!(current_words(&db).await, [" second"]);
        let kept = versions(&db).await;
        assert_eq!(
            kept.iter()
                .map(|(_, reason, model)| (reason.as_str(), model.as_str()))
                .collect::<Vec<_>>(),
            [("retranscribed", "live-model")]
        );

        restore_transcript_version(db.pool(), &kept[0].0)
            .await
            .unwrap();
        assert_eq!(current_words(&db).await, [" first"]);
        assert_eq!(
            versions(&db)
                .await
                .iter()
                .map(|(_, reason, model)| (reason.as_str(), model.as_str()))
                .collect::<Vec<_>>(),
            [("replaced", "batch-model")]
        );

        clear_session_transcript(db.pool(), "session-1")
            .await
            .unwrap();
        assert!(current_words(&db).await.is_empty());
        assert_eq!(versions(&db).await.len(), 2);

        // Restoring into a trashed note fails without losing the version.
        sqlx::query(
            "UPDATE sessions SET deleted_at = '2026-12-15T00:00:00Z' WHERE id = 'session-1'",
        )
        .execute(db.pool())
        .await
        .unwrap();
        let before = versions(&db).await;
        assert!(
            restore_transcript_version(db.pool(), &before[0].0)
                .await
                .is_err()
        );
        assert_eq!(versions(&db).await, before);
    }

    #[tokio::test]
    async fn expiring_transcripts_keeps_recent_meetings_and_notes() {
        let db = Db::connect_memory_plain().await.unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        sqlx::query(
            "INSERT INTO sessions (id, ended_at) VALUES
               ('old', '2020-01-01T00:00:00Z'),
               ('recent', strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
               ('live', '')",
        )
        .execute(db.pool())
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO transcripts (id, session_id) VALUES
               ('t-old', 'old'), ('t-recent', 'recent'), ('t-live', 'live')",
        )
        .execute(db.pool())
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO session_documents (id, session_id, body) VALUES ('old', 'old', 'kept')",
        )
        .execute(db.pool())
        .await
        .unwrap();

        assert_eq!(expire_session_transcripts(db.pool(), 30).await.unwrap(), 1);

        let left: Vec<String> =
            sqlx::query_scalar("SELECT session_id FROM transcripts ORDER BY id")
                .fetch_all(db.pool())
                .await
                .unwrap();
        assert_eq!(left, ["live", "recent"]);
        let notes: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM session_documents")
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(notes, 1);
        assert_eq!(expire_session_transcripts(db.pool(), 30).await.unwrap(), 0);
    }
}
