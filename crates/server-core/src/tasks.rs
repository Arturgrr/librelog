//! Work that follows a change or runs on a clock: the readable copy of plain
//! spaces, their search index, webhooks and destinations, audio retention,
//! version pruning and expired uploads.

use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use anlg_server_protocol::{SyncChange, WebhookEvent};
use serde_json::{Value, json};
use sqlx::Row;

use crate::util::now_ms;
use crate::{AppState, Result};

fn busy() -> &'static Mutex<HashSet<String>> {
    static BUSY: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    BUSY.get_or_init(Mutex::default)
}

/// After a push to a plain space: update its copy, index it, tell webhooks
/// and destinations. Runs in the background so the push answers at once.
pub fn space_changed(state: &AppState, space_id: &str, changes: &[SyncChange]) {
    let sessions: Vec<(String, Option<Value>)> = changes
        .iter()
        .filter(|c| c.table.as_deref() == Some("sessions"))
        .filter_map(|c| {
            Some((
                c.row_id.clone()?,
                (!c.deleted)
                    .then(|| serde_json::from_str(&c.payload).ok())
                    .flatten(),
            ))
        })
        .collect();
    let state = state.clone();
    let space_id = space_id.to_string();
    tokio::spawn(async move {
        if let Err(error) = after_change(&state, &space_id, sessions).await {
            tracing::warn!(%error, space = space_id, "follow-up of a push failed");
        }
    });
}

async fn after_change(
    state: &AppState,
    space_id: &str,
    sessions: Vec<(String, Option<Value>)>,
) -> Result<()> {
    state.replicas.catch_up(state, space_id).await?;
    let owner: String = sqlx::query_scalar("SELECT owner_user_id FROM spaces WHERE id = $1")
        .bind(space_id)
        .fetch_one(state.db.pool())
        .await?;
    for (session_id, row) in sessions {
        crate::webhooks::emit(
            state,
            &owner,
            Some(space_id),
            WebhookEvent::NoteChanged,
            json!({ "spaceId": space_id, "noteId": session_id, "deleted": row.is_none() }),
        )
        .await;
        let ended = row
            .as_ref()
            .and_then(|r| r.get("ended_at"))
            .and_then(Value::as_str)
            .is_some_and(|e| !e.is_empty());
        if ended && !ended_before(state, space_id, &session_id).await? {
            crate::webhooks::emit(
                state,
                &owner,
                Some(space_id),
                WebhookEvent::MeetingEnded,
                json!({
                    "spaceId": space_id,
                    "noteId": session_id,
                    "title": row.as_ref().and_then(|r| r.get("title")).cloned().unwrap_or_default(),
                }),
            )
            .await;
        }
    }
    let key = format!("index:{space_id}");
    if busy().lock().unwrap().insert(key.clone()) {
        let result = crate::routes::jobs::index_space(state, space_id).await;
        busy().lock().unwrap().remove(&key);
        if let Err(error) = result {
            tracing::debug!(%error, "search index skipped");
        }
    }
    run_destinations(state, space_id, None).await?;
    Ok(())
}

/// Whether an earlier version of the session already had an end time.
async fn ended_before(state: &AppState, space_id: &str, session_id: &str) -> Result<bool> {
    let payloads: Vec<String> = sqlx::query_scalar(
        "SELECT payload FROM changes WHERE space_id = $1 AND record_id = $2 AND deleted = 0
         ORDER BY seq DESC LIMIT 2",
    )
    .bind(space_id)
    .bind(anlg_server_sync::plain_record_id("sessions", session_id))
    .fetch_all(state.db.pool())
    .await?;
    Ok(payloads.get(1).is_some_and(|p| {
        serde_json::from_str::<Value>(p)
            .ok()
            .and_then(|v| {
                v.get("ended_at")
                    .and_then(Value::as_str)
                    .map(|e| !e.is_empty())
            })
            .unwrap_or(false)
    }))
}

/// Sends changed meetings to the space's Obsidian folders and Notion pages.
pub async fn run_destinations(state: &AppState, space_id: &str, only: Option<&str>) -> Result<()> {
    let rows = sqlx::query(
        "SELECT id, kind, config, state, last_run_at FROM destinations
         WHERE space_id = $1 AND enabled = 1 AND kind <> 'calendar' AND ($2 IS NULL OR id = $2)",
    )
    .bind(space_id)
    .bind(only)
    .fetch_all(state.db.pool())
    .await?;
    if rows.is_empty() {
        return Ok(());
    }
    let replica = state.replicas.get(space_id).await?;
    for row in rows {
        let id: String = row.get("id");
        let kind: String = row.get("kind");
        let config: String = row.get("config");
        let config: Value = serde_json::from_str(&config).unwrap_or_default();
        let saved: String = row.get("state");
        let mut sent: serde_json::Map<String, Value> =
            serde_json::from_str(&saved).unwrap_or_default();
        let since: String = sent
            .get("$since")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let changed: Vec<(String, String)> = sqlx::query_as(
            "SELECT id, updated_at FROM sessions
             WHERE deleted_at IS NULL AND trashed_at IS NULL AND sensitive = 0 AND updated_at > ?
             ORDER BY updated_at LIMIT 200",
        )
        .bind(&since)
        .fetch_all(replica.pool())
        .await?;
        let mut error = None;
        for (session_id, updated_at) in &changed {
            let export =
                match anlg_agent_access::get_meeting_export(replica.pool(), session_id.clone())
                    .await
                {
                    Ok(export) => export,
                    Err(e) => {
                        error = Some(e.to_string());
                        continue;
                    }
                };
            let result = match kind.as_str() {
                "obsidian" => write_obsidian(&config, &export).await,
                "notion" => {
                    let page = sent
                        .get(session_id)
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    match send_notion(state, &config, &export, page.as_deref()).await {
                        Ok(page) => {
                            sent.insert(session_id.clone(), Value::String(page));
                            Ok(())
                        }
                        Err(e) => Err(e),
                    }
                }
                _ => Ok(()),
            };
            match result {
                Ok(()) => {
                    sent.insert("$since".into(), Value::String(updated_at.clone()));
                }
                Err(e) => {
                    error = Some(e);
                    break;
                }
            }
        }
        sqlx::query(
            "UPDATE destinations SET state = $1, last_run_at = $2, last_error = $3 WHERE id = $4",
        )
        .bind(Value::Object(sent).to_string())
        .bind(now_ms())
        .bind(&error)
        .bind(&id)
        .execute(state.db.pool())
        .await?;
        if let Some(error) = error {
            state
                .db
                .record_error(&format!("destination {kind}"), &error)
                .await;
        }
    }
    Ok(())
}

fn safe_file_name(title: &str, id: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| {
            if "/\\:*?\"<>|".contains(c) || c.is_control() {
                '-'
            } else {
                c
            }
        })
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').to_string();
    let short: String = id.chars().take(8).collect();
    if cleaned.is_empty() {
        format!("Meeting {short}.md")
    } else {
        format!(
            "{} ({short}).md",
            cleaned.chars().take(120).collect::<String>()
        )
    }
}

async fn write_obsidian(
    config: &Value,
    export: &anlg_agent_access::MeetingExport,
) -> std::result::Result<(), String> {
    let root = config
        .get("folder")
        .and_then(Value::as_str)
        .ok_or("no folder")?;
    let root = std::path::Path::new(root);
    let mut dir = root.to_path_buf();
    if let Some(folder) = &export.meeting.folder_path {
        for part in folder
            .split('/')
            .filter(|p| !p.is_empty() && *p != ".." && *p != ".")
        {
            dir.push(part);
        }
    }
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| e.to_string())?;
    let path = dir.join(safe_file_name(&export.meeting.title, &export.meeting.id));
    tokio::fs::write(&path, export.to_markdown_with_frontmatter())
        .await
        .map_err(|e| e.to_string())
}

/// Creates or replaces a Notion page under the configured parent.
async fn send_notion(
    state: &AppState,
    config: &Value,
    export: &anlg_agent_access::MeetingExport,
    existing: Option<&str>,
) -> std::result::Result<String, String> {
    let token = config
        .get("token")
        .and_then(Value::as_str)
        .ok_or("no token")?;
    let parent = config
        .get("parentPageId")
        .and_then(Value::as_str)
        .ok_or("no parent page")?;
    let markdown = export.to_markdown();
    let blocks: Vec<Value> = markdown
        .split("\n\n")
        .filter(|p| !p.trim().is_empty())
        .take(95)
        .flat_map(|paragraph| {
            paragraph
                .chars()
                .collect::<Vec<_>>()
                .chunks(1900)
                .map(|chunk| {
                    let text: String = chunk.iter().collect();
                    json!({
                        "object": "block",
                        "type": "paragraph",
                        "paragraph": { "rich_text": [{ "type": "text", "text": { "content": text } }] }
                    })
                })
                .collect::<Vec<_>>()
        })
        .take(100)
        .collect();
    let title = if export.meeting.title.trim().is_empty() {
        "Meeting".to_string()
    } else {
        export.meeting.title.clone()
    };
    let notion = |method: reqwest::Method, path: &str| {
        state
            .http
            .request(method, format!("https://api.notion.com/v1/{path}"))
            .bearer_auth(token)
            .header("Notion-Version", "2022-06-28")
    };
    if let Some(page) = existing {
        let _ = notion(reqwest::Method::PATCH, &format!("pages/{page}"))
            .json(&json!({ "archived": true }))
            .send()
            .await;
    }
    let response = notion(reqwest::Method::POST, "pages")
        .json(&json!({
            "parent": { "page_id": parent },
            "properties": { "title": { "title": [{ "text": { "content": title } }] } },
            "children": blocks,
        }))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!(
            "Notion answered {}: {}",
            response.status(),
            response
                .text()
                .await
                .unwrap_or_default()
                .chars()
                .take(300)
                .collect::<String>()
        ));
    }
    let body: Value = response.json().await.map_err(|e| e.to_string())?;
    body.get("id")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| "Notion gave no page id".to_string())
}

pub fn spawn(state: AppState) {
    tokio::spawn(async move {
        if let Ok(count) = crate::jobs::requeue_interrupted(&state).await
            && count > 0
        {
            tracing::info!(count, "requeued jobs a restart interrupted");
        }
        let mut tick = tokio::time::interval(Duration::from_secs(10 * 60));
        loop {
            tick.tick().await;
            if let Err(error) = housekeeping(&state).await {
                tracing::warn!(%error, "housekeeping failed");
            }
        }
    });
}

pub async fn housekeeping(state: &AppState) -> Result<()> {
    let settings = state.settings().await?;
    let now = now_ms();

    if let Some(days) = settings.audio_retention_days {
        let cutoff = now - days * 24 * 60 * 60 * 1000;
        let old: Vec<String> =
            sqlx::query_scalar("SELECT id FROM files WHERE kind = 'audio' AND created_at < $1")
                .bind(cutoff)
                .fetch_all(state.db.pool())
                .await?;
        for id in old {
            crate::routes::files::delete_file(state, &id).await?;
        }
    }

    let abandoned: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM files WHERE status = 'uploading' AND expires_at IS NOT NULL AND expires_at < $1",
    )
    .bind(now)
    .fetch_all(state.db.pool())
    .await?;
    for id in abandoned {
        crate::routes::files::delete_file(state, &id).await?;
    }

    crate::routes::sync::prune_versions(state, settings.version_retention).await?;

    for table in ["pairing_codes", "oauth_requests", "login_codes"] {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE expires_at < $1"
        )))
        .bind(now - 24 * 60 * 60 * 1000)
        .execute(state.db.pool())
        .await?;
    }
    sqlx::query(
        "DELETE FROM webhook_deliveries WHERE created_at < $1 AND (delivered_at IS NOT NULL OR next_attempt_at IS NULL)",
    )
    .bind(now - 30 * 24 * 60 * 60 * 1000)
    .execute(state.db.pool())
    .await?;

    crate::publish::expire(state).await?;

    if let Err(error) = crate::backup::scheduled(state).await {
        tracing::warn!(%error, "the daily backup failed");
        state.db.record_error("backup", &error.message).await;
    }

    let spaces: Vec<String> =
        sqlx::query_scalar("SELECT id FROM spaces WHERE encrypted = 0 AND deleted_at IS NULL")
            .fetch_all(state.db.pool())
            .await?;
    for space_id in spaces {
        if let Err(error) = state.replicas.catch_up(state, &space_id).await {
            tracing::warn!(%error, space = space_id, "copy catch-up failed");
            continue;
        }
        let _ = crate::routes::jobs::index_space(state, &space_id).await;
    }
    Ok(())
}
