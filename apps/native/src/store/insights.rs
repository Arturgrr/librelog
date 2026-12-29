use anlg_db_core::Db;
use chrono::Utc;
use sqlx::Row as _;

use super::dictations::kept_since;
use crate::insights::{Conversation, Spoken, count_words};

/// The transcripts that have words.
pub async fn load_conversations(db: &Db) -> anyhow::Result<Vec<Conversation>> {
    let rows = sqlx::query(
        "SELECT
           transcript.session_id,
           CAST(transcript.started_at_ms AS INTEGER) AS started_at_ms,
           transcript.created_at,
           CAST(MAX(CASE
             WHEN word.type = 'object'
               AND json_type(word.value, '$.end_ms') IN ('integer', 'real')
             THEN MAX(0, json_extract(word.value, '$.end_ms'))
             ELSE 0
           END) AS REAL) AS duration_ms
         FROM transcripts AS transcript
         JOIN sessions AS session ON session.id = transcript.session_id
         JOIN json_each(CASE
           WHEN json_valid(transcript.words_json) THEN
             CASE WHEN json_type(transcript.words_json) = 'array'
               THEN transcript.words_json ELSE '[]' END
           ELSE '[]'
         END) AS word
         WHERE session.deleted_at IS NULL
           AND transcript.deleted_at IS NULL
           AND CASE WHEN word.type = 'object'
             THEN LENGTH(TRIM(COALESCE(json_extract(word.value, '$.text'), ''))) > 0
             ELSE 0 END
         GROUP BY transcript.id",
    )
    .fetch_all(db.pool())
    .await?;
    rows.iter()
        .map(|row| {
            Ok(Conversation {
                meeting: row.try_get("session_id")?,
                started_at_ms: row.try_get::<Option<i64>, _>("started_at_ms")?.unwrap_or(0),
                created_at: row.try_get("created_at")?,
                duration_ms: row.try_get("duration_ms")?,
            })
        })
        .collect()
}

/// What the history of dictations has, and for how long it keeps it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpokenHistory {
    pub rows: Vec<Spoken>,
    /// `off`, `day`, `week`, `month` or `forever`.
    pub kept_for: String,
}

pub async fn load_spoken(db: &Db) -> anyhow::Result<SpokenHistory> {
    let (kept_for, since) = kept_since(db, Utc::now()).await?;
    let rows = sqlx::query(
        "SELECT created_at, CAST(duration_ms AS REAL) AS duration_ms,
           COALESCE(target_app_name, '') AS app, COALESCE(target_app_id, '') AS app_id,
           CASE WHEN TRIM(final_text) <> '' THEN final_text ELSE raw_text END AS text
         FROM dictation_history
         WHERE created_at >= ?",
    )
    .bind(since.unwrap_or_default())
    .fetch_all(db.pool())
    .await?;
    let read = move || {
        rows.iter()
            .map(|row| {
                Ok(Spoken {
                    created_at: row.try_get("created_at")?,
                    duration_ms: row.try_get::<Option<f64>, _>("duration_ms")?.unwrap_or(0.),
                    app: row.try_get("app")?,
                    app_id: row.try_get("app_id")?,
                    words: count_words(row.try_get("text")?),
                })
            })
            .collect::<anyhow::Result<_>>()
    };
    let rows = tokio::task::spawn_blocking(read).await??;
    Ok(SpokenHistory { rows, kept_for })
}

#[cfg(test)]
mod tests {
    use chrono::{Duration, SecondsFormat};

    use super::*;
    use crate::store::{Store, create_note, set_setting, trash_note};

    #[test]
    fn only_words_make_a_conversation() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        store.block_on(|db| async move {
            let mut notes = Vec::new();
            for (at, words) in [
                r#"[{"text":"hi","start_ms":0,"end_ms":900},{"text":"you","end_ms":1500}]"#,
                r#"[{"text":" ","end_ms":900}]"#,
                "broken",
                r#"[{"text":"hi","end_ms":900}]"#,
            ]
            .into_iter()
            .enumerate()
            {
                let note = create_note(&db, "").await.unwrap();
                sqlx::query(
                    "INSERT INTO transcripts (id, session_id, words_json, started_at_ms)
                     VALUES (?, ?, ?, 5)",
                )
                .bind(at.to_string())
                .bind(&note)
                .bind(words)
                .execute(db.pool())
                .await
                .unwrap();
                notes.push(note);
            }
            trash_note(&db, &notes[3]).await.unwrap();
            let found = load_conversations(&db).await.unwrap();
            assert_eq!(found.len(), 1);
            assert_eq!(found[0].meeting, notes[0]);
            assert_eq!((found[0].started_at_ms, found[0].duration_ms), (5, 1500.));
        });
    }

    #[test]
    fn what_the_history_no_longer_keeps_does_not_count() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        store.block_on(|db| async move {
            for (days, raw, last) in [(0, "one two", " "), (3, "one", "one two three")] {
                let at = Utc::now() - Duration::days(days);
                sqlx::query(
                    "INSERT INTO dictation_history
                       (id, created_at, duration_ms, raw_text, final_text, inserted)
                     VALUES (?, ?, 60000, ?, ?, 1)",
                )
                .bind(days.to_string())
                .bind(at.to_rfc3339_opts(SecondsFormat::Millis, true))
                .bind(raw)
                .bind(last)
                .execute(db.pool())
                .await
                .unwrap();
            }
            let words = |it: &SpokenHistory| it.rows.iter().map(|row| row.words).sum::<usize>();
            let all = load_spoken(&db).await.unwrap();
            assert_eq!((all.kept_for.as_str(), words(&all)), ("week", 5));
            set_setting(&db, "dictation_history_retention", "day".into())
                .await
                .unwrap();
            let today = load_spoken(&db).await.unwrap();
            assert_eq!((today.kept_for.as_str(), words(&today)), ("day", 2));
        });
    }
}
