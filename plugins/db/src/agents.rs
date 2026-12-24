//! The agents of the local MCP, for the app to scope, switch off and undo.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anlg_agent_access::{
    AgentActivity, AgentConnection, AnnotationReview, ListAgentActivityInput, UpdateAgentConnection,
};

use crate::ManagedState;

const AGENT_POLL: Duration = Duration::from_secs(2);

/// Shows what agents write from their own process. The local API tells the
/// app at once when it is on; this notices it either way.
pub(crate) async fn follow_agent_writes(state: ManagedState) {
    let mut last: Option<(i64, String, String)> = None;
    loop {
        tokio::time::sleep(AGENT_POLL).await;
        let now: Result<(i64, String, String), _> = sqlx::query_as(
            "SELECT
               (SELECT COALESCE(MAX(rowid), 0) FROM agent_activity WHERE kind = 'write'),
               (SELECT COUNT(*) || COALESCE(MAX(last_used_at), '') FROM agent_connections),
               (SELECT COUNT(*) || COALESCE(MAX(updated_at), '') FROM live_agent_items)",
        )
        .fetch_one(state.pool())
        .await;
        // The tables are missing until the first migration ends.
        let Ok(now) = now else { continue };
        let Some(before) = last.replace(now.clone()) else {
            continue;
        };
        let mut tables: Vec<&str> = Vec::new();
        if before.0 != now.0 {
            tables.extend(anlg_agent_access::NOTE_TABLES);
            tables.extend(["agent_activity", "action_items"]);
        }
        if before.1 != now.1 {
            tables.push("agent_connections");
        }
        if before.2 != now.2 {
            tables.extend(anlg_agent_access::LIVE_ITEM_TABLES);
        }
        if !tables.is_empty() {
            let tables: Vec<String> = tables.into_iter().map(str::to_owned).collect();
            state.notify_external_change(&tables);
        }
    }
}

/// Adds what an agent proposed during a meeting to its note, or dismisses it.
#[tauri::command]
#[specta::specta]
pub(crate) async fn decide_live_item(
    state: tauri::State<'_, ManagedState>,
    id: String,
    add: bool,
) -> Result<anlg_agent_access::LiveItem, String> {
    anlg_agent_access::decide_live_item(state.pool(), &id, add)
        .await
        .map_err(text)
}

fn text(error: anlg_agent_access::Error) -> String {
    error.to_string()
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn list_agent_connections(
    state: tauri::State<'_, ManagedState>,
) -> Result<Vec<AgentConnection>, String> {
    anlg_agent_access::list_connections(state.pool())
        .await
        .map_err(text)
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn update_agent_connection(
    state: tauri::State<'_, ManagedState>,
    id: String,
    update: UpdateAgentConnection,
) -> Result<AgentConnection, String> {
    anlg_agent_access::update_connection(state.pool(), &id, update)
        .await
        .map_err(text)
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn delete_agent_connection(
    state: tauri::State<'_, ManagedState>,
    id: String,
) -> Result<(), String> {
    anlg_agent_access::delete_connection(state.pool(), &id)
        .await
        .map_err(text)
}

/// The connection that reads only this meeting, for the person to hand to an agent.
#[tauri::command]
#[specta::specta]
pub(crate) async fn connect_agent_to_meeting(
    state: tauri::State<'_, ManagedState>,
    meeting_id: String,
) -> Result<AgentConnection, String> {
    anlg_agent_access::connect_meeting(state.pool(), &meeting_id)
        .await
        .map_err(text)
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn list_agent_activity(
    state: tauri::State<'_, ManagedState>,
    input: ListAgentActivityInput,
) -> Result<Vec<AgentActivity>, String> {
    anlg_agent_access::list_activity(state.pool(), input)
        .await
        .map_err(text)
}

/// A meeting with its transcript, in Markdown, for the agent the person opens it with. A
/// sensitive meeting is not found, as for every agent.
#[tauri::command]
#[specta::specta]
pub(crate) async fn meeting_markdown(
    state: tauri::State<'_, ManagedState>,
    meeting_id: String,
) -> Result<String, String> {
    anlg_agent_access::get_meeting_export(state.pool(), meeting_id)
        .await
        .map(|export| export.to_markdown())
        .map_err(text)
}

/// Puts back what an agent changed. `annotations_dir` is where the
/// annotations are kept, as the annotate plugin gives it.
#[tauri::command]
#[specta::specta]
pub(crate) async fn undo_agent_activity(
    state: tauri::State<'_, ManagedState>,
    id: String,
    annotations_dir: String,
) -> Result<(), String> {
    anlg_agent_access::undo_activity(state.pool(), Path::new(&annotations_dir), &id)
        .await
        .map_err(text)
}

/// An annotation's own folder, and nothing else on the disk.
fn bundle(dir: &str) -> Result<PathBuf, String> {
    let dir = PathBuf::from(dir);
    if dir.join("annotation.json").is_file() {
        Ok(dir)
    } else {
        Err("This annotation is no longer on this computer.".into())
    }
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn annotation_review(dir: String) -> Result<AnnotationReview, String> {
    Ok(anlg_agent_access::read_review(&bundle(&dir)?).unwrap_or_default())
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn reply_annotation(
    dir: String,
    author_name: String,
    body: String,
) -> Result<AnnotationReview, String> {
    let dir = bundle(&dir)?;
    anlg_agent_access::add_annotation_reply(&dir, &author_name, false, &body, None)
        .map_err(text)?;
    Ok(anlg_agent_access::read_review(&dir).unwrap_or_default())
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn resolve_annotation(
    dir: String,
    author_name: String,
    resolved: bool,
) -> Result<AnnotationReview, String> {
    let dir = bundle(&dir)?;
    anlg_agent_access::set_annotation_resolved(&dir, resolved, &author_name).map_err(text)?;
    Ok(anlg_agent_access::read_review(&dir).unwrap_or_default())
}
