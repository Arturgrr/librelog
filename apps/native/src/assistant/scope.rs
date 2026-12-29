use std::collections::HashSet;

use anlg_db_core::Db;
use chrono::{DateTime, Days, Local, NaiveTime, SecondsFormat, TimeZone as _, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::store::{folders, locked_notes};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScopeNote {
    pub id: String,
    #[serde(default)]
    pub title: String,
}

/// ISO times; `to` is the first one outside.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Range {
    pub from: String,
    pub to: String,
}

impl Range {
    /// The last days, through the end of today.
    pub fn last_days(days: u64) -> Self {
        let tomorrow = Local::now().date_naive() + Days::new(1);
        Self::between(tomorrow - Days::new(days), tomorrow)
    }

    /// From the start of a day until the start of another.
    pub fn between(from: chrono::NaiveDate, to: chrono::NaiveDate) -> Self {
        let start = |day: chrono::NaiveDate| {
            let start = day.and_time(NaiveTime::MIN);
            Local
                .from_local_datetime(&start)
                .earliest()
                .map_or_else(|| start.and_utc(), |start| start.with_timezone(&Utc))
                .to_rfc3339_opts(SecondsFormat::Millis, true)
        };
        Self {
            from: start(from),
            to: start(to),
        }
    }

    pub fn days(&self) -> Option<(chrono::NaiveDate, chrono::NaiveDate)> {
        let day = |time: &str| {
            let time = DateTime::parse_from_rfc3339(time).ok()?;
            Some(time.with_timezone(&Local).date_naive())
        };
        Some((day(&self.from)?, day(&self.to)? - Days::new(1)))
    }
}

/// The meetings a question may read: the chosen ones and the ones in the chosen
/// folders, within the time when there is one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct QuestionScope {
    pub meetings: Vec<ScopeNote>,
    pub folders: Vec<String>,
    /// Only on questions from when notes had tags besides folders.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    pub range: Option<Range>,
}

impl QuestionScope {
    pub fn is_empty(&self) -> bool {
        self.meetings.is_empty()
            && self.folders.is_empty()
            && self.tags.is_empty()
            && self.range.is_none()
    }

    /// After a folder moved or was deleted. The last thing that narrows it stays
    /// even without its folder, or the question would reach every meeting.
    pub fn follow_folder(&mut self, from: &str, to: Option<&str>) {
        let mut next: Vec<String> = Vec::new();
        for path in &self.folders {
            if let Some(path) = folders::moved(path, from, to)
                && !next.contains(&path)
            {
                next.push(path);
            }
        }
        if !next.is_empty() || !self.meetings.is_empty() {
            self.folders = next;
        }
    }

    async fn load(&self, db: &Db) -> anyhow::Result<HashSet<String>> {
        let known = if self.tags.is_empty() {
            Vec::new()
        } else {
            anlg_db_app::list_folder_paths(db.pool()).await?
        };
        // One that names no folder stays, so the scope never opens up.
        let folders: Vec<&str> = self
            .folders
            .iter()
            .chain(self.tags.iter().map(|tag| {
                known
                    .iter()
                    .find(|path| path.to_lowercase() == tag.to_lowercase())
                    .unwrap_or(tag)
            }))
            .map(String::as_str)
            .collect();
        let ids: Vec<&str> = self.meetings.iter().map(|it| &*it.id).collect();
        let range = self.range.as_ref();
        let found: Vec<String> = sqlx::query_scalar(
            "SELECT id FROM sessions
             WHERE deleted_at IS NULL AND sensitive = 0
               AND (?1
                 OR id IN (SELECT value FROM json_each(?2))
                 OR EXISTS (
                   SELECT 1 FROM json_each(?3) AS folder
                   JOIN (
                     SELECT sessions.folder_path AS path UNION ALL
                     SELECT extra.folder_path FROM session_extra_folders AS extra
                     WHERE extra.session_id = sessions.id) AS own
                   ON own.path = folder.value
                     OR substr(own.path, 1, length(folder.value) + 1) = folder.value || '/'))
               AND (?4 IS NULL OR COALESCE(NULLIF(started_at, ''), created_at) >= ?4)
               AND (?5 IS NULL OR COALESCE(NULLIF(started_at, ''), created_at) < ?5)",
        )
        .bind(ids.is_empty() && folders.is_empty())
        .bind(json!(ids).to_string())
        .bind(json!(folders).to_string())
        .bind(range.map(|range| &range.from))
        .bind(range.map(|range| &range.to))
        .fetch_all(db.pool())
        .await?;
        Ok(found.into_iter().collect())
    }

    /// What the model is told about it, beside the question.
    pub fn describe(&self, count: usize) -> String {
        let mut parts = Vec::new();
        if !self.meetings.is_empty() {
            let names: Vec<_> = self
                .meetings
                .iter()
                .map(|note| {
                    let title = if note.title.is_empty() {
                        "Untitled"
                    } else {
                        &note.title
                    };
                    format!("{title} ({})", note.id)
                })
                .collect();
            parts.push(format!("meetings: {}", names.join(", ")));
        }
        let folders: Vec<_> = self.folders.iter().chain(&self.tags).cloned().collect();
        if !folders.is_empty() {
            parts.push(format!("folders: {}", folders.join(", ")));
        }
        if let Some(range) = &self.range {
            parts.push(format!("from {} until {}", range.from, range.to));
        }
        format!(
            "<question_scope>\nThe user limited this question to {}.\n\
             {count} meetings match. Answer only from them; the tools only return these meetings.\n\
             </question_scope>",
            parts.join("; "),
        )
    }
}

/// Which notes a question may read.
#[derive(Clone, Debug, Default)]
pub struct Reach {
    /// The ones the person limited it to.
    allowed: Option<HashSet<String>>,
    /// Locked, and not opened since the app started.
    closed: HashSet<String>,
}

pub const OUTSIDE: &str = "That meeting is outside the meetings chosen for this question.";
pub const LOCKED: &str =
    "That meeting is locked. The user has to open it in the app before it can be read.";

impl Reach {
    pub async fn load(
        db: &Db,
        scope: Option<&QuestionScope>,
        opened: &HashSet<String>,
    ) -> anyhow::Result<Self> {
        let mut closed = locked_notes(db).await?;
        closed.retain(|note| !opened.contains(note));
        let allowed = match scope.filter(|scope| !scope.is_empty()) {
            Some(scope) => Some(
                scope
                    .load(db)
                    .await?
                    .into_iter()
                    .filter(|note| !closed.contains(note))
                    .collect(),
            ),
            None => None,
        };
        Ok(Self { allowed, closed })
    }

    pub fn allowed(&self) -> Option<&HashSet<String>> {
        self.allowed.as_ref()
    }

    pub fn is_limited(&self) -> bool {
        self.allowed.is_some()
    }

    pub fn has(&self, note: &str) -> bool {
        self.refusal(note).is_none()
    }

    pub fn refusal(&self, note: &str) -> Option<&'static str> {
        if self.closed.contains(note) {
            Some(LOCKED)
        } else if self.allowed.as_ref().is_some_and(|it| !it.contains(note)) {
            Some(OUTSIDE)
        } else {
            None
        }
    }

    /// Leaves out of a tool's lists the meetings that may not be read.
    pub fn filter(&self, output: &mut Map<String, Value>, limit: Option<usize>) {
        for list in ["meetings", "results"] {
            let Some(items) = output.get_mut(list).and_then(Value::as_array_mut) else {
                continue;
            };
            items.retain(|item| {
                let id = item["meeting_id"].as_str().or(item["id"].as_str());
                id.is_none_or(|id| self.has(id))
            });
            if let Some(limit) = limit {
                items.truncate(limit);
            }
        }
    }
}
