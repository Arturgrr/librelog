use tauri::ipc::Channel;

use crate::{ExecuteProxyResult, ManagedState, QueryEvent, TransactionStatement};

#[tauri::command]
#[specta::specta]
pub(crate) async fn cleanup_recording_imports(
    state: tauri::State<'_, ManagedState>,
    vault_path: String,
) -> Result<(), String> {
    anlg_agent_access::cleanup_recording_imports(state.pool(), &vault_path)
        .await
        .map_err(|error| error.to_string())
}

/// What the watched folder held at its last scan.
#[derive(Default)]
pub(crate) struct WatchedFolder(tokio::sync::Mutex<anlg_agent_access::WatchedFolderState>);

/// Imports the audio files that settled in the watched folder since the last
/// scan, and returns how many imports it started.
#[tauri::command]
#[specta::specta]
pub(crate) async fn scan_watched_folder(
    state: tauri::State<'_, ManagedState>,
    watched: tauri::State<'_, WatchedFolder>,
    folder: String,
    extensions: Vec<String>,
    folder_path: Option<String>,
) -> Result<u32, String> {
    let mut seen = watched.0.lock().await;
    let scan = anlg_agent_access::WatchedFolderScan {
        folder,
        extensions: extensions
            .iter()
            .map(|extension| extension.trim().trim_start_matches('.').to_lowercase())
            .filter(|extension| !extension.is_empty())
            .collect(),
        folder_path,
    };
    anlg_agent_access::scan_watched_folder(state.pool(), &scan, &mut seen)
        .await
        .map(|started| started.len() as u32)
        .map_err(|error| error.to_string())
}

/// What became of one recording handed to the import queue.
#[derive(serde::Serialize, specta::Type)]
pub(crate) struct QueuedRecording {
    source: String,
    meeting_id: Option<String>,
    error: Option<String>,
}

/// Queues each recording as its own meeting; one bad file does not stop the
/// rest.
#[tauri::command]
#[specta::specta]
pub(crate) async fn import_recordings(
    state: tauri::State<'_, ManagedState>,
    file_paths: Vec<String>,
    folder_path: Option<String>,
) -> Result<Vec<QueuedRecording>, String> {
    let mut queued = Vec::with_capacity(file_paths.len());
    for file_path in file_paths {
        let result = anlg_agent_access::import_recording(
            state.pool(),
            anlg_agent_access::ImportRecordingInput {
                file_path: file_path.clone(),
                title: None,
                folder_path: folder_path.clone(),
                request_key: None,
            },
        )
        .await;
        queued.push(QueuedRecording {
            source: file_path,
            meeting_id: result.as_ref().ok().map(|job| job.meeting_id.clone()),
            error: result.err().map(|error| error.to_string()),
        });
    }
    Ok(queued)
}

/// Writes one base64 chunk of a recording dropped on the window; `first`
/// starts the file over.
#[tauri::command]
#[specta::specta]
pub(crate) async fn append_dropped_recording(
    upload_id: String,
    file_name: String,
    chunk: String,
    first: bool,
) -> Result<(), String> {
    let path = crate::dropped::upload_path(&crate::dropped::root(), &upload_id, &file_name)?;
    tokio::task::spawn_blocking(move || crate::dropped::append_chunk(&path, &chunk, first))
        .await
        .map_err(|error| error.to_string())?
}

/// Queues a dropped recording, written by `append_dropped_recording`, as its
/// own meeting, then removes the upload.
#[tauri::command]
#[specta::specta]
pub(crate) async fn import_dropped_recording(
    state: tauri::State<'_, ManagedState>,
    upload_id: String,
    file_name: String,
    folder_path: Option<String>,
) -> Result<QueuedRecording, String> {
    let path = crate::dropped::upload_path(&crate::dropped::root(), &upload_id, &file_name)?;
    let result = anlg_agent_access::import_recording(
        state.pool(),
        anlg_agent_access::ImportRecordingInput {
            file_path: path.to_string_lossy().into_owned(),
            title: None,
            folder_path,
            request_key: None,
        },
    )
    .await;
    crate::dropped::discard(&path);
    Ok(QueuedRecording {
        source: file_name,
        meeting_id: result.as_ref().ok().map(|job| job.meeting_id.clone()),
        error: result.err().map(|error| error.to_string()),
    })
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn import_recording_link(
    state: tauri::State<'_, ManagedState>,
    url: String,
    folder_path: Option<String>,
) -> Result<String, String> {
    anlg_agent_access::import_recording_link(
        state.pool(),
        anlg_agent_access::ImportRecordingLinkInput { url, folder_path },
    )
    .await
    .map(|job| job.meeting_id)
    .map_err(|error| error.to_string())
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn list_meetings(
    state: tauri::State<'_, ManagedState>,
    input: anlg_agent_access::ListMeetingsInput,
) -> Result<anlg_agent_access::MeetingPage, String> {
    anlg_agent_access::list_meetings(state.pool(), input)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn get_meeting(
    state: tauri::State<'_, ManagedState>,
    input: anlg_agent_access::GetMeetingInput,
) -> Result<anlg_agent_access::Meeting, String> {
    anlg_agent_access::get_meeting(state.pool(), input)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn get_meeting_transcript(
    state: tauri::State<'_, ManagedState>,
    input: anlg_agent_access::GetMeetingTranscriptInput,
) -> Result<anlg_agent_access::TranscriptPage, String> {
    anlg_agent_access::get_meeting_transcript(state.pool(), input)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn get_recurring_meeting_history(
    state: tauri::State<'_, ManagedState>,
    input: anlg_agent_access::GetRecurringMeetingHistoryInput,
) -> Result<anlg_agent_access::MeetingPage, String> {
    anlg_agent_access::get_recurring_meeting_history(state.pool(), input)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn execute(
    state: tauri::State<'_, ManagedState>,
    sql: String,
    params: Vec<serde_json::Value>,
) -> Result<Vec<serde_json::Value>, String> {
    state
        .execute(sql, params)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn execute_transaction(
    state: tauri::State<'_, ManagedState>,
    statements: Vec<TransactionStatement>,
) -> Result<Vec<u64>, String> {
    state
        .execute_transaction(statements)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn execute_proxy(
    state: tauri::State<'_, ManagedState>,
    sql: String,
    params: Vec<serde_json::Value>,
    method: String,
) -> Result<ExecuteProxyResult, String> {
    let method = method
        .parse::<anlg_db_execute::ProxyQueryMethod>()
        .map_err(|error| error.to_string())?;
    state
        .execute_proxy(sql, params, method)
        .await
        .map(|result| ExecuteProxyResult { rows: result.rows })
        .map_err(|error| error.to_string())
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn get_legacy_import_report(
    state: tauri::State<'_, ManagedState>,
) -> Result<crate::LegacyImportReport, String> {
    crate::import::get_legacy_import_report(state.pool())
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn get_legacy_cleanup_status(
    state: tauri::State<'_, ManagedState>,
) -> Result<crate::LegacyCleanupStatus, String> {
    crate::import::get_legacy_cleanup_status(state.pool())
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn cleanup_legacy_files(
    state: tauri::State<'_, ManagedState>,
) -> Result<crate::LegacyCleanupResult, String> {
    state
        .cleanup_legacy_files()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn run_legacy_import(
    state: tauri::State<'_, ManagedState>,
    dry_run: bool,
) -> Result<String, String> {
    state
        .rerun_legacy_import(dry_run)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn apply_session_ingest(
    state: tauri::State<'_, ManagedState>,
    workspace_id: String,
    envelope: serde_json::Value,
) -> Result<crate::SessionIngestApplyResult, String> {
    let envelope = match serde_json::from_value(envelope) {
        Ok(envelope) => envelope,
        Err(error) => {
            tracing::warn!(%workspace_id, %error, "rejected malformed session ingest envelope");
            return Ok(crate::SessionIngestApplyResult::Rejected);
        }
    };
    match anlg_session_ingest::apply_session_envelope(state.pool(), &workspace_id, &envelope).await
    {
        Ok(outcome) => Ok(match outcome {
            anlg_session_ingest::ApplyOutcome::Applied => crate::SessionIngestApplyResult::Applied,
            anlg_session_ingest::ApplyOutcome::AlreadyApplied => {
                crate::SessionIngestApplyResult::AlreadyApplied
            }
        }),
        Err(error) if error.is_retryable() => Err(error.to_string()),
        Err(error) => {
            tracing::warn!(%workspace_id, %error, "rejected permanent session ingest envelope");
            Ok(crate::SessionIngestApplyResult::Rejected)
        }
    }
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn subscribe<R: tauri::Runtime>(
    webview: tauri::Webview<R>,
    state: tauri::State<'_, ManagedState>,
    sql: String,
    params: Vec<serde_json::Value>,
    on_event: Channel<QueryEvent>,
) -> Result<anlg_db_reactive::SubscriptionRegistration, String> {
    state
        .subscribe(sql, params, state.query_channel(webview.label(), on_event))
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn unsubscribe(
    state: tauri::State<'_, ManagedState>,
    subscription_id: String,
) -> Result<(), String> {
    state
        .unsubscribe(&subscription_id)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
#[specta::specta]
pub(crate) fn get_startup_status(state: tauri::State<'_, ManagedState>) -> crate::StartupStatus {
    state.startup_status()
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn wait_until_ready(state: tauri::State<'_, ManagedState>) -> Result<(), String> {
    state
        .wait_until_ready()
        .await
        .map_err(|error| error.to_string())
}
