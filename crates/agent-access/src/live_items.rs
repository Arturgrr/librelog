//! What agents propose while a meeting is recorded, and the live meeting as
//! one document: its note, those proposals and what was said. A proposal
//! stays beside the note until the person adds or dismisses it, so an agent
//! never fights the person over the text they are typing.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use specta::Type;
use sqlx::{Row, SqlitePool};

use crate::live::{elapsed_stamp, one_line, recording_meeting, recording_started_at};
use crate::{Error, GetMeetingInput, LiveTurn, MAX_LIVE_NOTE_CHARS, Result, iso_from_ms};

/// The table a proposal changes; the running app refreshes it.
pub const LIVE_ITEM_TABLES: [&str; 1] = ["live_agent_items"];
const MAX_ITEMS_PER_MEETING: i64 = 500;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub enum LiveItemKind {
    #[default]
    Note,
    Decision,
    Question,
    Action,
}

impl LiveItemKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Note => "note",
            Self::Decision => "decision",
            Self::Question => "question",
            Self::Action => "action",
        }
    }

    fn parse(value: &str) -> Self {
        match value {
            "decision" => Self::Decision,
            "question" => Self::Question,
            "action" => Self::Action,
            _ => Self::Note,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct ProposeLiveItemInput {
    #[schemars(description = "note (default), decision, question or action")]
    pub kind: Option<LiveItemKind>,
    #[schemars(description = "The item, as Markdown on one line; at most 2000 characters")]
    pub text: String,
    #[schemars(description = "Who proposes it, such as the agent's name. Optional")]
    pub author: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct LiveItem {
    pub id: String,
    pub meeting_id: String,
    pub kind: LiveItemKind,
    pub text: String,
    pub author: String,
    /// How far into the recording it was proposed.
    pub elapsed_ms: i64,
    /// `proposed`, or `added` or `dismissed` once the person decided.
    pub status: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct LiveMeetingInput {
    #[schemars(
        description = "Only what was said after this time, in Unix milliseconds: pass the last answer's last_word_end_ms to follow the meeting. The whole meeting so far when omitted"
    )]
    pub after_ms: Option<i64>,
}

/// The meeting being recorded, as one document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct LiveMeeting {
    pub meeting_id: String,
    pub title: String,
    pub folder_path: Option<String>,
    pub participants: Vec<String>,
    /// When the recording started, in Unix milliseconds.
    pub recording_started_at_ms: i64,
    /// The end of the last word heard; `None` before anyone has spoken.
    pub last_word_end_ms: Option<i64>,
    /// The note as it is now, in Markdown.
    pub note: String,
    /// What agents proposed so far, and what the person did with it.
    pub items: Vec<LiveItem>,
    pub turns: Vec<LiveTurn>,
}

fn database(action: &'static str) -> impl Fn(sqlx::Error) -> Error {
    move |source| Error::Database { action, source }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as i64)
}

fn from_row(row: &sqlx::sqlite::SqliteRow) -> LiveItem {
    LiveItem {
        id: row.get("id"),
        meeting_id: row.get("session_id"),
        kind: LiveItemKind::parse(row.get("kind")),
        text: row.get("text"),
        author: row.get("author"),
        elapsed_ms: row.get("elapsed_ms"),
        status: row.get("status"),
        created_at: row.get("created_at"),
    }
}

const SELECT: &str = "SELECT id, session_id, kind, text, author, elapsed_ms, status, created_at
     FROM live_agent_items";

/// Proposes an item for the meeting being recorded; `NotFound` when nothing
/// is recording. Proposing the same text again returns the first one.
pub async fn propose_live_item(pool: &SqlitePool, input: ProposeLiveItemInput) -> Result<LiveItem> {
    let text = one_line(&input.text);
    if text.is_empty() {
        return Err(Error::Invalid("there is no text to propose".into()));
    }
    if text.chars().count() > MAX_LIVE_NOTE_CHARS {
        return Err(Error::Invalid(format!(
            "an item holds at most {MAX_LIVE_NOTE_CHARS} characters"
        )));
    }
    let kind = input.kind.unwrap_or_default();
    let author: String = one_line(input.author.as_deref().unwrap_or_default())
        .chars()
        .take(40)
        .collect();
    let meeting_id = recording_meeting(pool)
        .await?
        .ok_or_else(|| Error::NotFound("meeting being recorded".to_string()))?;
    let now = now_ms();
    let started = recording_started_at(pool, &meeting_id)
        .await?
        .unwrap_or(now);
    crate::notes::in_transaction(pool, async |conn| {
        let same = sqlx::query(sqlx::AssertSqlSafe(format!(
            "{SELECT} WHERE session_id = ? AND kind = ? AND text = ?"
        )))
        .bind(&meeting_id)
        .bind(kind.as_str())
        .bind(&text)
        .fetch_optional(&mut *conn)
        .await
        .map_err(database("look up the proposal"))?;
        if let Some(row) = same {
            return Ok(from_row(&row));
        }
        let count: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM live_agent_items WHERE session_id = ?")
                .bind(&meeting_id)
                .fetch_one(&mut *conn)
                .await
                .map_err(database("count the proposals"))?;
        if count >= MAX_ITEMS_PER_MEETING {
            return Err(Error::Conflict(format!(
                "this meeting already has {MAX_ITEMS_PER_MEETING} proposals"
            )));
        }
        let at = iso_from_ms(now);
        let row = sqlx::query(
            "INSERT INTO live_agent_items
               (id, session_id, kind, text, author, elapsed_ms, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)
             RETURNING id, session_id, kind, text, author, elapsed_ms, status, created_at",
        )
        .bind(uuid::Uuid::new_v4().to_string())
        .bind(&meeting_id)
        .bind(kind.as_str())
        .bind(&text)
        .bind(&author)
        .bind((now - started).max(0))
        .bind(&at)
        .bind(&at)
        .fetch_one(&mut *conn)
        .await
        .map_err(database("save the proposal"))?;
        Ok(from_row(&row))
    })
    .await
}

pub async fn list_live_items(pool: &SqlitePool, meeting_id: &str) -> Result<Vec<LiveItem>> {
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
        "{SELECT} WHERE session_id = ? ORDER BY elapsed_ms, created_at, id"
    )))
    .bind(meeting_id)
    .fetch_all(pool)
    .await
    .map_err(database("list the proposals"))?;
    Ok(rows.iter().map(from_row).collect())
}

/// The line a proposal becomes in the note: an action item is a task.
pub fn live_item_markdown(item: &LiveItem) -> String {
    let stamp = elapsed_stamp(item.elapsed_ms);
    match item.kind {
        LiveItemKind::Action => format!("- [ ] {}", item.text),
        LiveItemKind::Note => format!("**[{stamp}]** {}", item.text),
        LiveItemKind::Decision => format!("**[{stamp}]** ✓ {}", item.text),
        LiveItemKind::Question => format!("**[{stamp}]** ? {}", item.text),
    }
}

/// Carries out what the person decided about a proposal: adds it to the end
/// of the note, or dismisses it. Deciding twice changes nothing.
pub async fn decide_live_item(pool: &SqlitePool, id: &str, add: bool) -> Result<LiveItem> {
    let decided = sqlx::query(
        "UPDATE live_agent_items SET status = ?, updated_at = ?
         WHERE id = ? AND status = 'proposed'
         RETURNING id, session_id, kind, text, author, elapsed_ms, status, created_at",
    )
    .bind(if add { "added" } else { "dismissed" })
    .bind(iso_from_ms(now_ms()))
    .bind(id)
    .fetch_optional(pool)
    .await
    .map_err(database("save the decision"))?;
    let Some(row) = decided else {
        let row = sqlx::query(sqlx::AssertSqlSafe(format!("{SELECT} WHERE id = ?")))
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(database("read the proposal"))?
            .ok_or_else(|| Error::NotFound(format!("proposal '{id}'")))?;
        return Ok(from_row(&row));
    };
    let item = from_row(&row);
    if add
        && let Err(error) =
            crate::notes::append_to_note(pool, &item.meeting_id, &live_item_markdown(&item)).await
    {
        // Still to decide: the note did not get it.
        sqlx::query("UPDATE live_agent_items SET status = 'proposed' WHERE id = ?")
            .bind(id)
            .execute(pool)
            .await
            .map_err(database("save the decision"))?;
        return Err(error);
    }
    Ok(item)
}

/// The meeting being recorded: its note, the proposals and what was said.
pub async fn live_meeting(pool: &SqlitePool, input: LiveMeetingInput) -> Result<LiveMeeting> {
    let live = crate::live_transcript_since(pool, input.after_ms.unwrap_or(-1)).await?;
    let meeting = crate::get_meeting(
        pool,
        GetMeetingInput {
            meeting_id: live.meeting_id.clone(),
        },
    )
    .await?;
    let items = list_live_items(pool, &live.meeting_id).await?;
    Ok(LiveMeeting {
        meeting_id: live.meeting_id,
        title: meeting.title,
        folder_path: meeting.folder_path,
        participants: meeting
            .participants
            .iter()
            .map(|participant| participant.display_name.clone())
            .filter(|name| !name.is_empty())
            .collect(),
        recording_started_at_ms: live.recording_started_at_ms,
        last_word_end_ms: live.last_word_end_ms.or(input.after_ms),
        note: meeting.note.map(|note| note.markdown).unwrap_or_default(),
        items,
        turns: live.turns,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_proposal_reaches_the_note_only_once_the_person_adds_it() {
        let db = anlg_db_core::Db::connect_memory_plain().await.unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        let pool = db.pool();
        let propose = |text: &str| ProposeLiveItemInput {
            kind: Some(LiveItemKind::Action),
            text: text.into(),
            author: Some("Claude".into()),
        };
        assert!(matches!(
            propose_live_item(pool, propose("Send the plan")).await,
            Err(Error::NotFound(_))
        ));

        let note = crate::create_note(
            pool,
            crate::CreateNoteInput {
                title: "Planning".into(),
                markdown: Some("Mine".into()),
                folder_path: None,
            },
        )
        .await
        .unwrap();
        sqlx::query("INSERT INTO app_settings (id, value_json) VALUES (?, ?)")
            .bind(format!("capture_lifecycle_pending:{}", note.id))
            .bind(r#"{"phase":"capturing","transcriptId":"t"}"#)
            .execute(pool)
            .await
            .unwrap();

        let item = propose_live_item(pool, propose("Send\nthe plan"))
            .await
            .unwrap();
        assert_eq!(item.text, "Send the plan");
        let again = propose_live_item(pool, propose("Send the plan"))
            .await
            .unwrap();
        assert_eq!(again.id, item.id);
        let other = propose_live_item(pool, propose("Not this")).await.unwrap();
        let live = live_meeting(pool, LiveMeetingInput::default())
            .await
            .unwrap();
        assert_eq!(live.note.trim(), "Mine");
        assert_eq!(live.items.len(), 2);

        decide_live_item(pool, &item.id, true).await.unwrap();
        decide_live_item(pool, &item.id, true).await.unwrap();
        decide_live_item(pool, &other.id, false).await.unwrap();
        let live = live_meeting(pool, LiveMeetingInput::default())
            .await
            .unwrap();
        assert_eq!(live.note.matches("Send the plan").count(), 1);
        assert!(!live.note.contains("Not this"));
        assert_eq!(live.items[0].status, "added");
        assert_eq!(live.items[1].status, "dismissed");
    }
}
