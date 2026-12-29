//! How long the recordings of meetings stay on this computer.

mod locks;
mod policy;
mod usage;

use std::future::Future;

use sqlx::SqlitePool;

pub use locks::SessionAudioLocks;
pub use policy::{AudioRetentionPolicy, load_policy};
pub use usage::{StorageUsage, database_file, measure};

pub(crate) const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// The recordings of the app that deletes them.
pub trait Recordings: Send + Sync {
    /// Keeps others from changing the recording until it is dropped.
    type Guard: Send;

    fn lock(&self, session_id: &str) -> impl Future<Output = Self::Guard> + Send;

    /// Whether nothing records or transcribes it. Conservative: any uncertainty
    /// about capture or batch state keeps the audio.
    fn is_idle(&self, session_id: &str) -> impl Future<Output = bool> + Send;

    /// Deletes the files while the lock is held. Says whether there were any.
    fn delete(&self, session_id: &str) -> Result<bool, String>;

    fn deleting(&self, _session_id: &str) {}

    fn deleted(&self, _session_id: &str) {}
}

#[derive(Clone, Copy)]
enum Eligibility {
    Expired,
    Processed,
    LogicallyDeleted,
    /// Made before this time (Unix milliseconds), with its transcript saved.
    OlderThan(i64),
    /// Of a meeting marked as sensitive, from when it has its transcript.
    Sensitive {
        once_processed: bool,
    },
}

async fn is_eligible(
    pool: &SqlitePool,
    session_id: &str,
    eligibility: Eligibility,
) -> Result<bool, sqlx::Error> {
    match eligibility {
        Eligibility::Expired => policy::session_audio_is_expired(pool, session_id).await,
        Eligibility::Processed => anlg_db_app::session_audio_is_processed(pool, session_id).await,
        Eligibility::LogicallyDeleted => {
            anlg_db_app::session_audio_is_logically_deleted(pool, session_id).await
        }
        Eligibility::OlderThan(cutoff_ms) => {
            let candidate =
                anlg_db_app::get_session_audio_retention_candidate(pool, session_id).await?;
            Ok(candidate.is_some_and(|candidate| is_older(&candidate, cutoff_ms)))
        }
        Eligibility::Sensitive { once_processed } => {
            let sensitive: Option<bool> =
                sqlx::query_scalar("SELECT sensitive <> 0 FROM sessions WHERE id = ?")
                    .bind(session_id)
                    .fetch_optional(pool)
                    .await?;
            Ok(sensitive == Some(true)
                && (!once_processed
                    || anlg_db_app::session_audio_is_processed(pool, session_id).await?))
        }
    }
}

fn is_older(candidate: &anlg_db_app::SessionAudioRetentionCandidate, cutoff_ms: i64) -> bool {
    candidate.has_words && candidate.created_at_ms.is_some_and(|at| at < cutoff_ms)
}

async fn delete_local_audio(
    recordings: &impl Recordings,
    pool: &SqlitePool,
    session_id: &str,
    eligibility: Eligibility,
) -> Result<bool, String> {
    let _guard = recordings.lock(session_id).await;
    if !recordings.is_idle(session_id).await {
        return Ok(false);
    }
    let eligible = is_eligible(pool, session_id, eligibility).await;
    if !eligible.map_err(|error| error.to_string())? {
        return Ok(false);
    }
    recordings.deleting(session_id);
    let deleted = recordings.delete(session_id)?;
    anlg_db_app::mark_session_audio_absent(pool, session_id)
        .await
        .map_err(|error| error.to_string())?;
    if deleted {
        recordings.deleted(session_id);
    }
    Ok(deleted)
}

/// Deletes the audio that was deleted in the notes but is still on the disk,
/// then the one that is older than the person wants to keep.
pub async fn sweep(recordings: &impl Recordings, pool: &SqlitePool) -> Result<(), String> {
    let logically_deleted = anlg_db_app::list_logically_deleted_session_audio(pool)
        .await
        .map_err(|error| error.to_string())?;
    for session_id in logically_deleted {
        let deleted =
            delete_local_audio(recordings, pool, &session_id, Eligibility::LogicallyDeleted);
        if let Err(error) = deleted.await {
            tracing::warn!(%session_id, %error, "deleted_session_audio_cleanup_failed");
        }
    }

    let policy = load_policy(pool).await.map_err(|error| error.to_string())?;
    if policy == AudioRetentionPolicy::Forever {
        return Ok(());
    }

    let now_ms = chrono::Utc::now().timestamp_millis();
    let candidates = anlg_db_app::list_session_audio_retention_candidates(pool)
        .await
        .map_err(|error| error.to_string())?;
    for candidate in candidates {
        if !policy::retention_expired(&candidate, policy, now_ms) {
            continue;
        }
        let session_id = candidate.session_id;
        let deleted = delete_local_audio(recordings, pool, &session_id, Eligibility::Expired);
        if let Err(error) = deleted.await {
            tracing::warn!(%session_id, %error, "expired_session_audio_cleanup_failed");
        }
    }
    Ok(())
}

/// Deletes local audio right after processing when the retention policy is `none`.
pub async fn delete_processed(
    recordings: &impl Recordings,
    pool: &SqlitePool,
    session_id: &str,
) -> Result<bool, String> {
    let policy = load_policy(pool).await.map_err(|error| error.to_string())?;
    if policy != AudioRetentionPolicy::None {
        return Ok(false);
    }
    delete_local_audio(recordings, pool, session_id, Eligibility::Processed).await
}

/// Deletes the recording of a meeting marked as sensitive, which keeps none:
/// now, or only if it has its transcript.
pub async fn delete_sensitive(
    recordings: &impl Recordings,
    pool: &SqlitePool,
    session_id: &str,
    once_processed: bool,
) -> Result<bool, String> {
    let eligibility = Eligibility::Sensitive { once_processed };
    delete_local_audio(recordings, pool, session_id, eligibility).await
}

/// Deletes the recordings that the sensitive meetings still have and that have
/// their transcripts.
pub async fn sweep_sensitive(
    recordings: &impl Recordings,
    pool: &SqlitePool,
) -> Result<(), String> {
    let sensitive: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT session.id FROM sessions AS session
         JOIN session_attachments AS file ON file.session_id = session.id
         WHERE session.sensitive <> 0 AND file.deleted_at IS NULL",
    )
    .fetch_all(pool)
    .await
    .map_err(|error| error.to_string())?;
    for session_id in sensitive {
        if let Err(error) = delete_sensitive(recordings, pool, &session_id, true).await {
            tracing::warn!(%session_id, %error, "sensitive_session_audio_cleanup_failed");
        }
    }
    Ok(())
}

/// Deletes the recordings of notes older than `days` whose transcript is
/// saved, keeping the notes and transcripts; returns how many it deleted.
pub async fn delete_older_than(
    recordings: &impl Recordings,
    pool: &SqlitePool,
    days: u32,
) -> Result<u32, String> {
    let cutoff_ms = chrono::Utc::now().timestamp_millis() - i64::from(days) * DAY_MS;
    let candidates = anlg_db_app::list_session_audio_retention_candidates(pool)
        .await
        .map_err(|error| error.to_string())?;
    let mut count = 0;
    for candidate in candidates {
        if !is_older(&candidate, cutoff_ms) {
            continue;
        }
        let session_id = candidate.session_id;
        let eligibility = Eligibility::OlderThan(cutoff_ms);
        match delete_local_audio(recordings, pool, &session_id, eligibility).await {
            Ok(true) => count += 1,
            Ok(false) => {}
            Err(error) => {
                tracing::warn!(%session_id, %error, "old_session_audio_cleanup_failed");
            }
        }
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, sync::Mutex};

    use anlg_db_core::Db;

    use super::*;

    #[derive(Default)]
    struct Fake {
        locks: SessionAudioLocks,
        kept: Mutex<BTreeSet<String>>,
        busy: BTreeSet<String>,
    }

    impl Recordings for Fake {
        type Guard = tokio::sync::OwnedMutexGuard<()>;

        async fn lock(&self, session_id: &str) -> Self::Guard {
            self.locks.lock(session_id).await
        }

        async fn is_idle(&self, session_id: &str) -> bool {
            !self.busy.contains(session_id)
        }

        fn delete(&self, session_id: &str) -> Result<bool, String> {
            Ok(self.kept.lock().unwrap().remove(session_id))
        }
    }

    impl Fake {
        fn with(sessions: &[&str]) -> Self {
            let kept = sessions.iter().map(|id| (*id).to_owned()).collect();
            Self {
                kept: Mutex::new(kept),
                ..Self::default()
            }
        }

        fn kept(&self) -> Vec<String> {
            self.kept.lock().unwrap().iter().cloned().collect()
        }
    }

    async fn database() -> Db {
        let db = Db::connect_memory_plain().await.unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        db
    }

    async fn run(db: &Db, sql: &'static str, values: &[&str]) {
        let mut query = sqlx::query(sql);
        for value in values {
            query = query.bind(value.to_string());
        }
        query.execute(db.pool()).await.unwrap();
    }

    async fn add(db: &Db, id: &str, days: i64, words: &str) {
        let at = chrono::Utc::now() - chrono::Duration::days(days);
        run(
            db,
            "INSERT INTO sessions (id, workspace_id, owner_user_id, created_at)
             VALUES (?, 'w', 'o', ?)",
            &[id, &at.to_rfc3339()],
        )
        .await;
        run(
            db,
            "INSERT INTO transcripts (id, session_id, words_json) VALUES ('t-' || ?, ?, ?)",
            &[id, id, words],
        )
        .await;
        run(
            db,
            "INSERT INTO session_attachments (id, session_id, source_type, source_id, metadata_json)
             VALUES ('session-audio:' || ?, ?, 'session_audio', 'primary',
                     '{\"transcript_status\":\"complete\"}')",
            &[id, id],
        )
        .await;
    }

    async fn keep(db: &Db, policy: &str) {
        run(
            db,
            "INSERT INTO app_settings (id, value_json) VALUES ('audio_retention', ?)
             ON CONFLICT(id) DO UPDATE SET value_json = excluded.value_json",
            &[&format!("\"{policy}\"")],
        )
        .await;
    }

    const WORDS: &str = r#"[{"text":"hi"}]"#;
    const ALL: &[&str] = &["empty", "held", "new", "old", "processing"];

    async fn meetings() -> Db {
        let db = database().await;
        add(&db, "empty", 40, "[]").await;
        add(&db, "held", 40, WORDS).await;
        add(&db, "new", 0, WORDS).await;
        add(&db, "old", 40, WORDS).await;
        add(&db, "processing", 40, WORDS).await;
        run(
            &db,
            "UPDATE session_attachments SET metadata_json = '{\"transcript_status\":\"processing\"}'
             WHERE session_id = ?",
            &["processing"],
        )
        .await;
        db
    }

    fn recordings() -> Fake {
        Fake {
            busy: BTreeSet::from(["held".to_owned()]),
            ..Fake::with(ALL)
        }
    }

    #[tokio::test]
    async fn a_sweep_deletes_only_what_is_old_and_not_in_use() {
        let db = meetings().await;
        let files = recordings();
        for policy in ["forever", "made up"] {
            keep(&db, policy).await;
            sweep(&files, db.pool()).await.unwrap();
            assert_eq!(files.kept(), ALL);
        }
        keep(&db, "oneMonth").await;
        sweep(&files, db.pool()).await.unwrap();
        assert_eq!(files.kept(), ["held", "new", "processing"]);
    }

    #[tokio::test]
    async fn without_retention_only_what_has_words_goes() {
        let db = meetings().await;
        let files = recordings();
        assert!(!delete_processed(&files, db.pool(), "new").await.unwrap());
        keep(&db, "none").await;
        assert!(delete_processed(&files, db.pool(), "new").await.unwrap());
        for session in ["empty", "held", "processing"] {
            assert!(!delete_processed(&files, db.pool(), session).await.unwrap());
        }
        sweep(&files, db.pool()).await.unwrap();
        assert_eq!(files.kept(), ["empty", "held", "processing"]);
    }

    #[tokio::test]
    async fn a_sensitive_meeting_keeps_no_recording() {
        let db = meetings().await;
        let files = recordings();
        for session in ["held", "new", "empty"] {
            let mark = "UPDATE sessions SET sensitive = 1 WHERE id = ?";
            run(&db, mark, &[session]).await;
        }
        keep(&db, "forever").await;
        sweep_sensitive(&files, db.pool()).await.unwrap();
        assert_eq!(files.kept(), ["empty", "held", "old", "processing"]);
        for session in ["empty", "held", "old"] {
            let deleted = delete_sensitive(&files, db.pool(), session, false).await;
            assert_eq!(deleted.unwrap(), session == "empty");
        }
    }

    #[tokio::test]
    async fn the_deleted_recordings_go_whatever_is_kept_but_not_the_ones_in_the_trash() {
        let db = meetings().await;
        let files = recordings();
        for session in ["new", "old"] {
            run(
                &db,
                "UPDATE session_attachments SET deleted_at = '2026-01-01' WHERE session_id = ?",
                &[session],
            )
            .await;
        }
        run(
            &db,
            "UPDATE sessions SET deleted_at = '2026-01-01', trashed_at = '2026-01-01' WHERE id = ?",
            &["old"],
        )
        .await;
        sweep(&files, db.pool()).await.unwrap();
        assert_eq!(files.kept(), ["empty", "held", "old", "processing"]);
    }

    #[tokio::test]
    async fn the_old_ones_the_person_deletes_have_their_text() {
        let db = meetings().await;
        let files = recordings();
        assert_eq!(delete_older_than(&files, db.pool(), 90).await.unwrap(), 0);
        assert_eq!(delete_older_than(&files, db.pool(), 30).await.unwrap(), 1);
        assert_eq!(files.kept(), ["empty", "held", "new", "processing"]);
    }
}
