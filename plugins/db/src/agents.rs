//! The agents of the local MCP, for the app to scope, switch off and undo.

use std::path::{Path, PathBuf};

use anlg_agent_access::{
    AgentActivity, AgentConnection, AnnotationReview, ListAgentActivityInput, UpdateAgentConnection,
};

use crate::ManagedState;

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
