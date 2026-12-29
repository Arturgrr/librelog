//! The captures and annotations attached to a meeting. Their files are copies in the meeting's
//! own folder, so they outlive the capture, the annotation's retention and later changes to
//! either. `apps/desktop/src/capture/meeting-captures.ts` writes the same rows, and
//! `crates/agent-access/src/captures.rs` reads them.

use std::path::{Path, PathBuf};

use anlg_fs_sync_core::FsSyncCore;
use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use sqlx::{SqliteConnection, SqlitePool};

use crate::attachments::{CatalogNoteAttachmentRequest, catalog_note_attachment};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CaptureKind {
    Screenshot,
    Video,
    Gif,
    Annotation,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingCapture {
    /// The document's id.
    #[serde(default)]
    pub id: String,
    /// The capture's or the annotation's id.
    #[serde(default)]
    pub capture_id: String,
    pub kind: CaptureKind,
    /// The picture or movie; an annotation's contact sheet.
    pub attachment_id: String,
    /// A still of a movie or GIF.
    pub thumbnail_id: Option<String>,
    /// When it was taken, or its recording started (RFC 3339).
    pub captured_at: String,
    #[serde(default, deserialize_with = "whole")]
    pub duration_ms: i64,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    /// Only an annotation has the rest.
    pub narration: Option<String>,
    pub summary: Option<String>,
    pub video_id: Option<String>,
    #[serde(default)]
    pub frame_ids: Vec<String>,
}

fn whole<'de, D: Deserializer<'de>>(deserializer: D) -> Result<i64, D::Error> {
    f64::deserialize(deserializer).map(|number| number as i64)
}

impl MeetingCapture {
    fn files(&self) -> Vec<String> {
        [&self.thumbnail_id, &self.video_id]
            .into_iter()
            .flatten()
            .chain([&self.attachment_id])
            .chain(&self.frame_ids)
            .filter(|file| !file.is_empty())
            .cloned()
            .collect()
    }
}

/// A capture or an annotation, and the files to copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attachable {
    pub capture_id: String,
    pub kind: CaptureKind,
    /// What its kind is called in the person's language.
    pub title: String,
    pub main: PathBuf,
    pub thumbnail: Option<PathBuf>,
    pub video: Option<PathBuf>,
    pub frames: Vec<PathBuf>,
    /// Put before its files' names, when they say nothing by themselves.
    pub prefix: Option<String>,
    pub created_ms: i64,
    pub duration_ms: i64,
    pub width: u32,
    pub height: u32,
    pub narration: Option<String>,
    pub summary: Option<String>,
}

/// A finished annotation, as the engine lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnnotationFiles {
    pub id: String,
    pub dir: String,
    pub created_ms: i64,
    pub duration_ms: i64,
    pub narration: String,
    pub summary: String,
    pub contact_sheet: PathBuf,
    pub video: Option<PathBuf>,
    pub frames: Vec<PathBuf>,
}

impl AnnotationFiles {
    pub fn attachable(self, title: String) -> Attachable {
        let summary = without_paths(&self.summary, &self.dir);
        Attachable {
            prefix: Some(format!("{}-", self.id)),
            capture_id: self.id,
            kind: CaptureKind::Annotation,
            title,
            main: self.contact_sheet,
            thumbnail: None,
            video: self.video,
            frames: self.frames,
            created_ms: self.created_ms,
            duration_ms: self.duration_ms,
            width: 0,
            height: 0,
            narration: said(&self.narration),
            summary: said(&summary),
        }
    }
}

fn said(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// The summary without the bundle's folder and files, which retention removes.
fn without_paths(summary: &str, dir: &str) -> String {
    let names_a_file = |line: &&str| {
        let indented = line.trim_start_matches(' ');
        line.starts_with("Open contact-sheet.png")
            || (indented.len() < line.len() && indented.starts_with("⌕ "))
    };
    summary
        .replacen(&format!(" · {dir}]"), "]", 1)
        .split('\n')
        .filter(|line| !names_a_file(line))
        .collect::<Vec<_>>()
        .join("\n")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttachError {
    /// The meeting's note was deleted.
    NoteGone,
    Failed(String),
}

impl std::fmt::Display for AttachError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::NoteGone => "The meeting's note no longer exists.",
            Self::Failed(message) => message,
        })
    }
}

impl std::error::Error for AttachError {}

fn failed(error: impl ToString) -> AttachError {
    AttachError::Failed(error.to_string())
}

pub fn meeting_capture_id(meeting: &str, capture_id: &str) -> String {
    format!("{meeting}:meeting-capture:{capture_id}")
}

/// Copies a capture into the meeting's folder and lists it in its note. Attached again, the new
/// copy takes the old one's place. A failure leaves no copy behind.
pub async fn attach_capture(
    pool: &SqlitePool,
    files: &FsSyncCore,
    meeting: &str,
    item: &Attachable,
) -> Result<MeetingCapture, AttachError> {
    attach(pool, files, meeting, item, false)
        .await?
        .ok_or(AttachError::NoteGone)
}

/// Copies an edited capture again into the meetings that have it, and says how many. `find`
/// looks it up, only when there is one; None when it is gone.
pub async fn refresh_captures<F>(
    pool: &SqlitePool,
    files: &FsSyncCore,
    capture_id: &str,
    find: impl FnOnce() -> F,
) -> Result<usize, AttachError>
where
    F: Future<Output = Result<Option<Attachable>, String>>,
{
    let meetings: Vec<String> = sqlx::query_scalar(
        "SELECT session_id FROM session_documents
         WHERE kind = 'meeting_capture' AND deleted_at IS NULL
           AND id = session_id || ':meeting-capture:' || ?",
    )
    .bind(capture_id)
    .fetch_all(pool)
    .await
    .map_err(failed)?;
    if meetings.is_empty() {
        return Ok(0);
    }
    let Some(item) = find().await.map_err(AttachError::Failed)? else {
        return Ok(0);
    };
    let mut refreshed = 0;
    for meeting in meetings {
        let copied = attach(pool, files, &meeting, &item, true).await?;
        refreshed += usize::from(copied.is_some());
    }
    Ok(refreshed)
}

/// The captures of a meeting, oldest first.
pub async fn load_captures(
    pool: &SqlitePool,
    meeting: &str,
) -> Result<Vec<MeetingCapture>, String> {
    let documents = anlg_db_app::list_session_documents(pool, meeting)
        .await
        .map_err(|error| error.to_string())?;
    Ok(documents
        .into_iter()
        .filter(|document| document.kind == "meeting_capture")
        .filter_map(|document| parse(document.id, &document.body))
        .collect())
}

/// Takes the capture with this document's id off the meeting, with its copies. Returns it, for
/// its card to offer to attach it again.
pub async fn remove_capture(
    pool: &SqlitePool,
    files: &FsSyncCore,
    meeting: &str,
    id: &str,
) -> Result<Option<MeetingCapture>, String> {
    let removed = unlist(pool, meeting, id)
        .await
        .map_err(|error| error.to_string())?;
    if let Some(removed) = &removed {
        remove_files(pool, files, meeting, removed.files()).await;
    }
    Ok(removed)
}

async fn unlist(
    pool: &SqlitePool,
    meeting: &str,
    id: &str,
) -> Result<Option<MeetingCapture>, sqlx::Error> {
    let mut transaction = pool.begin_with("BEGIN IMMEDIATE").await?;
    let listed = listed(&mut transaction, meeting, id).await?;
    let now = now();
    sqlx::query(
        "UPDATE session_documents SET deleted_at = ?, updated_at = ?
         WHERE id = ? AND session_id = ? AND kind = 'meeting_capture' AND deleted_at IS NULL",
    )
    .bind(&now)
    .bind(&now)
    .bind(id)
    .bind(meeting)
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await?;
    Ok(listed)
}

async fn listed(
    connection: &mut SqliteConnection,
    meeting: &str,
    id: &str,
) -> Result<Option<MeetingCapture>, sqlx::Error> {
    let body: Option<String> = sqlx::query_scalar(
        "SELECT body FROM session_documents
         WHERE id = ? AND session_id = ? AND kind = 'meeting_capture' AND deleted_at IS NULL",
    )
    .bind(id)
    .bind(meeting)
    .fetch_optional(connection)
    .await?;
    Ok(body.and_then(|body| parse(id.to_owned(), &body)))
}

fn parse(id: String, body: &str) -> Option<MeetingCapture> {
    let capture: MeetingCapture = serde_json::from_str(body).ok()?;
    DateTime::parse_from_rfc3339(&capture.captured_at).ok()?;
    Some(MeetingCapture { id, ..capture })
}

fn now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// None when the note is gone or, with `only_if_listed`, the capture was taken off it.
async fn attach(
    pool: &SqlitePool,
    files: &FsSyncCore,
    meeting: &str,
    item: &Attachable,
    only_if_listed: bool,
) -> Result<Option<MeetingCapture>, AttachError> {
    let note: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM sessions WHERE id = ? AND deleted_at IS NULL")
            .bind(meeting)
            .fetch_optional(pool)
            .await
            .map_err(failed)?;
    if note.is_none() {
        return Ok(None);
    }
    let mut copies = Copies {
        pool,
        files,
        meeting,
        made: Vec::new(),
    };
    let saved = match copies.make(item).await {
        Ok(capture) => save(pool, meeting, &capture, item, only_if_listed)
            .await
            .map(|saved| saved.map(|before| (capture, before)))
            .map_err(failed),
        Err(error) => Err(AttachError::Failed(error)),
    };
    let made = copies.made;
    let Ok(Some((capture, before))) = saved else {
        remove_files(pool, files, meeting, made).await;
        return saved.map(|_| None);
    };
    if let Some(before) = before {
        // One whose file was missing may have left its name to a new copy.
        let mut old = before.files();
        old.retain(|file| !made.contains(file));
        remove_files(pool, files, meeting, old).await;
    }
    Ok(Some(capture))
}

struct Copies<'a> {
    pool: &'a SqlitePool,
    files: &'a FsSyncCore,
    meeting: &'a str,
    made: Vec<String>,
}

impl Copies<'_> {
    async fn make(&mut self, item: &Attachable) -> Result<MeetingCapture, String> {
        let prefix = item.prefix.as_deref().unwrap_or_default();
        let named = |path: &Path| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            format!("{prefix}{name}")
        };
        let attachment_id = self.copy(&item.main, named(&item.main)).await?;
        let thumbnail_id = match &item.thumbnail {
            Some(thumbnail) => {
                let stem = match attachment_id.rsplit_once('.') {
                    Some((stem, ending)) if !ending.is_empty() => stem,
                    _ => &attachment_id,
                };
                let name = format!("{stem}-thumbnail.png");
                Some(self.copy(thumbnail, name).await?)
            }
            None => None,
        };
        let video_id = match &item.video {
            Some(video) => Some(self.copy(video, named(video)).await?),
            None => None,
        };
        let mut frame_ids = Vec::new();
        for frame in &item.frames {
            frame_ids.push(self.copy(frame, named(frame)).await?);
        }
        Ok(MeetingCapture {
            id: meeting_capture_id(self.meeting, &item.capture_id),
            capture_id: item.capture_id.clone(),
            kind: item.kind,
            attachment_id,
            thumbnail_id,
            captured_at: DateTime::from_timestamp_millis(item.created_ms)
                .unwrap_or_default()
                .to_rfc3339_opts(SecondsFormat::Millis, true),
            duration_ms: item.duration_ms,
            width: item.width,
            height: item.height,
            narration: item.narration.clone(),
            summary: item.summary.clone(),
            video_id,
            frame_ids,
        })
    }

    async fn copy(&mut self, path: &Path, name: String) -> Result<String, String> {
        let (files, meeting) = (self.files.clone(), self.meeting.to_owned());
        let path = path.to_owned();
        let copied =
            tokio::task::spawn_blocking(move || files.attachment_copy(&meeting, &path, &name))
                .await
                .map_err(|error| error.to_string())?
                .map_err(|error| error.to_string())?;
        let id = copied.attachment_id;
        self.made.push(id.clone());
        let request = CatalogNoteAttachmentRequest {
            session_id: self.meeting.to_owned(),
            attachment_id: id.clone(),
            filename: id.clone(),
            content_type: content_type(&id).to_owned(),
            size_bytes: i64::try_from(copied.size_bytes).unwrap_or(i64::MAX),
            sha256: copied.sha256,
        };
        catalog_note_attachment(self.pool, request).await?;
        Ok(id)
    }
}

fn content_type(name: &str) -> &'static str {
    let ending = name.rsplit('.').next().unwrap_or_default();
    match ending.to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        _ => "application/octet-stream",
    }
}

/// The capture it takes the place of, if any; None when nothing was written.
async fn save(
    pool: &SqlitePool,
    meeting: &str,
    capture: &MeetingCapture,
    item: &Attachable,
    only_if_listed: bool,
) -> Result<Option<Option<MeetingCapture>>, sqlx::Error> {
    let body = serde_json::to_string(capture).map_err(|error| sqlx::Error::Encode(error.into()))?;
    let metadata = r#"{"source":"meeting_capture","version":1}"#;
    let now = now();
    let mut transaction = pool.begin_with("BEGIN IMMEDIATE").await?;
    let before = listed(&mut transaction, meeting, &capture.id).await?;
    let written = sqlx::query(
        "INSERT INTO session_documents (
           id, session_id, kind, title, body_format, body, source_hash,
           generation_metadata_json, sort_order, created_by, updated_by,
           created_at, updated_at, deleted_at
         )
         SELECT
           ?, id, 'meeting_capture', ?, 'json', ?, ?, ?, ?, owner_user_id,
           owner_user_id, ?, ?, NULL
         FROM sessions
         WHERE id = ? AND deleted_at IS NULL
           AND (? = 0 OR EXISTS (
             SELECT 1 FROM session_documents
             WHERE id = ? AND deleted_at IS NULL
           ))
         ON CONFLICT(id) DO UPDATE SET
           body = excluded.body,
           source_hash = excluded.source_hash,
           updated_at = excluded.updated_at,
           deleted_at = NULL",
    )
    .bind(&capture.id)
    .bind(&item.title)
    .bind(body)
    .bind(&capture.attachment_id)
    .bind(metadata)
    .bind(item.created_ms)
    .bind(&now)
    .bind(&now)
    .bind(meeting)
    .bind(only_if_listed)
    .bind(&capture.id)
    .execute(&mut *transaction)
    .await?
    .rows_affected();
    transaction.commit().await?;
    Ok((written > 0).then_some(before))
}

/// Copies nothing lists any more; one left behind only takes space.
async fn remove_files(pool: &SqlitePool, files: &FsSyncCore, meeting: &str, ids: Vec<String>) {
    if ids.is_empty() {
        return;
    }
    if let Err(error) = unlist_files(pool, meeting, &ids).await {
        tracing::warn!(%error, "a capture's copies are still listed");
        return;
    }
    let (files, meeting) = (files.clone(), meeting.to_owned());
    let removing = tokio::task::spawn_blocking(move || {
        for id in ids {
            if let Err(error) = files.attachment_remove(&meeting, &id) {
                tracing::warn!(%error, "a capture's copy was left behind");
            }
        }
    });
    if let Err(error) = removing.await {
        tracing::warn!(%error, "a capture's copies were left behind");
    }
}

async fn unlist_files(pool: &SqlitePool, meeting: &str, ids: &[String]) -> Result<(), sqlx::Error> {
    let now = now();
    let mut transaction = pool.begin_with("BEGIN IMMEDIATE").await?;
    for id in ids {
        sqlx::query(
            "UPDATE session_attachments SET deleted_at = ?, updated_at = ?
             WHERE session_id = ? AND relative_path = ? AND deleted_at IS NULL",
        )
        .bind(&now)
        .bind(&now)
        .bind(meeting)
        .bind(format!("attachments/{id}"))
        .execute(&mut *transaction)
        .await?;
    }
    transaction.commit().await
}

#[cfg(test)]
mod tests;
