//! The meeting being recorded right now, read as the desktop app stores it
//! while it records: the persisted words plus the live deltas not yet folded
//! into them.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use specta::Type;
use sqlx::SqlitePool;

use crate::{Error, Result, transcript_render};

pub const DEFAULT_LIVE_MINUTES: u32 = 5;
pub const MAX_LIVE_MINUTES: u32 = 240;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct LiveTranscriptInput {
    #[schemars(
        description = "Minutes of transcript to return, counted back from the last word heard; defaults to 5 and is capped at 240"
    )]
    #[schemars(range(min = 1, max = 240))]
    pub minutes: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct LiveTurn {
    pub speaker: Option<String>,
    pub text: String,
    /// Unix milliseconds.
    pub start_ms: i64,
    pub end_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct LiveTranscript {
    pub meeting_id: String,
    pub title: String,
    /// When the recording started, in Unix milliseconds.
    pub recording_started_at_ms: i64,
    pub minutes: u32,
    /// The end of the last word heard, in Unix milliseconds; `None` before
    /// anyone has spoken.
    pub last_word_end_ms: Option<i64>,
    /// The turns as `Speaker: text` paragraphs.
    pub text: String,
    pub turns: Vec<LiveTurn>,
}

/// The newest meeting being recorded, unless it is sensitive or deleted:
/// a capture marker still in its capturing phase with no stop saved.
pub(crate) async fn recording_meeting(pool: &SqlitePool) -> Result<Option<String>> {
    sqlx::query_scalar(
        "SELECT session.id
         FROM app_settings AS marker
         JOIN sessions AS session
           ON session.id = substr(marker.id, length('capture_lifecycle_pending:') + 1)
         WHERE marker.id GLOB 'capture_lifecycle_pending:*'
           AND json_valid(marker.value_json)
           AND COALESCE(json_extract(marker.value_json, '$.phase'), 'capturing') = 'capturing'
           AND NOT EXISTS (
             SELECT 1 FROM app_settings AS stop
             WHERE stop.id = 'capture_stop:' || session.id || ':'
               || json_extract(marker.value_json, '$.transcriptId')
           )
           AND session.deleted_at IS NULL
           AND session.sensitive = 0
         ORDER BY marker.updated_at DESC, marker.id DESC
         LIMIT 1",
    )
    .fetch_optional(pool)
    .await
    .map_err(|source| Error::Database {
        action: "find the meeting being recorded",
        source,
    })
}

/// Applies the transcript's pending live deltas to its words and speaker
/// hints.
pub(crate) async fn apply_pending_deltas(
    pool: &SqlitePool,
    transcript: &mut crate::Transcript,
) -> Result<()> {
    let deltas: Vec<String> = sqlx::query_scalar(
        "SELECT delta_json FROM transcript_live_deltas
         WHERE transcript_id = ? ORDER BY sequence",
    )
    .bind(&transcript.id)
    .fetch_all(pool)
    .await
    .map_err(|source| Error::Database {
        action: "load live transcript",
        source,
    })?;
    if deltas.is_empty() {
        return Ok(());
    }
    let deltas = deltas
        .iter()
        .filter_map(|delta| serde_json::from_str(delta).ok())
        .collect::<Vec<anlg_transcript::StoredLiveTranscriptDelta>>();
    let words = anlg_transcript::parse_stored_transcript_words(
        &serde_json::to_string(&transcript.words).unwrap_or_default(),
    );
    let hints = anlg_transcript::parse_stored_speaker_hints(
        &serde_json::to_string(&transcript.speaker_hints).unwrap_or_default(),
    );
    let (words, hints) = anlg_transcript::materialize_live_transcript(words, hints, &deltas);
    transcript.words = words
        .iter()
        .filter_map(|word| serde_json::to_value(word).ok())
        .collect();
    transcript.speaker_hints = hints
        .iter()
        .filter_map(|hint| serde_json::to_value(hint).ok())
        .collect();
    Ok(())
}

/// The last `input.minutes` of the meeting being recorded, or `NotFound`
/// when none is (a sensitive meeting never counts).
pub async fn live_transcript(
    pool: &SqlitePool,
    input: LiveTranscriptInput,
) -> Result<LiveTranscript> {
    let minutes = input
        .minutes
        .unwrap_or(DEFAULT_LIVE_MINUTES)
        .clamp(1, MAX_LIVE_MINUTES);
    live_window(pool, minutes, |last_end| {
        last_end - i64::from(minutes) * 60_000
    })
    .await
}

/// The words of the meeting being recorded that end after `after_ms` (Unix
/// milliseconds), to follow it as it goes.
pub async fn live_transcript_since(pool: &SqlitePool, after_ms: i64) -> Result<LiveTranscript> {
    live_window(pool, MAX_LIVE_MINUTES, |_| after_ms.saturating_add(1)).await
}

async fn live_window(
    pool: &SqlitePool,
    minutes: u32,
    cutoff: impl Fn(i64) -> i64,
) -> Result<LiveTranscript> {
    let meeting_id = recording_meeting(pool)
        .await?
        .ok_or_else(|| Error::NotFound("meeting being recorded".to_string()))?;
    let mut export = crate::get_meeting_export(pool, meeting_id.clone()).await?;
    for transcript in &mut export.transcripts {
        apply_pending_deltas(pool, transcript).await?;
    }
    let recording_started_at_ms = export
        .transcripts
        .iter()
        .map(|transcript| transcript.started_at_ms)
        .max()
        .unwrap_or_default();

    let turns = transcript_render::transcript_turns(&export);
    let last_word_end_ms = turns.iter().map(|turn| turn.end_ms).max();
    let cutoff = last_word_end_ms.map(cutoff);
    let turns = turns
        .into_iter()
        .filter_map(|turn| {
            let cutoff = cutoff?;
            if turn.end_ms < cutoff {
                return None;
            }
            if turn.start_ms >= cutoff || turn.words.is_empty() {
                return Some(LiveTurn {
                    speaker: turn.speaker,
                    text: turn.text,
                    start_ms: turn.start_ms,
                    end_ms: turn.end_ms,
                });
            }
            let words = turn
                .words
                .iter()
                .filter(|(_, _, end)| *end >= cutoff)
                .collect::<Vec<_>>();
            Some(LiveTurn {
                speaker: turn.speaker,
                text: words
                    .iter()
                    .map(|(text, _, _)| text.trim())
                    .filter(|text| !text.is_empty())
                    .collect::<Vec<_>>()
                    .join(" "),
                start_ms: words.first().map_or(turn.start_ms, |(_, start, _)| *start),
                end_ms: turn.end_ms,
            })
        })
        .filter(|turn| !turn.text.trim().is_empty())
        .collect::<Vec<_>>();

    Ok(LiveTranscript {
        meeting_id,
        title: export.meeting.title,
        recording_started_at_ms,
        minutes,
        last_word_end_ms,
        text: render_turns(&turns),
        turns,
    })
}

pub fn render_turns(turns: &[LiveTurn]) -> String {
    turns
        .iter()
        .map(|turn| match &turn.speaker {
            Some(speaker) => format!("{speaker}: {}", turn.text),
            None => turn.text.clone(),
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// The most characters one live note holds.
pub const MAX_LIVE_NOTE_CHARS: usize = 2_000;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct LiveNoteInput {
    #[schemars(description = "What to note, as Markdown on one line; at most 2000 characters")]
    pub text: String,
    #[schemars(
        description = "Who writes the note, such as the agent's name; shown after it. Optional"
    )]
    pub author: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct LiveNote {
    pub meeting_id: String,
    pub title: String,
    /// How far into the recording the note was written.
    pub elapsed_ms: i64,
    /// The line added to the end of the meeting's note.
    pub markdown: String,
}

/// Adds a timestamped line to the note of the meeting being recorded, so an
/// agent following it (`live_transcript_since`) can write down what it
/// noticed as the meeting goes; `NotFound` when nothing is recording.
pub async fn add_live_note(pool: &SqlitePool, input: LiveNoteInput) -> Result<LiveNote> {
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as i64);
    add_live_note_at(pool, input, now_ms).await
}

async fn add_live_note_at(
    pool: &SqlitePool,
    input: LiveNoteInput,
    now_ms: i64,
) -> Result<LiveNote> {
    let text = one_line(&input.text);
    if text.is_empty() {
        return Err(Error::Invalid("there is no text to note".into()));
    }
    if text.chars().count() > MAX_LIVE_NOTE_CHARS {
        return Err(Error::Invalid(format!(
            "a live note holds at most {MAX_LIVE_NOTE_CHARS} characters"
        )));
    }
    let meeting_id = recording_meeting(pool)
        .await?
        .ok_or_else(|| Error::NotFound("meeting being recorded".to_string()))?;
    let export = crate::get_meeting_export(pool, meeting_id.clone()).await?;
    let started_at_ms = export
        .transcripts
        .iter()
        .map(|transcript| transcript.started_at_ms)
        .max()
        .unwrap_or(now_ms);
    let elapsed_ms = (now_ms - started_at_ms).max(0);
    let stamp = elapsed_stamp(elapsed_ms);
    let author = input
        .author
        .as_deref()
        .map(one_line)
        .map(|author| author.chars().take(40).collect::<String>())
        .filter(|author| !author.is_empty());
    let markdown = match author {
        Some(author) => format!("**[{stamp}]** {text} _({author})_"),
        None => format!("**[{stamp}]** {text}"),
    };
    crate::notes::append_to_note(pool, &meeting_id, &markdown).await?;
    Ok(LiveNote {
        meeting_id,
        title: export.meeting.title,
        elapsed_ms,
        markdown,
    })
}

/// When the meeting's newest recording started, in Unix milliseconds.
pub(crate) async fn recording_started_at(
    pool: &SqlitePool,
    meeting_id: &str,
) -> Result<Option<i64>> {
    sqlx::query_scalar("SELECT MAX(started_at_ms) FROM transcripts WHERE session_id = ?")
        .bind(meeting_id)
        .fetch_one(pool)
        .await
        .map_err(|source| Error::Database {
            action: "read when the recording started",
            source,
        })
}

/// `12:34`, or `1:02:03` past the first hour.
pub(crate) fn elapsed_stamp(elapsed_ms: i64) -> String {
    let seconds = elapsed_ms / 1_000;
    if seconds >= 3_600 {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3_600,
            seconds / 60 % 60,
            seconds % 60
        )
    } else {
        format!("{:02}:{:02}", seconds / 60, seconds % 60)
    }
}

/// Joins lines so a note can't add headings or blocks of its own.
pub(crate) fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn test_db() -> anlg_db_core::Db {
        let db = anlg_db_core::Db::connect_memory_plain().await.unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        db
    }

    fn word(id: &str, text: &str, start_ms: i64, end_ms: i64) -> serde_json::Value {
        serde_json::json!({
            "id": id, "text": text, "start_ms": start_ms, "end_ms": end_ms,
            "channel": 0, "state": "final"
        })
    }

    async fn record(db: &anlg_db_core::Db, session_id: &str, sensitive: bool) {
        let transcript_id = format!("{session_id}-t");
        sqlx::query("INSERT INTO sessions (id, title, sensitive) VALUES (?, ?, ?)")
            .bind(session_id)
            .bind(format!("Call {session_id}"))
            .bind(i64::from(sensitive))
            .execute(db.pool())
            .await
            .unwrap();
        anlg_db_app::append_live_transcript_deltas(
            db.pool(),
            &anlg_db_app::LiveTranscriptInsert {
                id: transcript_id.clone(),
                session_id: session_id.to_string(),
                owner_user_id: String::new(),
                created_at: "2026-12-10T10:00:00.000Z".to_string(),
                started_at_ms: 1_000_000,
                memo: String::new(),
                provider: None,
                model: None,
            },
            &[
                serde_json::json!({
                    "new_words": [
                        word("w1", "Early", 0, 500),
                        word("w2", "remark.", 500, 1_000),
                    ],
                    "replaced_ids": [], "partials": []
                })
                .to_string(),
                serde_json::json!({
                    "new_words": [word("w3", "Latest", 600_000, 600_500), word("w4", "point.", 600_500, 601_000)],
                    "replaced_ids": [], "partials": []
                })
                .to_string(),
            ],
        )
        .await
        .unwrap();
        sqlx::query("INSERT INTO app_settings (id, value_json) VALUES (?, ?)")
            .bind(format!("capture_lifecycle_pending:{session_id}"))
            .bind(
                serde_json::json!({"version": 1, "phase": "capturing", "transcriptId": transcript_id})
                    .to_string(),
            )
            .execute(db.pool())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn reads_the_last_minutes_of_unsaved_live_words_but_never_a_sensitive_meeting() {
        let db = test_db().await;
        record(&db, "secret", true).await;
        assert!(matches!(
            live_transcript(db.pool(), LiveTranscriptInput::default()).await,
            Err(Error::NotFound(_))
        ));

        record(&db, "open", false).await;
        let live = live_transcript(db.pool(), LiveTranscriptInput { minutes: Some(5) })
            .await
            .unwrap();
        assert_eq!(live.meeting_id, "open");
        assert!(live.text.contains("Latest point."), "{}", live.text);
        assert!(!live.text.contains("Early"), "{}", live.text);

        let whole = live_transcript(db.pool(), LiveTranscriptInput { minutes: Some(30) })
            .await
            .unwrap();
        assert!(whole.text.contains("Early remark."), "{}", whole.text);

        sqlx::query("UPDATE app_settings SET value_json = json_set(value_json, '$.phase', 'finalizing') WHERE id = 'capture_lifecycle_pending:open'")
            .execute(db.pool())
            .await
            .unwrap();
        assert!(matches!(
            live_transcript(db.pool(), LiveTranscriptInput::default()).await,
            Err(Error::NotFound(_))
        ));
    }

    #[tokio::test]
    async fn notes_the_meeting_being_recorded_with_its_time() {
        let db = test_db().await;
        let input = LiveNoteInput {
            text: "Decision:\n ship on Friday".into(),
            author: Some("Claude".into()),
        };
        assert!(matches!(
            add_live_note_at(db.pool(), input.clone(), 1_000_000).await,
            Err(Error::NotFound(_))
        ));
        record(&db, "open", false).await;
        let note = add_live_note_at(db.pool(), input, 1_000_000 + 754_000)
            .await
            .unwrap();
        assert_eq!(note.meeting_id, "open");
        assert_eq!(
            note.markdown,
            "**[12:34]** Decision: ship on Friday _(Claude)_"
        );
        let body: String = sqlx::query_scalar(
            "SELECT body FROM session_documents WHERE session_id = 'open' AND kind = 'note'",
        )
        .fetch_one(db.pool())
        .await
        .unwrap();
        assert!(body.contains("ship on Friday"), "{body}");
        assert!(matches!(
            add_live_note_at(db.pool(), LiveNoteInput::default(), 0).await,
            Err(Error::Invalid(_))
        ));
    }
}
