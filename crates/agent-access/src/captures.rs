//! What the person attached to a meeting from its capture cards: screenshots, recordings, GIFs
//! and annotations, with their files in the meeting's folder and what was being said.

use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use specta::Type;
use sqlx::SqlitePool;

use crate::live::{LiveTurn, render_turns};
use crate::{Error, Pagination, Result, get_meeting_export, pagination, transcript_render};

pub const DEFAULT_CAPTURES_LIMIT: u32 = 5;
pub const MAX_CAPTURES_LIMIT: u32 = 50;
/// How much is told of what was said before and after a capture.
const AROUND_MS: i64 = 30_000;
const MAX_SAID_CHARS: usize = 4_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct MeetingCapturesInput {
    #[schemars(description = "Librelog meeting id; the meeting being recorded now when omitted")]
    pub meeting_id: Option<String>,
    #[schemars(description = "Number of captures to skip; defaults to 0")]
    pub offset: Option<u32>,
    #[schemars(description = "Maximum captures; defaults to 5 and is capped at 50")]
    #[schemars(range(min = 1, max = 50))]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct MeetingCapture {
    pub id: String,
    /// `screenshot`, `video`, `gif` or `annotation` (the screen recorded with drawings and
    /// narration).
    pub kind: String,
    /// When it was taken, or its recording started (RFC 3339).
    pub captured_at: String,
    /// The same, in milliseconds into the meeting's recording; null without a transcript.
    pub offset_ms: Option<i64>,
    /// Null for a screenshot.
    pub duration_ms: Option<i64>,
    /// The picture or movie on this computer; an annotation's contact sheet. Null when it is
    /// not here.
    pub file: Option<String>,
    /// A still of a video or GIF.
    pub thumbnail_file: Option<String>,
    /// An annotation's recording.
    pub video_file: Option<String>,
    /// An annotation's key frames at full size, in order.
    pub frame_files: Vec<String>,
    /// What an annotation shows: what was said, marked, clicked and pointed at on each frame.
    pub summary: Option<String>,
    /// What the meeting was saying, from half a minute before it to half a minute after.
    pub said: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct MeetingCaptures {
    pub meeting_id: String,
    /// The meeting's files on this computer.
    pub folder: Option<String>,
    pub captures: Vec<MeetingCapture>,
    /// Annotations attached to it that this connection may not read.
    pub annotations_left_out: u32,
    pub pagination: Pagination,
}

/// As the desktop app writes it (`apps/desktop/src/capture/meeting-captures.ts`).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Stored {
    kind: String,
    attachment_id: String,
    thumbnail_id: Option<String>,
    captured_at: String,
    #[serde(default)]
    duration_ms: f64,
    summary: Option<String>,
    video_id: Option<String>,
    #[serde(default)]
    frame_ids: Vec<String>,
}

/// The captures attached to a meeting, oldest first. A sensitive meeting is not found.
pub async fn meeting_captures(
    pool: &SqlitePool,
    input: MeetingCapturesInput,
) -> Result<MeetingCaptures> {
    meeting_captures_hiding(pool, input, true, |_| {}).await
}

/// As [`meeting_captures`], with private values taken out of what was said by `hide`, which
/// reads each transcript whole, as `{"words": [...]}`: what is told of it may start or end
/// inside a value. Without `annotations` those are left out and only counted.
pub async fn meeting_captures_hiding(
    pool: &SqlitePool,
    input: MeetingCapturesInput,
    annotations: bool,
    mut hide: impl FnMut(&mut Value),
) -> Result<MeetingCaptures> {
    let limit = input
        .limit
        .unwrap_or(DEFAULT_CAPTURES_LIMIT)
        .clamp(1, MAX_CAPTURES_LIMIT);
    let offset = input.offset.unwrap_or(0);
    let meeting_id = crate::screens::find_meeting(pool, input.meeting_id).await?;
    let stored = anlg_db_app::list_session_documents(pool, &meeting_id)
        .await
        .map_err(|source| Error::Database {
            action: "load meeting captures",
            source,
        })?
        .into_iter()
        .filter(|document| document.kind == "meeting_capture")
        .filter_map(|document| {
            let stored = serde_json::from_str::<Stored>(&document.body).ok()?;
            Some((document.id, stored))
        })
        .collect::<Vec<_>>();
    let all = stored.len();
    let stored = stored
        .into_iter()
        .filter(|(_, stored)| annotations || stored.kind != "annotation")
        .collect::<Vec<_>>();
    let total = stored.len();
    let page = stored
        .into_iter()
        .skip(offset as usize)
        .take(limit as usize)
        .collect::<Vec<_>>();
    let folder = if page.is_empty() {
        None
    } else {
        attachments_dir(pool, &meeting_id).await?
    };

    let mut turns = Vec::new();
    let mut started_at = None;
    if !page.is_empty() {
        let mut export = get_meeting_export(pool, meeting_id.clone()).await?;
        for transcript in &mut export.transcripts {
            crate::live::apply_pending_deltas(pool, transcript).await?;
            let mut whole = json!({ "words": std::mem::take(&mut transcript.words) });
            hide(&mut whole);
            if let Some(Value::Array(words)) = whole.get_mut("words").map(Value::take) {
                transcript.words = words;
            }
        }
        started_at = export
            .transcripts
            .iter()
            .map(|transcript| transcript.started_at_ms)
            .min();
        turns = transcript_render::transcript_turns(&export);
    }

    let file = |name: &str| {
        // Only what is directly in the folder.
        let name = Path::new(name).file_name()?;
        let path = folder.as_ref()?.join(name);
        path.is_file().then(|| path.to_string_lossy().into_owned())
    };
    let captures = page
        .into_iter()
        .map(|(id, stored)| {
            let at = chrono::DateTime::parse_from_rfc3339(&stored.captured_at)
                .ok()
                .map(|at| at.timestamp_millis());
            let duration = stored.duration_ms.max(0.0) as i64;
            MeetingCapture {
                id,
                offset_ms: at.zip(started_at).map(|(at, start)| (at - start).max(0)),
                duration_ms: (duration > 0).then_some(duration),
                file: file(&stored.attachment_id),
                thumbnail_file: stored.thumbnail_id.as_deref().and_then(file),
                video_file: stored.video_id.as_deref().and_then(file),
                frame_files: stored.frame_ids.iter().filter_map(|id| file(id)).collect(),
                summary: stored.summary,
                said: at.and_then(|at| said(&turns, at - AROUND_MS, at + duration + AROUND_MS)),
                kind: stored.kind,
                captured_at: stored.captured_at,
            }
        })
        .collect::<Vec<_>>();
    Ok(MeetingCaptures {
        meeting_id,
        folder: folder.map(|folder| folder.to_string_lossy().into_owned()),
        annotations_left_out: (all - total) as u32,
        pagination: pagination(
            offset,
            limit,
            captures.len(),
            Some(total),
            offset as usize + captures.len() < total,
        ),
        captures,
    })
}

fn said(turns: &[transcript_render::Turn], from: i64, to: i64) -> Option<String> {
    let turns = turns
        .iter()
        .filter_map(|turn| {
            let words = turn
                .words
                .iter()
                .filter(|(_, start, end)| *end >= from && *start <= to)
                .collect::<Vec<_>>();
            let text = words
                .iter()
                .map(|(text, _, _)| text.trim())
                .filter(|text| !text.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            (!text.is_empty()).then(|| LiveTurn {
                speaker: turn.speaker.clone(),
                text,
                start_ms: words[0].1,
                end_ms: turn.end_ms,
            })
        })
        .collect::<Vec<_>>();
    let text = render_turns(&turns);
    match text.char_indices().nth(MAX_SAID_CHARS) {
        Some((end, _)) => Some(format!("{}…", &text[..end])),
        None => (!text.is_empty()).then_some(text),
    }
}

/// The folder of the meeting's files, where the desktop app last said it keeps its notes.
async fn attachments_dir(pool: &SqlitePool, meeting_id: &str) -> Result<Option<PathBuf>> {
    let vault: Option<String> = sqlx::query_scalar(
        "SELECT vault_path FROM local_recording_import_worker WHERE vault_path != ''
         ORDER BY updated_at DESC LIMIT 1",
    )
    .fetch_optional(pool)
    .await
    .map_err(|source| Error::Database {
        action: "find the meeting's folder",
        source,
    })?;
    let Some(vault) = vault else { return Ok(None) };
    let meeting_id = meeting_id.to_owned();
    Ok(tokio::task::spawn_blocking(move || {
        find_session_dir(&Path::new(&vault).join("sessions"), &meeting_id)
    })
    .await
    .ok()
    .flatten()
    .map(|dir| dir.join("attachments"))
    .filter(|dir| dir.is_dir()))
}

/// A note's folder is named by its id, inside the folders the person made; other notes'
/// folders are not looked into.
fn find_session_dir(dir: &Path, meeting_id: &str) -> Option<PathBuf> {
    let mut folders = Vec::new();
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        let name = entry.file_name();
        if name == meeting_id {
            return Some(entry.path());
        }
        if uuid::Uuid::try_parse(&name.to_string_lossy()).is_err() {
            folders.push(entry.path());
        }
    }
    folders
        .iter()
        .find_map(|folder| find_session_dir(folder, meeting_id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn captures_come_with_their_files_and_what_was_being_said() {
        let db = anlg_db_core::Db::connect_memory_plain().await.unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        let vault = tempfile::tempdir().unwrap();
        let files = vault.path().join("sessions/Clients/open/attachments");
        std::fs::create_dir_all(&files).unwrap();
        std::fs::write(files.join("shot.png"), b"png").unwrap();
        std::fs::write(vault.path().join("sessions/secret.png"), b"no").unwrap();
        sqlx::raw_sql(
            r#"INSERT INTO sessions (id, title, sensitive) VALUES ('open', 'Open', 0), ('secret', 'Secret', 1);
             INSERT INTO transcripts (id, session_id, started_at_ms, words_json) VALUES ('t', 'open', 1766656800000,
               '[{"id":"w1","text":" early","start_ms":1000,"end_ms":1500,"channel":0},
                 {"id":"w2","text":" button","start_ms":100000,"end_ms":100500,"channel":0},
                 {"id":"w3","text":" late","start_ms":200000,"end_ms":200500,"channel":0}]');
             INSERT INTO session_documents (id, session_id, kind, body_format, body, sort_order) VALUES
               ('a', 'open', 'meeting_capture', 'json', '{"kind":"screenshot","attachmentId":"shot.png","thumbnailId":null,"capturedAt":"2025-12-25T10:01:30.000Z","durationMs":0,"summary":null,"videoId":null,"frameIds":[]}', 1),
               ('b', 'open', 'meeting_capture', 'json', '{"kind":"annotation","attachmentId":"../../../secret.png","capturedAt":"2025-12-25T10:10:00.000Z","durationMs":4000,"summary":"Look","frameIds":["gone.png"]}', 2),
               ('c', 'secret', 'meeting_capture', 'json', '{"kind":"gif","attachmentId":"c.gif","capturedAt":"2025-12-25T10:00:00Z"}', 1);"#,
        )
        .execute(db.pool())
        .await
        .unwrap();
        sqlx::query("INSERT INTO local_recording_import_worker (id, vault_path, updated_at) VALUES ('desktop', ?, 1)")
            .bind(vault.path().to_string_lossy().as_ref())
            .execute(db.pool())
            .await
            .unwrap();
        let read = |id: &str, limit| {
            let input = MeetingCapturesInput {
                meeting_id: Some(id.into()),
                offset: None,
                limit: Some(limit),
            };
            meeting_captures(db.pool(), input)
        };
        let first = read("open", 1).await.unwrap();
        assert_eq!(first.pagination.next_offset, Some(1));
        let shot = &first.captures[0];
        assert_eq!(shot.offset_ms, Some(90_000));
        assert_eq!(shot.duration_ms, None);
        assert_eq!(
            shot.file,
            Some(files.join("shot.png").to_string_lossy().into_owned())
        );
        let said = shot.said.as_deref().unwrap();
        assert!(said.contains("button") && !said.contains("early") && !said.contains("late"));

        let both = read("open", 5).await.unwrap();
        let annotation = &both.captures[1];
        assert_eq!(annotation.summary.as_deref(), Some("Look"));
        // Neither a file that is gone nor one outside the meeting's folder.
        assert_eq!((&annotation.file, annotation.frame_files.len()), (&None, 0));
        assert_eq!(annotation.said, None);
        let input = MeetingCapturesInput {
            meeting_id: Some("open".into()),
            offset: None,
            limit: None,
        };
        let without = meeting_captures_hiding(db.pool(), input, false, |_| {})
            .await
            .unwrap();
        assert_eq!(
            (without.captures.len(), without.annotations_left_out),
            (1, 1)
        );
        assert_eq!(without.pagination.next_offset, None);
        assert!(matches!(read("secret", 5).await, Err(Error::NotFound(_))));
    }
}
