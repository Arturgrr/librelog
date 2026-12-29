//! The meetings of a time, as digests and the knowledge base read them.

use anlg_db_core::Db;
use serde_json::Value;

use super::read_note;

/// How many are read at once.
pub const MOST_MEETINGS: usize = 40;

/// A word and when it was said, from the start of its transcript.
pub type Word = (String, Option<i64>);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recorded {
    pub started_at: i64,
    pub memo: String,
    pub words: Vec<Word>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeetingReading {
    pub id: String,
    pub title: String,
    pub created_at: String,
    pub people: Vec<String>,
    pub summaries: Vec<String>,
    pub notes: String,
    pub transcripts: Vec<Recorded>,
}

/// The meetings since `since`, the oldest first. What is read here goes on its
/// own to a model that may be elsewhere, so sensitive and locked notes stay out.
pub async fn meetings_since(db: &Db, since: &str) -> anyhow::Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT id FROM sessions
         WHERE deleted_at IS NULL AND COALESCE(sensitive, 0) = 0 AND COALESCE(locked, 0) = 0
           AND COALESCE(NULLIF(started_at, ''), created_at) >= ?
         ORDER BY COALESCE(NULLIF(started_at, ''), created_at), id LIMIT ?",
    )
    .bind(since)
    .bind(MOST_MEETINGS as i64)
    .fetch_all(db.pool())
    .await?)
}

pub async fn read_meeting(db: &Db, note: &str) -> anyhow::Result<Option<MeetingReading>> {
    let Some(read) = read_note(db, note).await? else {
        return Ok(None);
    };
    let transcripts = anlg_db_app::list_session_transcripts(db.pool(), note).await?;
    let mut summaries = read.summaries;
    summaries.sort_by_key(|it| it.order);
    Ok(Some(MeetingReading {
        id: read.id,
        title: read.title,
        created_at: read.created_at,
        people: read
            .people
            .iter()
            .map(|person| {
                let job = person.job_title.trim();
                let organization = person.organization_name.trim();
                let mut line = person.display_name.trim().to_owned();
                if !job.is_empty() {
                    line += &format!(" ({job})");
                }
                if !organization.is_empty() {
                    line += &format!(" at {organization}");
                }
                line
            })
            .collect(),
        summaries: summaries.into_iter().map(|it| it.markdown).collect(),
        notes: read.markdown,
        transcripts: transcripts
            .into_iter()
            .map(|row| Recorded {
                started_at: row.started_at_ms,
                memo: row.memo,
                words: words(&row.words_json),
            })
            .collect(),
    }))
}

fn words(json: &str) -> Vec<Word> {
    let words: Vec<Value> = serde_json::from_str(json).unwrap_or_default();
    words
        .iter()
        .filter_map(|word| {
            let start = word["start_ms"].as_f64().map(|at| at.round() as i64);
            Some((word["text"].as_str()?.to_owned(), start))
        })
        .collect()
}
