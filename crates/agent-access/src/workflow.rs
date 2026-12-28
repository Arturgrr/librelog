//! What an agent connection may read, and the tools that turn meetings into
//! work: next steps, the context of a person or project, and what changed.
//!
//! The local MCP (the CLI) and the remote MCP (a Librelog server) both run
//! these on the app's own schema, so a connection behaves the same on both.

use std::collections::HashSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use specta::Type;
use sqlx::{Row, SqlitePool};

use crate::{Error, GetMeetingInput, MeetingListItem, Result, normalize_folder_path};

/// The meetings one connection reads. Every connection has one: either every
/// meeting, those in some folders or with some tags, or a single one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct MeetingScope {
    #[serde(default)]
    pub all_meetings: bool,
    /// Folder paths; a folder includes its subfolders. Only the notes whose
    /// main folder it is, unless it is in `whole_folders` too.
    #[serde(default)]
    pub folders: Vec<String>,
    /// Tags chosen before they became folders, compared without case: the
    /// notes that had the tag, while they stay in its folder.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Those of `folders` that include every note filed in them. Access given
    /// before tags became folders lacks this, as does what an older build
    /// writes, so neither grows without the person agreeing.
    #[serde(default)]
    pub whole_folders: Vec<String>,
    /// The id of the one meeting it reads. It wins over everything above, so a
    /// scope that names a meeting never reaches another one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub only_meeting: Option<String>,
}

impl MeetingScope {
    pub fn everything() -> Self {
        Self {
            all_meetings: true,
            ..Self::default()
        }
    }

    pub fn one(meeting_id: &str) -> Self {
        Self {
            only_meeting: Some(meeting_id.to_owned()),
            ..Self::default()
        }
    }

    /// Whether it reads every meeting there is.
    pub fn reads_all(&self) -> bool {
        self.all_meetings && self.only_meeting.is_none()
    }

    /// A scope that names nothing reads nothing.
    pub fn is_empty(&self) -> bool {
        if let Some(id) = &self.only_meeting {
            return id.is_empty();
        }
        !self.all_meetings && self.folders.is_empty() && self.tags.is_empty()
    }

    fn folders(&self) -> Vec<String> {
        if self.only_meeting.is_some() {
            return Vec::new();
        }
        self.folders
            .iter()
            .filter_map(|f| normalize_folder_path(f))
            .filter(|f| !f.is_empty())
            .collect()
    }

    /// Whether every note filed in `path` is in scope, and not only those
    /// whose main folder it is.
    fn covers_whole_folder(&self, path: &str) -> bool {
        Self {
            folders: self
                .folders
                .iter()
                .filter(|f| self.whole_folders.contains(f))
                .cloned()
                .collect(),
            ..Self::default()
        }
        .covers_folder(path)
    }

    /// Leaves out the folders an agent isn't told of. It may know the tags it
    /// was given.
    pub fn retain_folders(&self, folders: &mut Vec<String>) {
        folders.retain(|folder| {
            self.covers_folder(folder)
                || (self.only_meeting.is_none()
                    && self
                        .tags
                        .iter()
                        .any(|tag| anlg_db_app::folder_key(tag) == anlg_db_app::folder_key(folder)))
        });
    }

    /// Whether `path` is one of the scope's folders or inside one.
    pub fn covers_folder(&self, path: &str) -> bool {
        if self.reads_all() {
            return true;
        }
        let path = normalize_folder_path(path).unwrap_or_default();
        self.folders()
            .iter()
            .any(|f| path == *f || path.starts_with(&format!("{f}/")))
    }

    /// Whether a folder should be listed: it is in scope, or leads to one that is.
    pub fn shows_folder(&self, path: &str) -> bool {
        self.covers_folder(path)
            || self
                .folders()
                .iter()
                .any(|f| f.starts_with(&format!("{path}/")))
    }

    /// The meetings the scope reads; `None` when it reads every meeting.
    pub async fn meeting_ids(&self, pool: &SqlitePool) -> Result<Option<HashSet<String>>> {
        if let Some(id) = &self.only_meeting {
            return Ok(Some(HashSet::from([id.clone()])));
        }
        if self.all_meetings {
            return Ok(None);
        }
        let mut ids = HashSet::new();
        if !self.folders.is_empty() {
            for (id, folder, main) in meeting_folders(pool).await? {
                if self.covers_whole_folder(&folder) || (main && self.covers_folder(&folder)) {
                    ids.insert(id);
                }
            }
        }
        if !self.tags.is_empty() {
            let wanted: HashSet<String> =
                self.tags.iter().map(|t| t.trim().to_lowercase()).collect();
            ids.extend(
                meeting_tags(pool)
                    .await?
                    .into_iter()
                    .filter(|(_, name)| wanted.contains(&name.trim().to_lowercase()))
                    .map(|(id, _)| id),
            );
        }
        Ok(Some(ids))
    }

    pub async fn allows_meeting(&self, pool: &SqlitePool, meeting_id: &str) -> Result<bool> {
        Ok(self
            .meeting_ids(pool)
            .await?
            .is_none_or(|ids| ids.contains(meeting_id)))
    }

    /// Fails like a missing meeting, so an agent learns nothing outside its scope.
    pub async fn require_meeting(&self, pool: &SqlitePool, meeting_id: &str) -> Result<()> {
        if self.allows_meeting(pool, meeting_id).await? {
            Ok(())
        } else {
            Err(Error::NotFound(format!("meeting '{meeting_id}'")))
        }
    }

    /// Keeps the items whose meeting is in scope.
    pub async fn retain<T>(
        &self,
        pool: &SqlitePool,
        items: &mut Vec<T>,
        meeting_id: impl Fn(&T) -> &str,
    ) -> Result<()> {
        if let Some(ids) = self.meeting_ids(pool).await? {
            items.retain(|item| ids.contains(meeting_id(item)));
        }
        Ok(())
    }

    /// Where a new note may go: a folder in scope. Tags alone never allow writing.
    pub fn require_writable_folder(&self, folder: Option<&str>) -> Result<()> {
        let folder = folder.unwrap_or_default();
        if self.only_meeting.is_some() {
            return Err(Error::Invalid(
                "this connection reads one meeting and writes nowhere else".into(),
            ));
        }
        if self.all_meetings || (!folder.trim().is_empty() && self.covers_folder(folder)) {
            Ok(())
        } else {
            Err(Error::Invalid(format!(
                "this connection writes only in its folders: {}",
                self.folders().join(", ")
            )))
        }
    }
}

async fn tags_are_folders(pool: &SqlitePool) -> Result<bool> {
    anlg_db_app::tags_are_folders(pool)
        .await
        .map_err(database("look up the folders"))
}

/// Each meeting with each folder it is in, and whether it is its main one.
async fn meeting_folders(pool: &SqlitePool) -> Result<Vec<(String, String, bool)>> {
    let extra = if anlg_db_app::has_session_extra_folders(pool)
        .await
        .map_err(database("look up the folders"))?
    {
        " UNION ALL SELECT session_id, folder_path, 0 FROM session_extra_folders"
    } else {
        ""
    };
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT id, folder_path, 1 FROM sessions WHERE deleted_at IS NULL AND folder_path <> ''{extra}"
    )))
    .fetch_all(pool)
    .await
    .map_err(database("read the scope"))
}

/// Each meeting with each tag it was given. Once the tag is a folder, taking
/// the meeting out of it takes the tag off too.
async fn meeting_tags(pool: &SqlitePool) -> Result<Vec<(String, String)>> {
    let still_filed = if tags_are_folders(pool).await? {
        " AND (
            st.filed_at IS NULL OR st.updated_at > st.filed_at
            OR (t.folder_path IS NULL AND t.folder_deleted_at IS NULL)
            OR EXISTS (
              SELECT 1 FROM (
                SELECT folder_path AS path FROM sessions WHERE id = st.session_id
                UNION ALL
                SELECT folder_path FROM session_extra_folders WHERE session_id = st.session_id
              ) AS own
              WHERE own.path = t.folder_path
                OR substr(own.path, 1, length(t.folder_path) + 1) = t.folder_path || '/'
            )
          )"
    } else {
        ""
    };
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT st.session_id, t.name FROM session_tags st JOIN tags t ON t.id = st.tag_id
         WHERE st.deleted_at IS NULL AND t.deleted_at IS NULL{still_filed}"
    )))
    .fetch_all(pool)
    .await
    .map_err(database("read the scope"))
}

fn database(action: &'static str) -> impl Fn(sqlx::Error) -> Error {
    move |source| Error::Database { action, source }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct ListNextStepsInput {
    #[schemars(description = "open (default), done or all")]
    pub status: Option<String>,
    #[schemars(description = "Only the next steps of this meeting")]
    pub meeting_id: Option<String>,
    #[schemars(description = "Only next steps whose text contains this, without case")]
    pub query: Option<String>,
    #[schemars(description = "Maximum results; defaults to 50 and is capped at 200")]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct NextStep {
    pub id: String,
    pub meeting_id: String,
    pub meeting_title: String,
    pub text: String,
    /// `todo`, `in_progress` or `done`.
    pub status: String,
    pub assignee: Option<String>,
    pub due_at: Option<String>,
    pub completed_at: Option<String>,
    pub meeting_date: String,
    /// The folders of the meeting, its main one first, and the next step's
    /// own, as far as the connection covers them.
    #[serde(default)]
    pub folders: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct NextStepList {
    pub next_steps: Vec<NextStep>,
}

const NEXT_STEP_SELECT: &str =
    "SELECT a.id, a.session_id, s.title AS meeting_title, a.text, a.status,
       NULLIF(h.name, '') AS assignee, NULLIF(a.due_at, '') AS due_at, a.completed_at,
       COALESCE(NULLIF(s.started_at, ''), s.created_at) AS meeting_date
     FROM action_items a
     JOIN sessions s ON s.id = a.session_id AND s.deleted_at IS NULL AND s.sensitive = 0
     LEFT JOIN humans h ON h.id = a.assignee_human_id AND h.deleted_at IS NULL
     WHERE a.deleted_at IS NULL";

fn next_step(row: &sqlx::sqlite::SqliteRow) -> NextStep {
    NextStep {
        id: row.get("id"),
        meeting_id: row.get("session_id"),
        meeting_title: row.get("meeting_title"),
        text: row.get("text"),
        status: row.get("status"),
        assignee: row.get("assignee"),
        due_at: row.get("due_at"),
        completed_at: row.get("completed_at"),
        meeting_date: row.get("meeting_date"),
        folders: Vec::new(),
    }
}

/// Fills in the folders of each next step that the scope covers.
async fn add_folders(
    pool: &SqlitePool,
    scope: &MeetingScope,
    steps: &mut [NextStep],
) -> Result<()> {
    if !tags_are_folders(pool).await? {
        return Ok(());
    }
    for step in steps {
        let folders: Vec<String> = sqlx::query_scalar(
            "SELECT folder_path FROM (
               SELECT 0 AS place, folder_path FROM sessions WHERE id = ?1
               UNION ALL SELECT 1, folder_path FROM session_extra_folders WHERE session_id = ?1
               UNION ALL SELECT 2, folder_path FROM item_folders
                 WHERE item_type = 'task' AND item_id = ?2
             ) WHERE folder_path <> '' ORDER BY place, folder_path",
        )
        .bind(&step.meeting_id)
        .bind(&step.id)
        .fetch_all(pool)
        .await
        .map_err(database("read the next step's folders"))?;
        for folder in folders {
            if !step.folders.contains(&folder) {
                step.folders.push(folder);
            }
        }
        scope.retain_folders(&mut step.folders);
    }
    Ok(())
}

/// Next steps (action items) from meetings, newest meeting first.
pub async fn list_next_steps(
    pool: &SqlitePool,
    scope: &MeetingScope,
    input: ListNextStepsInput,
) -> Result<NextStepList> {
    let status = input.status.as_deref().unwrap_or("open");
    let status_sql = match status {
        "open" => " AND a.status <> 'done'",
        "done" => " AND a.status = 'done'",
        "all" => "",
        other => {
            return Err(Error::Invalid(format!(
                "status is open, done or all, not '{other}'"
            )));
        }
    };
    let limit = input.limit.unwrap_or(50).clamp(1, 200) as usize;
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
        "{NEXT_STEP_SELECT}{status_sql} AND (? IS NULL OR a.session_id = ?)
           AND (? IS NULL OR lower(a.text) LIKE '%' || lower(?) || '%')
         ORDER BY meeting_date DESC, a.source_order LIMIT 2000"
    )))
    .bind(&input.meeting_id)
    .bind(&input.meeting_id)
    .bind(&input.query)
    .bind(&input.query)
    .fetch_all(pool)
    .await
    .map_err(database("list next steps"))?;
    let mut steps: Vec<NextStep> = rows.iter().map(next_step).collect();
    scope.retain(pool, &mut steps, |s| &s.meeting_id).await?;
    steps.truncate(limit);
    add_folders(pool, scope, &mut steps).await?;
    Ok(NextStepList { next_steps: steps })
}

pub async fn get_next_step(pool: &SqlitePool, scope: &MeetingScope, id: &str) -> Result<NextStep> {
    let row = sqlx::query(sqlx::AssertSqlSafe(format!(
        "{NEXT_STEP_SELECT} AND a.id = ?"
    )))
    .bind(id)
    .fetch_optional(pool)
    .await
    .map_err(database("read the next step"))?
    .ok_or_else(|| Error::NotFound(format!("next step '{id}'")))?;
    let mut step = next_step(&row);
    add_folders(pool, scope, std::slice::from_mut(&mut step)).await?;
    scope
        .require_meeting(pool, &step.meeting_id)
        .await
        .map_err(|_| Error::NotFound(format!("next step '{id}'")))?;
    Ok(step)
}

/// Marks a next step done or open again, as the app's task list does.
pub async fn set_next_step_done(
    pool: &SqlitePool,
    scope: &MeetingScope,
    id: &str,
    done: bool,
) -> Result<NextStep> {
    get_next_step(pool, scope, id).await?;
    sqlx::query(
        "UPDATE action_items
         SET status = ?, completed_at = ?, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         WHERE id = ?",
    )
    .bind(if done { "done" } else { "todo" })
    .bind(done.then(chrono_now))
    .bind(id)
    .execute(pool)
    .await
    .map_err(database("update the next step"))?;
    get_next_step(pool, scope, id).await
}

fn chrono_now() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    iso_from_ms(now.as_millis() as i64)
}

/// `2026-12-21T10:00:00.000Z` from Unix milliseconds.
pub fn iso_from_ms(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let millis = ms.rem_euclid(1000);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if mo <= 2 { y + 1 } else { y };
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{m:02}:{s:02}.{millis:03}Z")
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct GetContextInput {
    #[schemars(description = "A person's name or email: meetings they took part in")]
    pub person: Option<String>,
    #[schemars(description = "A project's folder path: meetings in it and its subfolders")]
    pub folder_path: Option<String>,
    #[schemars(
        description = "The name of a tag, which is a folder now: meetings in it and its subfolders"
    )]
    pub tag: Option<String>,
    #[schemars(
        description = "Meetings to include, newest first; defaults to 10 and is capped at 30"
    )]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct ContextMeeting {
    #[serde(flatten)]
    pub meeting: MeetingListItem,
    /// The start of the meeting's first summary, when it has one.
    pub summary: Option<String>,
    pub participants: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct Context {
    /// What the context is about, as asked.
    pub subject: String,
    pub meetings: Vec<ContextMeeting>,
    /// Next steps still open from those meetings.
    pub open_next_steps: Vec<NextStep>,
    /// Total meetings found, before the limit.
    pub total_meetings: usize,
}

const SUMMARY_CHARS: usize = 1200;

/// Everything about a person or a project in one answer: their meetings with
/// summaries, newest first, and the next steps still open.
pub async fn get_context(
    pool: &SqlitePool,
    scope: &MeetingScope,
    input: GetContextInput,
) -> Result<Context> {
    let limit = input.limit.unwrap_or(10).clamp(1, 30) as usize;
    let mut subject = Vec::new();
    let mut ids: Option<HashSet<String>> = None;
    let narrow = |ids: &mut Option<HashSet<String>>, found: HashSet<String>| {
        *ids = Some(match ids.take() {
            Some(before) => before.intersection(&found).cloned().collect(),
            None => found,
        });
    };
    if let Some(person) = input
        .person
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
    {
        subject.push(format!("person: {person}"));
        let rows: Vec<String> = sqlx::query_scalar(
            "SELECT DISTINCT p.session_id FROM session_participants p
             LEFT JOIN humans h ON h.id = p.human_id
             WHERE p.deleted_at IS NULL AND (
               lower(p.display_name) LIKE '%' || lower(?1) || '%' OR lower(p.email) = lower(?1)
               OR lower(COALESCE(h.name, '')) LIKE '%' || lower(?1) || '%'
               OR lower(COALESCE(h.email, '')) = lower(?1))",
        )
        .bind(person)
        .fetch_all(pool)
        .await
        .map_err(database("find the person's meetings"))?;
        narrow(&mut ids, rows.into_iter().collect());
    }
    if let Some(folder) = input
        .folder_path
        .as_deref()
        .filter(|f| !f.trim().is_empty())
    {
        let folder = normalize_folder_path(folder)
            .ok_or_else(|| Error::Invalid(format!("invalid folder path '{folder}'")))?;
        subject.push(format!("folder: {folder}"));
        let only = MeetingScope {
            all_meetings: false,
            whole_folders: vec![folder.clone()],
            folders: vec![folder],
            ..Default::default()
        };
        narrow(&mut ids, only.meeting_ids(pool).await?.unwrap_or_default());
    }
    if let Some(tag) = input.tag.as_deref().filter(|t| !t.trim().is_empty()) {
        subject.push(format!("tag: {tag}"));
        let key = anlg_db_app::folder_key(tag);
        let folders = anlg_db_app::list_folder_paths(pool)
            .await
            .map_err(database("look up the folders"))?;
        let folders: Vec<String> = folders
            .into_iter()
            .filter(|folder| {
                let folder = anlg_db_app::folder_key(folder);
                folder == key || folder.starts_with(&format!("{key}/"))
            })
            .collect();
        let only = MeetingScope {
            whole_folders: folders.clone(),
            folders,
            tags: vec![tag.to_string()],
            ..Default::default()
        };
        narrow(&mut ids, only.meeting_ids(pool).await?.unwrap_or_default());
    }
    let Some(mut ids) = ids else {
        return Err(Error::Invalid(
            "name a person, a folder_path or a tag".into(),
        ));
    };
    if let Some(allowed) = scope.meeting_ids(pool).await? {
        ids.retain(|id| allowed.contains(id));
    }
    let mut meetings: Vec<(String, String)> = Vec::new();
    for id in &ids {
        let date: Option<String> = sqlx::query_scalar(
            "SELECT COALESCE(NULLIF(started_at, ''), created_at) FROM sessions
             WHERE id = ? AND deleted_at IS NULL AND sensitive = 0",
        )
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(database("read a meeting"))?;
        if let Some(date) = date {
            meetings.push((date, id.clone()));
        }
    }
    meetings.sort_by(|a, b| b.0.cmp(&a.0));
    let total_meetings = meetings.len();
    let mut out = Vec::new();
    for (_, id) in meetings.iter().take(limit) {
        let meeting = crate::get_meeting(
            pool,
            GetMeetingInput {
                meeting_id: id.clone(),
            },
        )
        .await?;
        let summary = meeting
            .summaries
            .iter()
            .map(|d| d.markdown.trim())
            .find(|m| !m.is_empty())
            .map(|m| m.chars().take(SUMMARY_CHARS).collect::<String>());
        out.push(ContextMeeting {
            participants: meeting
                .participants
                .iter()
                .map(|p| p.display_name.clone())
                .filter(|n| !n.is_empty())
                .collect(),
            summary,
            meeting: MeetingListItem {
                id: meeting.id,
                title: meeting.title,
                kind: meeting.kind,
                status: meeting.status,
                created_at: meeting.created_at,
                updated_at: meeting.updated_at,
                started_at: meeting.started_at,
                ended_at: meeting.ended_at,
                series_id: meeting.series_id,
                folder_path: meeting.folder_path,
            },
        });
    }
    let mut open_next_steps = list_next_steps(
        pool,
        scope,
        ListNextStepsInput {
            status: Some("open".into()),
            limit: Some(200),
            ..Default::default()
        },
    )
    .await?
    .next_steps;
    open_next_steps.retain(|s| ids.contains(&s.meeting_id));
    open_next_steps.truncate(50);
    Ok(Context {
        subject: subject.join(", "),
        meetings: out,
        open_next_steps,
        total_meetings,
    })
}

/// Meetings created or changed after `since` (ISO 8601), newest first.
pub async fn meetings_changed_since(
    pool: &SqlitePool,
    scope: &MeetingScope,
    since: &str,
    limit: u32,
) -> Result<Vec<MeetingListItem>> {
    let rows = sqlx::query_as::<_, anlg_db_app::SessionListItem>(
        "SELECT s.id, s.title, s.kind, s.status, s.created_at, s.updated_at, s.started_at, s.ended_at,
                s.series_id, s.folder_path
         FROM sessions s
         WHERE s.deleted_at IS NULL AND s.sensitive = 0 AND (
           s.updated_at > ?1
           OR EXISTS (SELECT 1 FROM session_documents d WHERE d.session_id = s.id AND d.updated_at > ?1)
           OR EXISTS (SELECT 1 FROM action_items a WHERE a.session_id = s.id AND a.updated_at > ?1))
         ORDER BY s.updated_at DESC LIMIT 1000",
    )
    .bind(since)
    .fetch_all(pool)
    .await
    .map_err(database("list changed meetings"))?;
    let mut items: Vec<MeetingListItem> = rows.into_iter().map(MeetingListItem::from).collect();
    scope.retain(pool, &mut items, |m| &m.id).await?;
    items.truncate(limit.clamp(1, 200) as usize);
    Ok(items)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_cover_their_subfolders_only() {
        let scope = MeetingScope {
            folders: vec!["Clients/Acme".into()],
            ..Default::default()
        };
        assert!(scope.covers_folder("Clients/Acme"));
        assert!(scope.covers_folder("Clients/Acme/Calls"));
        assert!(!scope.covers_folder("Clients/Acme2"));
        assert!(!scope.covers_folder("Clients"));
        assert!(scope.shows_folder("Clients"));
        assert!(!scope.shows_folder("Internal"));
        assert!(
            scope
                .require_writable_folder(Some("Clients/Acme/New"))
                .is_ok()
        );
        assert!(scope.require_writable_folder(None).is_err());
        assert!(
            MeetingScope::everything()
                .require_writable_folder(None)
                .is_ok()
        );
    }

    async fn reads(db: &anlg_db_core::Db, scope: serde_json::Value) -> Vec<String> {
        let scope: MeetingScope = serde_json::from_value(scope).unwrap();
        let mut ids: Vec<String> = scope
            .meeting_ids(db.pool())
            .await
            .unwrap()
            .unwrap()
            .into_iter()
            .collect();
        ids.sort();
        ids
    }

    #[tokio::test]
    async fn access_from_before_tags_were_folders_stays_as_it_was_until_widened() {
        let db = anlg_db_core::Db::connect_memory_plain().await.unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        sqlx::raw_sql(
            "INSERT INTO sessions (id, folder_path) VALUES
               ('filed', 'project'), ('tagged', ''), ('both', 'Elsewhere'), ('added', '');
             INSERT INTO tags (id, name) VALUES ('t1', 'project'), ('t2', 'project/x');
             INSERT INTO session_tags (id, session_id, tag_id) VALUES
               ('1', 'tagged', 't1'), ('2', 'both', 't1'), ('3', 'both', 't2');
             INSERT INTO agent_connections (id, name, enabled, scope_json, created_at, updated_at)
             VALUES ('old', 'Old', 1,
               '{\"folders\":[\"project\"],\"tags\":[\"project\"],\"whole_folders\":[]}', '', '');",
        )
        .execute(db.pool())
        .await
        .unwrap();
        anlg_db_app::file_tags_into_folders(db.pool())
            .await
            .unwrap();
        sqlx::raw_sql(
            "INSERT INTO session_extra_folders (session_id, folder_path)
             VALUES ('added', 'project')",
        )
        .execute(db.pool())
        .await
        .unwrap();

        let by_folder = serde_json::json!({ "folders": ["project"] });
        let by_tag = serde_json::json!({ "tags": ["Project"] });
        assert_eq!(reads(&db, by_folder).await, ["filed"]);
        assert_eq!(reads(&db, by_tag.clone()).await, ["both", "tagged"]);
        assert_eq!(
            reads(
                &db,
                serde_json::json!({ "folders": ["project"], "whole_folders": ["project"] })
            )
            .await,
            ["added", "both", "filed", "tagged"]
        );
        assert!(
            reads(&db, serde_json::json!({ "whole_folders": ["project"] }))
                .await
                .is_empty()
        );

        // An older build reads the tag by its name, which a rename keeps.
        let mut conn = db.pool().acquire().await.unwrap();
        anlg_db_app::move_folder(&mut conn, "project", "Client")
            .await
            .unwrap();
        drop(conn);
        let scope = crate::get_connection(db.pool(), "old")
            .await
            .unwrap()
            .meetings();
        assert_eq!(scope.folders, ["Client"]);
        assert_eq!(scope.tags, ["project"]);
        assert_eq!(reads(&db, by_tag.clone()).await, ["both", "tagged"]);

        sqlx::raw_sql("DELETE FROM session_extra_folders WHERE session_id = 'tagged'")
            .execute(db.pool())
            .await
            .unwrap();
        assert_eq!(reads(&db, by_tag.clone()).await, ["both"]);
        let mut conn = db.pool().acquire().await.unwrap();
        anlg_db_app::delete_folder(&mut conn, "Client")
            .await
            .unwrap();
        drop(conn);
        assert!(reads(&db, by_tag).await.is_empty());
    }

    #[tokio::test]
    async fn next_steps_name_only_the_folders_the_agent_was_given() {
        let db = anlg_db_core::Db::connect_memory_plain().await.unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        sqlx::raw_sql(
            "INSERT INTO sessions (id, folder_path) VALUES ('m', 'Clients/Acme');
             INSERT INTO session_extra_folders (session_id, folder_path) VALUES ('m', 'Layoffs');
             INSERT INTO action_items (id, session_id, text) VALUES ('a', 'm', 'Call');",
        )
        .execute(db.pool())
        .await
        .unwrap();
        let folders = async |scope: MeetingScope| {
            get_next_step(db.pool(), &scope, "a").await.unwrap().folders
        };
        assert_eq!(
            folders(MeetingScope {
                folders: vec!["Clients".into()],
                ..Default::default()
            })
            .await,
            ["Clients/Acme"]
        );
        assert_eq!(
            folders(MeetingScope::everything()).await,
            ["Clients/Acme", "Layoffs"]
        );
    }

    #[test]
    fn iso_dates() {
        assert_eq!(iso_from_ms(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso_from_ms(1_766_318_400_123), "2025-12-21T12:00:00.123Z");
    }
}
