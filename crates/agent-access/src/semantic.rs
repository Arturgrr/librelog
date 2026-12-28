//! Search by meaning: meeting passages (notes, summaries and transcript
//! windows) with vectors from a local sentence-embedding model, ranked by
//! cosine similarity against the query's vector. Callers compute vectors;
//! this module chunks, stores and ranks.

use std::collections::{HashMap, HashSet};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use specta::Type;
use sqlx::{QueryBuilder, Row, Sqlite, SqlitePool};

use crate::search::MeetingFilters;
use crate::transcript_render::transcript_turns;
use crate::{Error, MeetingExport, MeetingListItem, Result};

/// The meetings that are indexed and found. Sensitive and deleted meetings
/// never are; a narrower rule only needs to change this.
const ELIGIBLE: &str = "s.deleted_at IS NULL AND s.sensitive = 0";
/// A meeting still recording changes every few seconds; it is indexed once
/// the capture ends.
const SETTLED: &str =
    "NOT EXISTS (SELECT 1 FROM app_settings WHERE id = 'capture_lifecycle_pending:' || s.id)";
const GENERATION: &str = "COALESCE((SELECT d.generation FROM search_index_dirty AS d
     WHERE d.entity_type = 'session' AND d.entity_id = s.id), 0)";

/// About 300 tokens: well inside the model's window, and short enough that
/// one passage is about one thing.
const CHUNK_CHARS: usize = 1200;
const TRANSCRIPT_WINDOW_MS: i64 = 120_000;
const DEFAULT_LIMIT: u32 = 10;
const MAX_LIMIT: u32 = 50;
const PASSAGES_PER_MEETING: usize = 3;
const EXCERPT_CHARS: usize = 320;
/// Below this cosine similarity a passage is about something else; the
/// multilingual E5 models rate unrelated text around 0.7.
const MIN_SCORE: f32 = 0.78;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticChunk {
    /// `note`, `summary` or `transcript`.
    pub source: &'static str,
    pub source_id: String,
    /// Where a transcript passage starts on the meeting's transcript timeline.
    pub start_ms: Option<i64>,
    pub text: String,
}

/// Splits a meeting into the passages that get a vector each.
pub fn chunk_meeting(export: &MeetingExport) -> Vec<SemanticChunk> {
    let documents = export.meeting.note.iter().map(|note| ("note", note)).chain(
        export
            .meeting
            .summaries
            .iter()
            .map(|summary| ("summary", summary)),
    );
    let mut chunks = Vec::new();
    for (source, document) in documents {
        chunks.extend(
            split_text(&document.markdown)
                .into_iter()
                .map(|text| SemanticChunk {
                    source,
                    source_id: document.id.clone(),
                    start_ms: None,
                    text,
                }),
        );
    }
    chunks.extend(chunk_transcript(export));
    chunks
}

fn split_text(markdown: &str) -> Vec<String> {
    let mut units = Vec::new();
    for paragraph in markdown
        .split("\n\n")
        .map(str::trim)
        .filter(|paragraph| !paragraph.is_empty())
    {
        units.extend(pack(
            paragraph
                .split_whitespace()
                .map(|word| (0, word.to_string())),
            " ",
            CHUNK_CHARS,
            None,
        ));
    }
    pack(units, "\n\n", CHUNK_CHARS, None)
        .into_iter()
        .map(|(_, text)| text)
        .collect()
}

/// Speaker turns in windows of up to two minutes, each starting at its
/// first words; a turn too long for one window is split between its words.
fn chunk_transcript(export: &MeetingExport) -> Vec<SemanticChunk> {
    let base = export
        .transcripts
        .iter()
        .map(|transcript| transcript.started_at_ms)
        .min()
        .unwrap_or(0);
    let mut lines = Vec::new();
    for turn in transcript_turns(export) {
        let prefix = turn
            .speaker
            .as_deref()
            .map(|speaker| format!("{speaker}: "))
            .unwrap_or_default();
        let limit = CHUNK_CHARS.saturating_sub(chars(&prefix)).max(1);
        let pieces = if turn.words.is_empty() {
            pack(
                turn.text
                    .split_whitespace()
                    .map(|word| (turn.start_ms, word.to_string())),
                " ",
                limit,
                None,
            )
        } else {
            pack(
                turn.words
                    .iter()
                    .map(|(text, start, _)| (*start, text.trim().to_string()))
                    .filter(|(_, text)| !text.is_empty()),
                " ",
                limit,
                Some(TRANSCRIPT_WINDOW_MS),
            )
        };
        lines.extend(
            pieces
                .into_iter()
                .map(|(start, text)| ((start - base).max(0), format!("{prefix}{text}"))),
        );
    }
    pack(lines, "\n", CHUNK_CHARS, Some(TRANSCRIPT_WINDOW_MS))
        .into_iter()
        .map(|(start, text)| SemanticChunk {
            source: "transcript",
            source_id: String::new(),
            start_ms: Some(start),
            text,
        })
        .collect()
}

/// Joins consecutive parts while they fit in `limit` characters and, given
/// a `window`, start within it of the first part.
fn pack(
    parts: impl IntoIterator<Item = (i64, String)>,
    separator: &str,
    limit: usize,
    window: Option<i64>,
) -> Vec<(i64, String)> {
    let mut packed: Vec<(i64, String)> = Vec::new();
    for (start, part) in parts {
        match packed.last_mut() {
            Some((first, text))
                if chars(text) + chars(separator) + chars(&part) <= limit
                    && window.is_none_or(|window| start - *first < window) =>
            {
                text.push_str(separator);
                text.push_str(&part);
            }
            _ => packed.push((start, part)),
        }
    }
    packed
}

fn chars(text: &str) -> usize {
    text.chars().count()
}

/// The text a passage's vector is computed from: the title tells the model
/// what the meeting was about.
fn passage_input(title: &str, chunk: &SemanticChunk) -> String {
    let title = title.trim();
    if title.is_empty() {
        chunk.text.clone()
    } else {
        format!("{title}\n{}", chunk.text)
    }
}

fn content_hash(input: &str) -> String {
    Sha256::digest(input.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// One signed byte per dimension of a unit vector.
fn quantize(vector: &[f32]) -> Vec<u8> {
    vector
        .iter()
        .map(|value| (value * 127.0).round().clamp(-127.0, 127.0) as i8 as u8)
        .collect()
}

fn cosine(query: &[f32], stored: &[u8]) -> f32 {
    if query.len() != stored.len() {
        return 0.0;
    }
    let mut dot = 0f32;
    let mut stored_norm = 0f32;
    let mut query_norm = 0f32;
    for (&q, &s) in query.iter().zip(stored) {
        let s = s as i8 as f32;
        dot += q * s;
        stored_norm += s * s;
        query_norm += q * q;
    }
    let norm = stored_norm.sqrt() * query_norm.sqrt();
    if norm == 0.0 { 0.0 } else { dot / norm }
}

fn database(action: &'static str) -> impl FnOnce(sqlx::Error) -> Error {
    move |source| Error::Database { action, source }
}

/// The meeting's passages, with the vectors of passages it already had.
pub struct SemanticIndexJob {
    session_id: String,
    generation: i64,
    chunks: Vec<PreparedChunk>,
}

struct PreparedChunk {
    chunk: SemanticChunk,
    input: String,
    hash: String,
    vector: Option<Vec<u8>>,
}

impl SemanticIndexJob {
    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    /// Passages that need a vector; `fill` takes theirs in this order.
    pub fn pending_passages(&self) -> Vec<String> {
        self.chunks
            .iter()
            .filter(|chunk| chunk.vector.is_none())
            .map(|chunk| chunk.input.clone())
            .collect()
    }

    pub fn fill(&mut self, vectors: Vec<Vec<f32>>) -> Result<()> {
        let mut vectors = vectors.into_iter();
        for chunk in self
            .chunks
            .iter_mut()
            .filter(|chunk| chunk.vector.is_none())
        {
            let vector = vectors
                .next()
                .ok_or_else(|| Error::Invalid("fewer vectors than passages".into()))?;
            chunk.vector = Some(quantize(&vector));
        }
        if vectors.next().is_some() {
            return Err(Error::Invalid("more vectors than passages".into()));
        }
        Ok(())
    }
}

/// Drops the vectors of meetings that are gone, deleted or sensitive, or
/// that another model made, and returns the meetings whose content changed
/// since they were indexed, newest first.
pub async fn semantic_index_backlog(pool: &SqlitePool, model: &str) -> Result<Vec<String>> {
    for table in ["semantic_chunks", "semantic_index_state"] {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE model <> ?
             OR session_id NOT IN (SELECT s.id FROM sessions AS s WHERE {ELIGIBLE})"
        )))
        .bind(model)
        .execute(pool)
        .await
        .map_err(database("drop stale meeting vectors"))?;
    }
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT s.id FROM sessions AS s
         LEFT JOIN semantic_index_state AS st ON st.session_id = s.id
         WHERE {ELIGIBLE} AND {SETTLED}
           AND (st.session_id IS NULL OR st.generation <> {GENERATION})
         ORDER BY COALESCE(NULLIF(s.started_at, ''), s.created_at) DESC, s.id"
    )))
    .fetch_all(pool)
    .await
    .map_err(database("list meetings to index"))
}

/// `None` when the meeting is gone or may not be indexed.
pub async fn prepare_semantic_index(
    pool: &SqlitePool,
    model: &str,
    session_id: &str,
) -> Result<Option<SemanticIndexJob>> {
    // Read before the content, so a change made meanwhile is indexed again.
    let generation: Option<i64> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT {GENERATION} FROM sessions AS s WHERE s.id = ? AND {ELIGIBLE}"
    )))
    .bind(session_id)
    .fetch_optional(pool)
    .await
    .map_err(database("read meeting generation"))?;
    let Some(generation) = generation else {
        return Ok(None);
    };
    let export = match crate::get_meeting_export(pool, session_id.to_string()).await {
        Ok(export) => export,
        Err(Error::NotFound(_)) => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut existing: HashMap<String, Vec<u8>> = sqlx::query_as::<_, (String, Vec<u8>)>(
        "SELECT content_hash, vector FROM semantic_chunks WHERE session_id = ? AND model = ?",
    )
    .bind(session_id)
    .bind(model)
    .fetch_all(pool)
    .await
    .map_err(database("read meeting vectors"))?
    .into_iter()
    .collect();
    let chunks = chunk_meeting(&export)
        .into_iter()
        .map(|chunk| {
            let input = passage_input(&export.meeting.title, &chunk);
            let hash = content_hash(&input);
            PreparedChunk {
                vector: existing.get(&hash).cloned(),
                chunk,
                input,
                hash,
            }
        })
        .collect();
    existing.clear();
    Ok(Some(SemanticIndexJob {
        session_id: session_id.to_string(),
        generation,
        chunks,
    }))
}

/// Replaces the meeting's vectors. Returns false, keeping none, when the
/// meeting became sensitive or was deleted meanwhile.
pub async fn commit_semantic_index(
    pool: &SqlitePool,
    model: &str,
    job: SemanticIndexJob,
) -> Result<bool> {
    if job.chunks.iter().any(|chunk| chunk.vector.is_none()) {
        return Err(Error::Invalid("a passage has no vector".into()));
    }
    let mut tx = pool.begin().await.map_err(database("index meeting"))?;
    for table in ["semantic_chunks", "semantic_index_state"] {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE session_id = ?"
        )))
        .bind(&job.session_id)
        .execute(&mut *tx)
        .await
        .map_err(database("index meeting"))?;
    }
    let eligible: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT EXISTS(SELECT 1 FROM sessions AS s WHERE s.id = ? AND {ELIGIBLE})"
    )))
    .bind(&job.session_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(database("index meeting"))?;
    if eligible {
        for chunk in &job.chunks {
            sqlx::query(
                "INSERT INTO semantic_chunks
                   (session_id, source, source_id, start_ms, text, content_hash, model, vector)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(&job.session_id)
            .bind(chunk.chunk.source)
            .bind(&chunk.chunk.source_id)
            .bind(chunk.chunk.start_ms)
            .bind(&chunk.chunk.text)
            .bind(&chunk.hash)
            .bind(model)
            .bind(chunk.vector.as_deref())
            .execute(&mut *tx)
            .await
            .map_err(database("index meeting"))?;
        }
        sqlx::query(
            "INSERT INTO semantic_index_state (session_id, model, generation) VALUES (?, ?, ?)",
        )
        .bind(&job.session_id)
        .bind(model)
        .bind(job.generation)
        .execute(&mut *tx)
        .await
        .map_err(database("index meeting"))?;
    }
    tx.commit().await.map_err(database("index meeting"))?;
    Ok(eligible)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct SemanticIndexStatus {
    /// Meetings whose current content has vectors.
    pub indexed_meetings: u32,
    /// Meetings search by meaning can find once indexed.
    pub total_meetings: u32,
}

/// Whether the user turned on "Search by meaning"; it is off by default.
pub async fn semantic_search_enabled(pool: &SqlitePool) -> Result<bool> {
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM app_settings WHERE id = 'semantic_search' AND value_json = 'true')",
    )
    .fetch_one(pool)
    .await
    .map_err(database("read the search by meaning setting"))
}

pub async fn semantic_index_status(pool: &SqlitePool, model: &str) -> Result<SemanticIndexStatus> {
    let (indexed, total): (i64, i64) = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT
           COALESCE(SUM(st.model = ? AND st.generation = {GENERATION}), 0),
           COUNT(*)
         FROM sessions AS s
         LEFT JOIN semantic_index_state AS st ON st.session_id = s.id
         WHERE {ELIGIBLE}"
    )))
    .bind(model)
    .fetch_one(pool)
    .await
    .map_err(database("read search index status"))?;
    Ok(SemanticIndexStatus {
        indexed_meetings: indexed as u32,
        total_meetings: total as u32,
    })
}

pub async fn clear_semantic_index(pool: &SqlitePool) -> Result<()> {
    for table in ["semantic_chunks", "semantic_index_state"] {
        sqlx::query(sqlx::AssertSqlSafe(format!("DELETE FROM {table}")))
            .execute(pool)
            .await
            .map_err(database("clear search index"))?;
    }
    Ok(())
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct SemanticSearchInput {
    #[schemars(
        description = "What to look for, in any words or language: meetings are found by meaning, not by exact words"
    )]
    pub query: String,
    #[schemars(
        description = "Earliest meeting date, YYYY-MM-DD or an RFC 3339 time; dates are compared in UTC"
    )]
    #[serde(default)]
    pub from: Option<String>,
    #[schemars(
        description = "Latest meeting date, YYYY-MM-DD (the whole day is included) or an RFC 3339 time"
    )]
    #[serde(default)]
    pub to: Option<String>,
    #[schemars(description = "Folder path from list_folders; includes its subfolders")]
    #[serde(default)]
    pub folder_path: Option<String>,
    #[schemars(description = "Maximum meetings; defaults to 10 and is capped at 50")]
    #[schemars(range(min = 1, max = 50))]
    #[serde(default)]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct SemanticPassage {
    /// `note`, `summary` or `transcript`.
    pub source: String,
    /// Where a transcript passage starts, in milliseconds from the start of
    /// the meeting's transcript.
    pub start_ms: Option<i64>,
    pub excerpt: String,
    /// Cosine similarity to the query, from -1 to 1.
    pub score: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct SemanticSearchResult {
    #[serde(flatten)]
    pub meeting: MeetingListItem,
    /// The best passage's score.
    pub score: f32,
    /// The meeting's closest passages, best first.
    pub passages: Vec<SemanticPassage>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct SemanticSearchPage {
    pub meetings: Vec<SemanticSearchResult>,
    /// How much of the library the search covered: meetings indexed since
    /// their last change are found, others not yet.
    pub index: SemanticIndexStatus,
}

/// Meetings with passages closest to `query_vector`, a unit vector of the
/// query from `model`, best first.
pub async fn semantic_search(
    pool: &SqlitePool,
    model: &str,
    query_vector: &[f32],
    input: &SemanticSearchInput,
) -> Result<Vec<SemanticSearchResult>> {
    if input.query.trim().is_empty() {
        return Err(Error::Invalid("query must not be empty".into()));
    }
    let limit = input.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT) as usize;
    let filters = MeetingFilters::parse(
        input.from.as_deref(),
        input.to.as_deref(),
        input.folder_path.as_deref(),
    )?
    .with_extra_folders(pool)
    .await?;

    let mut query = QueryBuilder::<Sqlite>::new(
        "SELECT c.id, c.session_id, c.vector FROM semantic_chunks AS c
         JOIN sessions AS s ON s.id = c.session_id WHERE c.model = ",
    );
    query.push_bind(model);
    query.push(" AND ");
    query.push(ELIGIBLE);
    filters.push(&mut query);
    let rows = query
        .build()
        .fetch_all(pool)
        .await
        .map_err(database("search by meaning"))?;

    let mut by_meeting: HashMap<String, Vec<(f32, i64)>> = HashMap::new();
    for row in rows {
        let vector: Vec<u8> = row.get("vector");
        let score = cosine(query_vector, &vector);
        if score < MIN_SCORE {
            continue;
        }
        by_meeting
            .entry(row.get("session_id"))
            .or_default()
            .push((score, row.get("id")));
    }
    let mut ranked = by_meeting
        .into_iter()
        .map(|(session_id, mut hits)| {
            hits.sort_by(|a, b| b.0.total_cmp(&a.0));
            hits.truncate(PASSAGES_PER_MEETING);
            (session_id, hits)
        })
        .collect::<Vec<_>>();
    ranked.sort_by(|a, b| b.1[0].0.total_cmp(&a.1[0].0).then_with(|| a.0.cmp(&b.0)));
    ranked.truncate(limit);
    if ranked.is_empty() {
        return Ok(Vec::new());
    }

    let chunk_ids = ranked
        .iter()
        .flat_map(|(_, hits)| hits.iter().map(|(_, id)| *id))
        .collect::<Vec<_>>();
    let mut chunks = QueryBuilder::<Sqlite>::new(
        "SELECT id, source, start_ms, text FROM semantic_chunks WHERE id IN (",
    );
    let mut separated = chunks.separated(", ");
    for id in &chunk_ids {
        separated.push_bind(*id);
    }
    chunks.push(")");
    let chunks: HashMap<i64, (String, Option<i64>, String)> = chunks
        .build()
        .fetch_all(pool)
        .await
        .map_err(database("search by meaning"))?
        .into_iter()
        .map(|row| {
            (
                row.get("id"),
                (row.get("source"), row.get("start_ms"), row.get("text")),
            )
        })
        .collect();

    let session_ids = ranked
        .iter()
        .map(|(id, _)| id.clone())
        .collect::<HashSet<_>>();
    let mut sessions = QueryBuilder::<Sqlite>::new(
        "SELECT s.id, s.title, s.kind, s.status, s.created_at, s.updated_at, s.started_at,
                s.ended_at, s.series_id, s.folder_path
         FROM sessions AS s WHERE s.id IN (",
    );
    let mut separated = sessions.separated(", ");
    for id in &session_ids {
        separated.push_bind(id.clone());
    }
    sessions.push(")");
    let sessions: HashMap<String, MeetingListItem> = sessions
        .build_query_as::<anlg_db_app::SessionListItem>()
        .fetch_all(pool)
        .await
        .map_err(database("search by meaning"))?
        .into_iter()
        .map(|session| (session.id.clone(), MeetingListItem::from(session)))
        .collect();

    Ok(ranked
        .into_iter()
        .filter_map(|(session_id, hits)| {
            let meeting = sessions.get(&session_id)?.clone();
            let passages = hits
                .iter()
                .filter_map(|(score, id)| {
                    let (source, start_ms, text) = chunks.get(id)?;
                    Some(SemanticPassage {
                        source: source.clone(),
                        start_ms: *start_ms,
                        excerpt: excerpt(text),
                        score: *score,
                    })
                })
                .collect::<Vec<_>>();
            Some(SemanticSearchResult {
                meeting,
                score: hits[0].0,
                passages,
            })
        })
        .collect())
}

fn excerpt(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if chars(&text) <= EXCERPT_CHARS {
        return text;
    }
    let mut cut = text.chars().take(EXCERPT_CHARS).collect::<String>();
    if let Some(space) = cut.rfind(' ') {
        cut.truncate(space);
    }
    format!("{cut}…")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Document, Meeting, Transcript};

    async fn test_db() -> anlg_db_core::Db {
        let db = anlg_db_core::Db::connect_memory_plain().await.unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        db
    }

    const MODEL: &str = "test-model";
    const TOPICS: [&str; 4] = ["budget", "hiring", "launch", "vacation"];

    /// One dimension per topic word, so a passage's vector says which
    /// topics it mentions.
    fn embed(text: &str) -> Vec<f32> {
        let text = text.to_lowercase();
        let mut vector = TOPICS
            .iter()
            .map(|topic| text.matches(topic).count() as f32)
            .collect::<Vec<_>>();
        vector.push(0.1);
        text_normalize(&mut vector);
        vector
    }

    fn text_normalize(vector: &mut [f32]) {
        let norm = vector.iter().map(|v| v * v).sum::<f32>().sqrt();
        vector.iter_mut().for_each(|v| *v /= norm);
    }

    async fn index_all(pool: &SqlitePool) -> Vec<String> {
        let backlog = semantic_index_backlog(pool, MODEL).await.unwrap();
        for id in &backlog {
            let Some(mut job) = prepare_semantic_index(pool, MODEL, id).await.unwrap() else {
                continue;
            };
            let vectors = job
                .pending_passages()
                .iter()
                .map(|passage| embed(passage))
                .collect();
            job.fill(vectors).unwrap();
            commit_semantic_index(pool, MODEL, job).await.unwrap();
        }
        backlog
    }

    async fn insert_meeting(pool: &SqlitePool, id: &str, note: &str) {
        sqlx::query("INSERT INTO sessions (id, title) VALUES (?, ?)")
            .bind(id)
            .bind(format!("Meeting {id}"))
            .execute(pool)
            .await
            .unwrap();
        set_note(pool, id, note).await;
    }

    async fn set_note(pool: &SqlitePool, id: &str, note: &str) {
        sqlx::query(
            "INSERT INTO session_documents (id, session_id, kind, body, body_format)
             VALUES (?, ?, 'note', ?, 'markdown')
             ON CONFLICT(id) DO UPDATE SET body = excluded.body",
        )
        .bind(format!("{id}-note"))
        .bind(id)
        .bind(note)
        .execute(pool)
        .await
        .unwrap();
    }

    async fn search(pool: &SqlitePool, query: &str) -> Vec<String> {
        semantic_search(
            pool,
            MODEL,
            &embed(query),
            &SemanticSearchInput {
                query: query.to_string(),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .into_iter()
        .map(|result| result.meeting.id)
        .collect()
    }

    fn export(transcripts: Vec<Transcript>, note: &str) -> MeetingExport {
        MeetingExport {
            meeting: Meeting {
                id: "m".into(),
                title: "Weekly".into(),
                kind: String::new(),
                status: String::new(),
                created_at: String::new(),
                updated_at: String::new(),
                started_at: String::new(),
                ended_at: String::new(),
                timezone: String::new(),
                language: String::new(),
                series_id: String::new(),
                folder_path: None,
                note: Some(Document {
                    id: "note-1".into(),
                    kind: "note".into(),
                    template_id: String::new(),
                    title: String::new(),
                    markdown: note.into(),
                    sort_order: 0,
                    created_at: String::new(),
                    updated_at: String::new(),
                }),
                summaries: Vec::new(),
                participants: Vec::new(),
                action_items: Vec::new(),
                chapters: Vec::new(),
                highlights: Vec::new(),
                tags: Vec::new(),
            },
            transcripts,
            speakers: Vec::new(),
            speaker_context: None,
        }
    }

    fn transcript(started_at_ms: i64, words: &[(&str, i64)]) -> Transcript {
        Transcript {
            id: "t1".into(),
            source: String::new(),
            provider: String::new(),
            model: String::new(),
            language: String::new(),
            started_at_ms,
            ended_at_ms: None,
            memo: String::new(),
            text: String::new(),
            words: words
                .iter()
                .map(|(text, start)| {
                    serde_json::json!({
                        "id": format!("w{start}"),
                        "text": text,
                        "start_ms": start,
                        "end_ms": start + 400,
                        "channel": 0,
                    })
                })
                .collect(),
            speaker_hints: Vec::new(),
        }
    }

    #[test]
    fn transcripts_split_into_windows_that_keep_their_start_time() {
        // Words at 0s and 10s share a window; the one at 3 minutes starts a
        // new window, timed from the transcript's start.
        let chunks = chunk_meeting(&export(
            vec![transcript(
                1_000_000,
                &[(" hello", 0), (" budget", 10_000), (" launch", 180_000)],
            )],
            "First paragraph.\n\nSecond paragraph.",
        ));

        assert_eq!(chunks[0].source, "note");
        assert_eq!(chunks[0].text, "First paragraph.\n\nSecond paragraph.");
        let transcript = chunks
            .iter()
            .filter(|chunk| chunk.source == "transcript")
            .map(|chunk| {
                (
                    chunk.start_ms,
                    chunk.text.contains("budget"),
                    chunk.text.contains("launch"),
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            transcript,
            vec![(Some(0), true, false), (Some(180_000), false, true)]
        );
    }

    #[test]
    fn long_text_is_split_into_passages_that_fit_the_model() {
        let paragraph = "word ".repeat(1_000);
        let chunks = chunk_meeting(&export(Vec::new(), &paragraph));
        assert!(chunks.len() >= 4);
        assert!(chunks.iter().all(|chunk| chars(&chunk.text) <= CHUNK_CHARS));
    }

    #[tokio::test]
    async fn meetings_rank_by_meaning_and_sensitive_ones_are_never_indexed() {
        let db = test_db().await;
        let pool = db.pool();
        insert_meeting(pool, "one", "We went over the budget, the budget for Q3.").await;
        insert_meeting(pool, "two", "Budget and budget again, then hiring.").await;
        insert_meeting(pool, "three", "Vacation plans.").await;
        insert_meeting(pool, "secret", "The budget of the secret project.").await;
        sqlx::query("UPDATE sessions SET sensitive = 1 WHERE id = 'secret'")
            .execute(pool)
            .await
            .unwrap();

        index_all(pool).await;

        assert_eq!(search(pool, "budget").await, vec!["one", "two"]);
        let indexed: Vec<String> =
            sqlx::query_scalar("SELECT DISTINCT session_id FROM semantic_chunks ORDER BY 1")
                .fetch_all(pool)
                .await
                .unwrap();
        assert_eq!(indexed, vec!["one", "three", "two"]);

        // Marking a meeting sensitive hides it at once and drops its vectors
        // on the next pass.
        sqlx::query("UPDATE sessions SET sensitive = 1 WHERE id = 'one'")
            .execute(pool)
            .await
            .unwrap();
        assert_eq!(search(pool, "budget").await, vec!["two"]);
        index_all(pool).await;
        let left: i64 =
            sqlx::query_scalar("SELECT count(*) FROM semantic_chunks WHERE session_id = 'one'")
                .fetch_one(pool)
                .await
                .unwrap();
        assert_eq!(left, 0);
    }

    #[tokio::test]
    async fn only_changed_meetings_and_passages_are_embedded_again() {
        let db = test_db().await;
        let pool = db.pool();
        // Long enough to be a passage of its own.
        let plan = "launch ".repeat(170);
        let plan = plan.trim();
        insert_meeting(pool, "a", &format!("{plan}\n\nVacation schedule.")).await;
        insert_meeting(pool, "b", "Hiring update.").await;
        assert_eq!(index_all(pool).await.len(), 2);
        assert!(index_all(pool).await.is_empty());

        set_note(pool, "a", &format!("{plan}\n\nBudget review.")).await;
        let job = prepare_semantic_index(pool, MODEL, "a")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(job.pending_passages(), vec!["Meeting a\nBudget review."]);
        assert_eq!(index_all(pool).await, vec!["a"]);
        assert_eq!(search(pool, "budget").await, vec!["a"]);
    }
}
