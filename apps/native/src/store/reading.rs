use std::collections::HashSet;

use anlg_db_app::SessionParticipantRow;
use anlg_db_core::Db;
use anlg_note_summaries::list_summaries;
use anlg_template_app::{Segment, Transcript};

use super::{
    summary::{Said, chat_lines, people, read_document},
    transcript::render,
};
use crate::i18n::language;

/// A summary of a note as a model reads it, and as it is stored.
#[derive(Clone, Debug)]
pub struct SummaryText {
    pub id: String,
    pub title: String,
    pub template: String,
    pub markdown: String,
    pub body: String,
    pub format: String,
    pub order: i64,
}

/// A note as a model reads it, but for its transcript.
#[derive(Clone, Debug, Default)]
pub struct NoteReading {
    pub id: String,
    pub title: String,
    pub created_at: String,
    /// What the person wrote.
    pub markdown: String,
    pub summaries: Vec<SummaryText>,
    pub chat: Vec<String>,
    /// Without the person.
    pub people: Vec<SessionParticipantRow>,
}

/// Nothing when the note is gone. Whether it may be read is for the caller to
/// know.
pub async fn read_note(db: &Db, note: &str) -> anyhow::Result<Option<NoteReading>> {
    let row: Option<(String, String, String)> = sqlx::query_as(
        "SELECT title, created_at, owner_user_id FROM sessions
         WHERE id = ? AND deleted_at IS NULL",
    )
    .bind(note)
    .fetch_optional(db.pool())
    .await?;
    let Some((title, created_at, owner)) = row else {
        return Ok(None);
    };
    let body: Option<(String, String)> = sqlx::query_as(
        "SELECT body, body_format FROM session_documents
         WHERE session_id = ? AND kind = 'note' AND deleted_at IS NULL
         ORDER BY id <> session_id, created_at, id LIMIT 1",
    )
    .bind(note)
    .fetch_optional(db.pool())
    .await?;
    let markdown = body.map_or_else(String::new, |(body, format)| {
        read_document(&body, &format).1.trim().to_owned()
    });
    let summaries = {
        let mut connection = db.pool().acquire().await?;
        list_summaries(&mut connection, note).await?
    };
    Ok(Some(NoteReading {
        id: note.to_owned(),
        title,
        created_at,
        markdown,
        summaries: summaries
            .into_iter()
            .map(|summary| SummaryText {
                markdown: read_document(&summary.body, &summary.body_format).1,
                id: summary.id,
                title: summary.title,
                template: summary.template_id,
                body: summary.body,
                format: summary.body_format,
                order: summary.sort_order,
            })
            .collect(),
        chat: chat_lines(db, note).await?,
        people: people(db, note, &owner).await?,
    }))
}

/// What was said in a note, by whom and when.
pub async fn read_transcript(db: &Db, note: &str) -> anyhow::Result<Option<Transcript>> {
    let (said, started_at, ended_at, _) = Said::load(db, note).await?;
    if said.segments.is_empty() {
        return Ok(None);
    }
    let segments = said.segments.into_iter();
    Ok(Some(Transcript {
        segments: segments
            .map(|segment| Segment {
                id: None,
                ..segment
            })
            .collect(),
        started_at,
        ended_at,
        now_ms: None,
    }))
}

/// The notes in a folder and the ones below it, the newest first.
pub async fn notes_in_folder(
    db: &Db,
    folder: &str,
) -> anyhow::Result<Vec<(String, String, String)>> {
    Ok(sqlx::query_as(if folder.is_empty() {
        "SELECT id, title, created_at FROM sessions
         WHERE deleted_at IS NULL AND folder_path = ?1
         ORDER BY created_at DESC, id"
    } else {
        "SELECT id, title, created_at FROM sessions
         WHERE deleted_at IS NULL AND EXISTS (
           SELECT 1 FROM (
             SELECT folder_path AS path UNION ALL
             SELECT folder_path FROM session_extra_folders WHERE session_id = sessions.id)
           WHERE path = ?1 OR substr(path, 1, length(?1) + 1) = ?1 || '/')
         ORDER BY created_at DESC, id"
    })
    .bind(folder)
    .fetch_all(db.pool())
    .await?)
}

/// The notes the person keeps from every agent.
pub async fn sensitive_notes(db: &Db) -> anyhow::Result<HashSet<String>> {
    let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM sessions WHERE sensitive <> 0")
        .fetch_all(db.pool())
        .await?;
    Ok(ids.into_iter().collect())
}

pub async fn locked_notes(db: &Db) -> anyhow::Result<HashSet<String>> {
    let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM sessions WHERE locked <> 0")
        .fetch_all(db.pool())
        .await?;
    Ok(ids.into_iter().collect())
}

/// A file kept in a folder, for the assistant to read.
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct Material {
    pub id: String,
    pub filename: String,
    pub content_type: String,
    pub size_bytes: i64,
    pub relative_path: String,
}

pub async fn folder_materials(db: &Db, folder: &str) -> anyhow::Result<Vec<Material>> {
    Ok(sqlx::query_as(
        "SELECT id, filename, content_type, size_bytes, relative_path FROM folder_attachments
         WHERE folder_path = ? AND deleted_at IS NULL ORDER BY filename, id",
    )
    .bind(folder)
    .fetch_all(db.pool())
    .await?)
}

/// The turns that have one of these words: when, who and what.
pub async fn read_lines(
    db: &Db,
    note: &str,
    words: &HashSet<String>,
) -> anyhow::Result<Vec<(i64, String, String)>> {
    let metadata: Option<String> =
        sqlx::query_scalar("SELECT metadata_json FROM sessions WHERE id = ?")
            .bind(note)
            .fetch_optional(db.pool())
            .await?;
    let rows = anlg_db_app::list_session_transcripts(db.pool(), note).await?;
    let rendered = render(db, note, &metadata.unwrap_or_default(), &rows, language()).await?;
    Ok(rendered
        .segments
        .into_iter()
        .filter(|segment| {
            let mut ids = segment.words.iter().filter_map(|word| word.id.as_ref());
            ids.any(|id| words.contains(id))
        })
        .map(|segment| (segment.start_ms, segment.speaker_label, segment.text))
        .collect())
}

/// The page of what the person wrote in a note, or the one it will have.
pub async fn memo_page(db: &Db, note: &str) -> anyhow::Result<String> {
    let page: Option<String> = sqlx::query_scalar(
        "SELECT id FROM session_documents
         WHERE session_id = ? AND kind = 'note' AND deleted_at IS NULL
         ORDER BY id <> session_id, created_at, id LIMIT 1",
    )
    .bind(note)
    .fetch_optional(db.pool())
    .await?;
    Ok(page.unwrap_or_else(|| note.to_owned()))
}
