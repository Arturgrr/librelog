//! What was on the shared screen of a meeting: the descriptions a vision model wrote of the
//! pictures the desktop app kept, with their times.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use specta::Type;
use sqlx::SqlitePool;

use crate::{Error, Pagination, Result, pagination};

pub const DEFAULT_SCREENS_LIMIT: u32 = 50;
pub const MAX_SCREENS_LIMIT: u32 = 200;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct MeetingScreensInput {
    #[schemars(description = "Librelog meeting id; the meeting being recorded now when omitted")]
    pub meeting_id: Option<String>,
    #[schemars(description = "Number of screens to skip; defaults to 0")]
    pub offset: Option<u32>,
    #[schemars(description = "Maximum screens; defaults to 50 and is capped at 200")]
    #[schemars(range(min = 1, max = 200))]
    pub limit: Option<u32>,
}

/// One picture of what was shared, as its model described it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct MeetingScreen {
    /// When it was on screen (RFC 3339).
    pub captured_at: String,
    /// Null while it has no description yet, or when describing screens was off.
    pub description: Option<String>,
    /// The model that described it, as `provider/model`.
    pub model: Option<String>,
    /// The call app it was shared in.
    pub platform: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct MeetingScreens {
    pub meeting_id: String,
    pub screens: Vec<MeetingScreen>,
    pub pagination: Pagination,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Stored {
    captured_at: String,
    platform: Option<String>,
    description: Option<StoredDescription>,
}

#[derive(Deserialize)]
struct StoredDescription {
    text: String,
    model: Option<String>,
}

/// The meeting asked for, or the one being recorded; a sensitive one is not found.
pub(crate) async fn find_meeting(pool: &SqlitePool, meeting_id: Option<String>) -> Result<String> {
    Ok(match meeting_id {
        Some(meeting_id) => anlg_db_app::get_session(pool, &meeting_id)
            .await
            .map_err(|source| Error::Database {
                action: "load meeting",
                source,
            })?
            .filter(|session| session.sensitive == 0)
            .map(|session| session.id)
            .ok_or_else(|| Error::NotFound(format!("meeting '{meeting_id}'")))?,
        None => crate::live::recording_meeting(pool)
            .await?
            .ok_or_else(|| Error::NotFound("meeting being recorded".to_string()))?,
    })
}

/// The screens kept of a meeting, oldest first. A sensitive meeting is not found.
pub async fn meeting_screens(
    pool: &SqlitePool,
    input: MeetingScreensInput,
) -> Result<MeetingScreens> {
    let limit = input
        .limit
        .unwrap_or(DEFAULT_SCREENS_LIMIT)
        .clamp(1, MAX_SCREENS_LIMIT);
    let offset = input.offset.unwrap_or(0);
    let meeting_id = find_meeting(pool, input.meeting_id).await?;
    let screens = anlg_db_app::list_session_documents(pool, &meeting_id)
        .await
        .map_err(|source| Error::Database {
            action: "load meeting screens",
            source,
        })?
        .into_iter()
        .filter(|document| document.kind == "meeting_screen")
        .filter_map(|document| serde_json::from_str::<Stored>(&document.body).ok())
        .map(|stored| {
            let described = stored
                .description
                .filter(|described| !described.text.trim().is_empty());
            MeetingScreen {
                captured_at: stored.captured_at,
                platform: stored.platform,
                model: described.as_ref().and_then(|it| it.model.clone()),
                description: described.map(|it| it.text),
            }
        })
        .collect::<Vec<_>>();
    let total = screens.len();
    let page = screens
        .into_iter()
        .skip(offset as usize)
        .take(limit as usize)
        .collect::<Vec<_>>();
    let has_more = (offset as usize).saturating_add(page.len()) < total;
    Ok(MeetingScreens {
        meeting_id,
        pagination: pagination(offset, limit, page.len(), Some(total), has_more),
        screens: page,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn screens_are_paged_with_their_descriptions_and_a_sensitive_meeting_is_not_found() {
        let db = anlg_db_core::Db::connect_memory_plain().await.unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        sqlx::raw_sql(
            r#"INSERT INTO sessions (id, title, sensitive) VALUES ('open', 'Open', 0), ('secret', 'Secret', 1);
             INSERT INTO session_documents (id, session_id, kind, body_format, body, sort_order) VALUES
               ('a', 'open', 'meeting_screen', 'json', '{"attachmentId":"a.jpg","platform":"zoom","capturedAt":"2026-12-23T10:00:00Z"}', 1),
               ('b', 'open', 'meeting_screen', 'json', '{"attachmentId":"b.jpg","platform":null,"capturedAt":"2026-12-23T10:01:00Z","description":{"text":"A chart","model":"ollama/gemma3"}}', 2),
               ('c', 'secret', 'meeting_screen', 'json', '{"capturedAt":"2026-12-23T10:00:00Z"}', 1);"#,
        )
        .execute(db.pool())
        .await
        .unwrap();
        let read = |id: &str, offset| {
            let input = MeetingScreensInput {
                meeting_id: Some(id.into()),
                offset: Some(offset),
                limit: Some(1),
            };
            let pool = db.pool().clone();
            async move { meeting_screens(&pool, input).await }
        };
        let first = read("open", 0).await.unwrap();
        assert_eq!(first.screens[0].description, None);
        assert_eq!(first.pagination.next_offset, Some(1));
        let second = read("open", 1).await.unwrap();
        assert_eq!(second.screens[0].description.as_deref(), Some("A chart"));
        assert_eq!(second.pagination.next_offset, None);
        assert!(matches!(read("secret", 0).await, Err(Error::NotFound(_))));
    }
}
