//! The agents that use the local MCP (`librelog mcp`): what each connection
//! may read, the switch that turns it off, the history of what it read and
//! wrote, and the undo of its writes.
//!
//! A connection appears the first time an agent calls in, and reads nothing
//! until the person chooses its folders, tags or all meetings in the app:
//! the same rule a Librelog server applies to its remote MCP.

use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use specta::Type;
use sqlx::{Row, SqlitePool};

use crate::workflow::MeetingScope;
use crate::{Error, Result};

fn database(action: &'static str) -> impl Fn(sqlx::Error) -> Error {
    move |source| Error::Database { action, source }
}

/// What one connection may do.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct AgentScope {
    #[serde(flatten)]
    pub meetings: MeetingScope,
    /// Reads the screen annotations, and may resolve and answer them.
    #[serde(default)]
    pub annotations: bool,
    /// Creates notes, adds to them, marks next steps and writes live notes.
    #[serde(default)]
    pub write_notes: bool,
    /// Starts, pauses and stops recordings through the running app.
    #[serde(default)]
    pub control_recording: bool,
}

impl AgentScope {
    pub fn everything() -> Self {
        Self {
            meetings: MeetingScope::everything(),
            annotations: true,
            write_notes: true,
            control_recording: true,
        }
    }

    /// One meeting to read, and nothing to write but proposals for it.
    pub fn one_meeting(meeting_id: &str) -> Self {
        Self {
            meetings: MeetingScope::one(meeting_id),
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct AgentConnection {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    /// None until the person chooses what it reads.
    pub scope: Option<AgentScope>,
    pub last_checked_at: Option<String>,
    pub last_used_at: Option<String>,
    pub created_at: String,
}

impl AgentConnection {
    /// The meetings it reads; nothing while it has no scope.
    pub fn meetings(&self) -> MeetingScope {
        self.scope
            .as_ref()
            .map(|scope| scope.meetings.clone())
            .unwrap_or_default()
    }

    pub fn reads_annotations(&self) -> bool {
        self.scope.as_ref().is_some_and(|scope| scope.annotations)
    }

    pub fn writes_notes(&self) -> bool {
        self.scope.as_ref().is_some_and(|scope| scope.write_notes)
    }

    pub fn controls_recording(&self) -> bool {
        self.scope
            .as_ref()
            .is_some_and(|scope| scope.control_recording)
    }
}

/// A stable id for the name an agent gives: lowercase letters, digits and dashes.
pub fn connection_id(key: &str) -> String {
    let mut id = String::new();
    for c in key.trim().chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            id.push(c);
        } else if !id.ends_with('-') && !id.is_empty() {
            id.push('-');
        }
        if id.len() >= 64 {
            break;
        }
    }
    let id = id.trim_end_matches('-').to_string();
    if id.is_empty() { "agent".into() } else { id }
}

fn now() -> String {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64;
    crate::iso_from_ms(ms)
}

fn from_row(row: &sqlx::sqlite::SqliteRow) -> AgentConnection {
    let scope: Option<String> = row.get("scope_json");
    AgentConnection {
        id: row.get("id"),
        name: row.get("name"),
        enabled: row.get::<i64, _>("enabled") != 0,
        scope: scope.and_then(|json| serde_json::from_str(&json).ok()),
        last_checked_at: row.get("last_checked_at"),
        last_used_at: row.get("last_used_at"),
        created_at: row.get("created_at"),
    }
}

pub async fn get_connection(pool: &SqlitePool, id: &str) -> Result<AgentConnection> {
    let row = sqlx::query(
        "SELECT id, name, enabled, scope_json, last_checked_at, last_used_at, created_at
         FROM agent_connections WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await
    .map_err(database("read the agent"))?
    .ok_or_else(|| Error::NotFound(format!("agent '{id}'")))?;
    Ok(from_row(&row))
}

/// The connection an agent calls in as, added (reading nothing) the first time.
pub async fn open_connection(pool: &SqlitePool, key: &str, name: &str) -> Result<AgentConnection> {
    let id = connection_id(key);
    let now = now();
    let name = name.trim();
    sqlx::query(
        "INSERT INTO agent_connections (id, name, enabled, created_at, updated_at, last_used_at)
         VALUES (?, ?, 1, ?, ?, ?)
         ON CONFLICT(id) DO UPDATE SET last_used_at = excluded.last_used_at",
    )
    .bind(&id)
    .bind(if name.is_empty() { key.trim() } else { name })
    .bind(&now)
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await
    .map_err(database("add the agent"))?;
    get_connection(pool, &id).await
}

/// The connection that reads only `meeting_id`, made the first time it is
/// asked for. Its id is random, so that nothing an agent calls itself, nor a
/// meeting's title, ever names it by chance.
pub async fn connect_meeting(pool: &SqlitePool, meeting_id: &str) -> Result<AgentConnection> {
    let meeting = crate::visible_session(pool, meeting_id).await?;
    let existing = list_connections(pool)
        .await?
        .into_iter()
        .find(|connection| connection.meetings().only_meeting.as_deref() == Some(meeting_id));
    if let Some(connection) = existing {
        return update_connection(
            pool,
            &connection.id,
            UpdateAgentConnection {
                enabled: Some(true),
                ..Default::default()
            },
        )
        .await;
    }
    let id = format!("meeting-{}", uuid::Uuid::new_v4());
    let title = meeting.title.trim();
    let now = now();
    sqlx::query(
        "INSERT INTO agent_connections (id, name, enabled, scope_json, created_at, updated_at)
         VALUES (?, ?, 1, ?, ?, ?)",
    )
    .bind(&id)
    .bind(if title.is_empty() { "Untitled" } else { title })
    .bind(serde_json::to_string(&AgentScope::one_meeting(meeting_id)).unwrap_or_default())
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await
    .map_err(database("add the agent"))?;
    get_connection(pool, &id).await
}

/// The access of agents set up before connections had a scope, which a
/// library that already had notes keeps for them. The person sees it among
/// the agents, and can narrow it, turn it off or remove it.
pub const EARLIER_AGENTS: &str = "earlier-agents";

/// Gives a connection without a scope the one agents had before 0.22, while
/// the person leaves that on. It reads, but never writes or records.
pub async fn inherit_earlier_access(
    pool: &SqlitePool,
    connection: AgentConnection,
) -> Result<AgentConnection> {
    if connection.scope.is_some() || connection.id == EARLIER_AGENTS {
        return Ok(connection);
    }
    let Ok(earlier) = get_connection(pool, EARLIER_AGENTS).await else {
        return Ok(connection);
    };
    let Some(scope) = earlier.scope.filter(|_| earlier.enabled) else {
        return Ok(connection);
    };
    update_connection(
        pool,
        &connection.id,
        UpdateAgentConnection {
            scope: Some(AgentScope {
                write_notes: false,
                control_recording: false,
                ..scope
            }),
            ..Default::default()
        },
    )
    .await
}

pub async fn list_connections(pool: &SqlitePool) -> Result<Vec<AgentConnection>> {
    let rows = sqlx::query(
        "SELECT id, name, enabled, scope_json, last_checked_at, last_used_at, created_at
         FROM agent_connections ORDER BY created_at, id",
    )
    .fetch_all(pool)
    .await
    .map_err(database("list the agents"))?;
    Ok(rows.iter().map(from_row).collect())
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct UpdateAgentConnection {
    pub name: Option<String>,
    pub enabled: Option<bool>,
    pub scope: Option<AgentScope>,
}

/// Changes a connection. A scope must name something to read.
pub async fn update_connection(
    pool: &SqlitePool,
    id: &str,
    update: UpdateAgentConnection,
) -> Result<AgentConnection> {
    get_connection(pool, id).await?;
    if let Some(scope) = &update.scope
        && scope.meetings.only_meeting.is_some()
        && *scope != AgentScope::one_meeting(scope.meetings.only_meeting.as_deref().unwrap_or(""))
    {
        return Err(Error::Invalid(
            "access to one meeting comes with nothing else".into(),
        ));
    }
    if let Some(scope) = &update.scope
        && scope.meetings.is_empty()
        && !scope.annotations
    {
        return Err(Error::Invalid(
            "choose all meetings, some folders or tags, or the annotations".into(),
        ));
    }
    let scope = update
        .scope
        .map(|scope| serde_json::to_string(&scope).unwrap_or_default());
    sqlx::query(
        "UPDATE agent_connections SET
           name = COALESCE(?, name),
           enabled = COALESCE(?, enabled),
           scope_json = COALESCE(?, scope_json),
           updated_at = ?
         WHERE id = ?",
    )
    .bind(
        update
            .name
            .map(|name| name.trim().to_string())
            .filter(|n| !n.is_empty()),
    )
    .bind(update.enabled.map(i64::from))
    .bind(scope)
    .bind(now())
    .bind(id)
    .execute(pool)
    .await
    .map_err(database("change the agent"))?;
    get_connection(pool, id).await
}

/// Forgets a connection and its history; the agent starts over with no
/// access. The access earlier agents share is turned off with it, or the one
/// removed would get it back by calling again.
pub async fn delete_connection(pool: &SqlitePool, id: &str) -> Result<()> {
    if id != EARLIER_AGENTS {
        sqlx::query("UPDATE agent_connections SET enabled = 0, updated_at = ? WHERE id = ?")
            .bind(now())
            .bind(EARLIER_AGENTS)
            .execute(pool)
            .await
            .map_err(database("forget the agent"))?;
    }
    sqlx::query("DELETE FROM agent_activity WHERE connection_id = ?")
        .bind(id)
        .execute(pool)
        .await
        .map_err(database("forget the agent"))?;
    sqlx::query("DELETE FROM agent_connections WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await
        .map_err(database("forget the agent"))?;
    Ok(())
}

pub async fn set_last_checked(pool: &SqlitePool, id: &str, at: &str) -> Result<()> {
    sqlx::query("UPDATE agent_connections SET last_checked_at = ? WHERE id = ?")
        .bind(at)
        .bind(id)
        .execute(pool)
        .await
        .map_err(database("remember the check"))?;
    Ok(())
}

/// How to put an agent's write back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum AgentUndo {
    /// A note the agent created.
    DeleteNote { meeting_id: String },
    /// A note the agent added to: its text before.
    RestoreNote {
        document_id: String,
        body: String,
        body_format: String,
        /// Its text once the agent had added to it, which tells later changes apart.
        #[serde(default)]
        after: Option<String>,
    },
    /// A note document the agent's addition created, and its text then.
    DeleteNoteDocument {
        document_id: String,
        #[serde(default)]
        after: Option<String>,
    },
    /// A note the agent renamed: its title before.
    RenameNote { meeting_id: String, title: String },
    /// A note the agent moved: its folder before, empty for none.
    MoveNote {
        meeting_id: String,
        folder_path: String,
    },
    /// A next step the agent marked: whether it was done before.
    NextStep { id: String, done: bool },
    /// An annotation the agent resolved or answered: its review before.
    AnnotationReview {
        annotation_id: String,
        previous: Option<AnnotationReview>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub enum AgentActivityKind {
    Read,
    Write,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct AgentActivity {
    pub id: String,
    pub connection_id: String,
    pub connection_name: String,
    pub tool: String,
    pub kind: AgentActivityKind,
    pub target: Option<String>,
    pub summary: String,
    pub can_undo: bool,
    pub undone_at: Option<String>,
    pub created_at: String,
}

/// Records one tool call in the history.
pub async fn log_activity(
    pool: &SqlitePool,
    connection: &AgentConnection,
    tool: &str,
    kind: AgentActivityKind,
    target: Option<&str>,
    summary: &str,
    undo: Option<&AgentUndo>,
) -> Result<String> {
    let id = uuid::Uuid::new_v4().to_string();
    sqlx::query(
        "INSERT INTO agent_activity
           (id, connection_id, connection_name, tool, kind, target, summary, undo_json, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(&connection.id)
    .bind(&connection.name)
    .bind(tool)
    .bind(match kind {
        AgentActivityKind::Read => "read",
        AgentActivityKind::Write => "write",
    })
    .bind(target)
    .bind(summary)
    .bind(undo.map(|undo| serde_json::to_string(undo).unwrap_or_default()))
    .bind(now())
    .execute(pool)
    .await
    .map_err(database("record the agent's work"))?;
    Ok(id)
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct ListAgentActivityInput {
    pub connection_id: Option<String>,
    /// Only writes.
    #[serde(default)]
    pub writes: bool,
    /// Older than this time, to page back.
    pub before: Option<String>,
    pub limit: Option<u32>,
}

/// The history, newest first.
pub async fn list_activity(
    pool: &SqlitePool,
    input: ListAgentActivityInput,
) -> Result<Vec<AgentActivity>> {
    let rows = sqlx::query(
        "SELECT id, connection_id, connection_name, tool, kind, target, summary,
                undo_json IS NOT NULL AS can_undo, undone_at, created_at
         FROM agent_activity
         WHERE (?1 IS NULL OR connection_id = ?1)
           AND (?2 = 0 OR kind = 'write')
           AND (?3 IS NULL OR created_at < ?3)
         ORDER BY created_at DESC, id DESC
         LIMIT ?4",
    )
    .bind(input.connection_id)
    .bind(input.writes)
    .bind(input.before)
    .bind(i64::from(input.limit.unwrap_or(50).clamp(1, 200)))
    .fetch_all(pool)
    .await
    .map_err(database("read the agents' history"))?;
    Ok(rows
        .iter()
        .map(|row| {
            let undone_at: Option<String> = row.get("undone_at");
            AgentActivity {
                id: row.get("id"),
                connection_id: row.get("connection_id"),
                connection_name: row.get("connection_name"),
                tool: row.get("tool"),
                kind: if row.get::<String, _>("kind") == "write" {
                    AgentActivityKind::Write
                } else {
                    AgentActivityKind::Read
                },
                target: row.get("target"),
                summary: row.get("summary"),
                can_undo: row.get::<bool, _>("can_undo") && undone_at.is_none(),
                undone_at,
                created_at: row.get("created_at"),
            }
        })
        .collect())
}

/// Drops history older than `days`.
pub async fn prune_activity(pool: &SqlitePool, days: i64) -> Result<()> {
    sqlx::query(
        "DELETE FROM agent_activity
         WHERE created_at < strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-' || ? || ' days')",
    )
    .bind(days)
    .execute(pool)
    .await
    .map_err(database("tidy the agents' history"))?;
    Ok(())
}

/// Puts back what one write changed. `annotations` is the app's annotations folder.
pub async fn undo_activity(pool: &SqlitePool, annotations: &Path, id: &str) -> Result<()> {
    let row = sqlx::query("SELECT undo_json, undone_at FROM agent_activity WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(database("read the agent's work"))?
        .ok_or_else(|| Error::NotFound(format!("agent change '{id}'")))?;
    let undone_at: Option<String> = row.get("undone_at");
    if undone_at.is_some() {
        return Err(Error::Conflict("this change was already undone".into()));
    }
    let undo: AgentUndo = row
        .get::<Option<String>, _>("undo_json")
        .and_then(|json| serde_json::from_str(&json).ok())
        .ok_or_else(|| Error::Invalid("this change can't be undone".into()))?;
    let now = now();
    match undo {
        AgentUndo::DeleteNote { meeting_id } => {
            // To the Trash, since the person may have written in it.
            sqlx::query("UPDATE sessions SET deleted_at = ?1, trashed_at = ?1, updated_at = ?1 WHERE id = ?2 AND deleted_at IS NULL")
                .bind(&now)
                .bind(&meeting_id)
                .execute(pool)
                .await
                .map_err(database("remove the note"))?;
        }
        AgentUndo::RestoreNote {
            document_id,
            body,
            body_format,
            after,
        } => {
            take_back_addition(pool, &document_id, Some((&body, &body_format)), after, &now)
                .await?;
        }
        AgentUndo::DeleteNoteDocument { document_id, after } => {
            take_back_addition(pool, &document_id, None, after, &now).await?;
        }
        AgentUndo::RenameNote { meeting_id, title } => {
            crate::rename_note(pool, &meeting_id, &title).await?;
        }
        AgentUndo::MoveNote {
            meeting_id,
            folder_path,
        } => {
            if !folder_path.is_empty() {
                crate::create_folder(pool, &folder_path).await?;
            }
            crate::move_note(pool, &meeting_id, &folder_path).await?;
        }
        AgentUndo::NextStep { id, done } => {
            crate::set_next_step_done(pool, &MeetingScope::everything(), &id, done).await?;
        }
        AgentUndo::AnnotationReview {
            annotation_id,
            previous,
        } => {
            let folder = annotation_folder(annotations, &annotation_id)?;
            write_review(&folder, previous.as_ref())?;
        }
    }
    sqlx::query("UPDATE agent_activity SET undone_at = ? WHERE id = ?")
        .bind(&now)
        .bind(id)
        .execute(pool)
        .await
        .map_err(database("record the undo"))?;
    Ok(())
}

/// The note a meeting's additions go to, as `append_to_note` picks it.
pub async fn note_snapshot(pool: &SqlitePool, meeting_id: &str) -> Result<Option<AgentUndo>> {
    let row: Option<(String, String, String)> = sqlx::query_as(
        "SELECT id, body, body_format FROM session_documents
         WHERE session_id = ? AND kind = 'note' AND deleted_at IS NULL
         ORDER BY id = session_id DESC, created_at LIMIT 1",
    )
    .bind(meeting_id)
    .fetch_optional(pool)
    .await
    .map_err(database("read the note"))?;
    Ok(
        row.map(|(document_id, body, body_format)| AgentUndo::RestoreNote {
            document_id,
            body,
            body_format,
            after: None,
        }),
    )
}

/// The undo of an addition, from the note's snapshots before and after it.
pub fn undo_of_addition(before: Option<AgentUndo>, after: Option<AgentUndo>) -> Option<AgentUndo> {
    let Some(AgentUndo::RestoreNote {
        document_id, body, ..
    }) = after
    else {
        return before;
    };
    let after = Some(body);
    Some(match before {
        Some(AgentUndo::RestoreNote {
            document_id,
            body,
            body_format,
            ..
        }) => AgentUndo::RestoreNote {
            document_id,
            body,
            body_format,
            after,
        },
        _ => AgentUndo::DeleteNoteDocument { document_id, after },
    })
}

/// Takes what an agent added out of a note. When nothing else changed, the note is as it was
/// `before`, or gone when there was none; what was written since stays, and only the added
/// blocks leave.
async fn take_back_addition(
    pool: &SqlitePool,
    document_id: &str,
    before: Option<(&str, &str)>,
    after: Option<String>,
    now: &str,
) -> Result<()> {
    crate::notes::in_transaction(pool, async |conn| {
        let current: Option<String> = sqlx::query_scalar(
            "SELECT body FROM session_documents WHERE id = ? AND deleted_at IS NULL",
        )
        .bind(document_id)
        .fetch_optional(&mut *conn)
        .await
        .map_err(database("read the note"))?;
        let Some(current) = current else {
            return Err(Error::NotFound("the note".into()));
        };
        let document = |text: &str| serde_json::from_str::<serde_json::Value>(text).ok();
        let unchanged = after
            .as_ref()
            .is_none_or(|after| *after == current || document(after) == document(&current));
        let (body, format, deleted) = if unchanged {
            match before {
                Some((body, format)) => (body.to_owned(), format.to_owned(), None),
                None => (current, "prosemirror_json".to_owned(), Some(now)),
            }
        } else {
            let body = after
                .and_then(|after| {
                    let before = match before {
                        Some((body, _)) if !body.trim().is_empty() => document(body)?,
                        _ => serde_json::Value::Null,
                    };
                    without_addition(&document(&current)?, &before, &document(&after)?)
                })
                .ok_or_else(|| {
                    Error::Conflict(
                        "the note changed since; take out what the agent added in the note".into(),
                    )
                })?;
            (body.to_string(), "prosemirror_json".to_owned(), None)
        };
        sqlx::query(
            "UPDATE session_documents SET body = ?, body_format = ?, deleted_at = ?, updated_at = ?
             WHERE id = ?",
        )
        .bind(body)
        .bind(format)
        .bind(deleted)
        .bind(now)
        .bind(document_id)
        .execute(&mut *conn)
        .await
        .map_err(database("restore the note"))?;
        Ok(())
    })
    .await
}

/// `current` without the blocks that `after` has and `before` lacks, when they are still there
/// as they were added.
fn without_addition(
    current: &serde_json::Value,
    before: &serde_json::Value,
    after: &serde_json::Value,
) -> Option<serde_json::Value> {
    let blocks = |document: &serde_json::Value| document["content"].as_array().cloned();
    let (before, after) = (blocks(before).unwrap_or_default(), blocks(after)?);
    let kept = before
        .iter()
        .zip(&after)
        .take_while(|(a, b)| a == b)
        .count();
    let added = &after[kept..];
    let mut now = blocks(current)?;
    if added.is_empty() {
        return None;
    }
    let at = now.windows(added.len()).rposition(|part| part == added)?;
    now.drain(at..at + added.len());
    if now.is_empty() {
        now.push(serde_json::json!({ "type": "paragraph" }));
    }
    let mut document = current.clone();
    document["content"] = now.into();
    Some(document)
}

/// Whether a next step is done now.
pub async fn next_step_done(pool: &SqlitePool, id: &str) -> Result<bool> {
    let status: Option<String> = sqlx::query_scalar("SELECT status FROM action_items WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(database("read the next step"))?;
    Ok(status.as_deref() == Some("done"))
}

/// Where the person and their agents keep track of one annotation: whether it
/// is resolved, and the replies. Kept as `review.json` in its folder.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct AnnotationReview {
    #[serde(default)]
    pub resolved: bool,
    pub resolved_at: Option<String>,
    pub resolved_by: Option<String>,
    #[serde(default)]
    pub replies: Vec<AnnotationReviewReply>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct AnnotationReviewReply {
    pub id: String,
    pub author_name: String,
    /// Written by an agent rather than the person.
    pub agent: bool,
    pub body: String,
    /// A link that goes with it, such as a pull request.
    pub link: Option<String>,
    pub created_at: String,
}

pub const REVIEW_FILE: &str = "review.json";

/// An annotation's folder under `root`, refusing ids that leave it.
pub fn annotation_folder(root: &Path, id: &str) -> Result<PathBuf> {
    let safe = !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        && !id.starts_with('.');
    let folder = root.join(id);
    if !safe || !folder.is_dir() {
        return Err(Error::NotFound(format!("annotation '{id}'")));
    }
    Ok(folder)
}

pub fn read_review(folder: &Path) -> Option<AnnotationReview> {
    std::fs::read(folder.join(REVIEW_FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
}

pub fn write_review(folder: &Path, review: Option<&AnnotationReview>) -> Result<()> {
    let path = folder.join(REVIEW_FILE);
    let failed = |error: std::io::Error| Error::Invalid(format!("can't save the review: {error}"));
    match review {
        None => match std::fs::remove_file(&path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(failed(error)),
            _ => Ok(()),
        },
        Some(review) => {
            let tmp = folder.join(format!("{REVIEW_FILE}.tmp"));
            std::fs::write(&tmp, serde_json::to_vec_pretty(review).unwrap_or_default())
                .map_err(failed)?;
            std::fs::rename(&tmp, &path).map_err(failed)
        }
    }
}

/// Resolves an annotation or opens it again; returns the review before.
pub fn set_annotation_resolved(
    folder: &Path,
    resolved: bool,
    by: &str,
) -> Result<Option<AnnotationReview>> {
    let before = read_review(folder);
    let mut review = before.clone().unwrap_or_default();
    review.resolved = resolved;
    review.resolved_at = resolved.then(now);
    review.resolved_by = resolved.then(|| by.to_string());
    write_review(folder, Some(&review))?;
    Ok(before)
}

/// Adds a reply to an annotation; returns the review before.
pub fn add_annotation_reply(
    folder: &Path,
    author_name: &str,
    agent: bool,
    body: &str,
    link: Option<String>,
) -> Result<(AnnotationReviewReply, Option<AnnotationReview>)> {
    let body = body.trim();
    if body.is_empty() {
        return Err(Error::Invalid("the reply is empty".into()));
    }
    if body.chars().count() > 20_000 {
        return Err(Error::Invalid(
            "a reply has at most 20000 characters".into(),
        ));
    }
    let link = link.map(|l| l.trim().to_string()).filter(|l| !l.is_empty());
    if let Some(link) = &link
        && !(link.starts_with("https://") || link.starts_with("http://"))
    {
        return Err(Error::Invalid("the link must start with https://".into()));
    }
    let before = read_review(folder);
    let mut review = before.clone().unwrap_or_default();
    let reply = AnnotationReviewReply {
        id: uuid::Uuid::new_v4().to_string(),
        author_name: author_name.to_string(),
        agent,
        body: body.to_string(),
        link,
        created_at: now(),
    };
    review.replies.push(reply.clone());
    write_review(folder, Some(&review))?;
    Ok((reply, before))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connection_ids_are_plain_and_stable() {
        assert_eq!(connection_id("Claude Code"), "claude-code");
        assert_eq!(connection_id("  claude-ai / desktop "), "claude-ai-desktop");
        assert_eq!(connection_id("!!!"), "agent");
    }

    #[tokio::test]
    async fn undoing_an_addition_keeps_what_was_written_since() {
        let db = anlg_db_core::Db::connect_memory_plain().await.unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        let pool = db.pool();
        let connection = open_connection(pool, "claude", "Claude").await.unwrap();
        for (mine_first, mine_after) in [("Mine", ""), ("Mine", "Later"), ("", "Later")] {
            let note = crate::create_note(
                pool,
                crate::CreateNoteInput {
                    title: "Plan".into(),
                    markdown: Some(mine_first.into()),
                    folder_path: None,
                },
            )
            .await
            .unwrap();
            let before = note_snapshot(pool, &note.id).await.unwrap();
            crate::append_to_note(pool, &note.id, "From the agent\n\n- one")
                .await
                .unwrap();
            let after = note_snapshot(pool, &note.id).await.unwrap();
            let undo = undo_of_addition(before, after).unwrap();
            let id = log_activity(
                pool,
                &connection,
                "append_to_note",
                AgentActivityKind::Write,
                Some(&note.id),
                "",
                Some(&undo),
            )
            .await
            .unwrap();
            if !mine_after.is_empty() {
                crate::append_to_note(pool, &note.id, mine_after)
                    .await
                    .unwrap();
            }
            undo_activity(pool, Path::new(""), &id).await.unwrap();
            let left = crate::get_meeting(
                pool,
                crate::GetMeetingInput {
                    meeting_id: note.id,
                },
            )
            .await
            .unwrap()
            .note
            .map(|note| note.markdown)
            .unwrap_or_default();
            assert_eq!(
                left.split_whitespace().collect::<Vec<_>>(),
                [mine_first, mine_after]
                    .into_iter()
                    .filter(|text| !text.is_empty())
                    .collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn scope_reads_the_json_the_app_writes() {
        let scope: AgentScope = serde_json::from_str(
            r#"{"all_meetings":false,"folders":["Clients/Acme"],"tags":[],"annotations":true}"#,
        )
        .unwrap();
        assert_eq!(scope.meetings.folders, vec!["Clients/Acme"]);
        assert!(scope.annotations);
        assert!(!scope.write_notes);
    }

    #[test]
    fn reviews_record_replies_and_restore() {
        let dir = std::env::temp_dir().join(format!("anlg-review-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("a1")).unwrap();
        let folder = annotation_folder(&dir, "a1").unwrap();
        assert!(annotation_folder(&dir, "../a1").is_err());
        let (_, before) = add_annotation_reply(&folder, "Claude", true, "Fixed", None).unwrap();
        assert!(before.is_none());
        let before = set_annotation_resolved(&folder, true, "Claude").unwrap();
        let now = read_review(&folder).unwrap();
        assert!(now.resolved);
        assert_eq!(now.replies.len(), 1);
        write_review(&folder, before.as_ref()).unwrap();
        assert!(!read_review(&folder).unwrap().resolved);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
