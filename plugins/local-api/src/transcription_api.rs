use anlg_local_api::transcription_api::{
    AnnotationRequestState, AppControlOutcome, DictationControlOutcome, MeetingStatus,
    TranscriptionApi, TranscriptionApiConfig, TranscriptionApiJobOutcome, TranscriptionApiModel,
    TranscriptionApiStatus,
    clips::{ClipError, ClipRange, may_leave},
};
use tauri::Manager;
use tauri_plugin_fs_sync::FsSyncPluginExt;

use crate::token;

/// The folder that holds the app's database, which the CLI already knows how
/// to find.
fn discovery_dir<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> Option<std::path::PathBuf> {
    let state = app.try_state::<tauri_plugin_db::ManagedState>()?;
    let filename = state.pool().connect_options().get_filename().to_path_buf();
    filename.parent().map(std::path::Path::to_path_buf)
}

#[tauri::command]
#[specta::specta]
pub async fn start_transcription_api<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    api: tauri::State<'_, TranscriptionApi>,
    config: TranscriptionApiConfig,
) -> Result<TranscriptionApiStatus, String> {
    let token = token::load_or_create(&app).await?;
    Ok(api.start(config, token, discovery_dir(&app)).await)
}

#[tauri::command]
#[specta::specta]
pub async fn stop_transcription_api(api: tauri::State<'_, TranscriptionApi>) -> Result<(), String> {
    api.stop().await;
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn transcription_api_status(
    api: tauri::State<'_, TranscriptionApi>,
) -> Result<TranscriptionApiStatus, String> {
    Ok(api.status().await)
}

#[tauri::command]
#[specta::specta]
pub async fn transcription_api_token<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<String, String> {
    token::load_or_create(&app).await
}

/// A new token, in use at once: callers holding the old one get 401.
#[tauri::command]
#[specta::specta]
pub async fn regenerate_transcription_api_token<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    api: tauri::State<'_, TranscriptionApi>,
) -> Result<String, String> {
    let token = token::regenerate(&app).await?;
    api.set_token(token.clone()).await;
    Ok(token)
}

#[tauri::command]
#[specta::specta]
pub async fn set_transcription_api_model(
    api: tauri::State<'_, TranscriptionApi>,
    model: Option<TranscriptionApiModel>,
) -> Result<(), String> {
    api.bridge.set_model(model);
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn complete_transcription_api_job(
    api: tauri::State<'_, TranscriptionApi>,
    id: String,
    outcome: TranscriptionApiJobOutcome,
) -> Result<bool, String> {
    Ok(api.bridge.complete(&id, outcome))
}

#[tauri::command]
#[specta::specta]
pub async fn complete_dictation_control(
    api: tauri::State<'_, TranscriptionApi>,
    id: String,
    outcome: DictationControlOutcome,
) -> Result<bool, String> {
    Ok(api.bridge.complete_control(&id, outcome))
}

#[tauri::command]
#[specta::specta]
pub async fn complete_app_control(
    api: tauri::State<'_, TranscriptionApi>,
    id: String,
    outcome: AppControlOutcome,
) -> Result<bool, String> {
    Ok(api.bridge.complete_app(&id, outcome))
}

#[tauri::command]
#[specta::specta]
pub async fn set_meeting_status(
    api: tauri::State<'_, TranscriptionApi>,
    status: MeetingStatus,
) -> Result<(), String> {
    api.set_meeting(status);
    Ok(())
}

/// Tells the agent that asked for an annotation where it stands. False when
/// nobody follows that request any more.
#[tauri::command]
#[specta::specta]
pub async fn set_annotation_request(
    api: tauri::State<'_, TranscriptionApi>,
    id: String,
    state: AnnotationRequestState,
) -> Result<bool, String> {
    Ok(api.bridge.set_annotation_request(&id, state))
}

pub(crate) async fn cut_clips(
    app: tauri::AppHandle,
    meeting_id: String,
    ranges: Vec<ClipRange>,
) -> Result<Vec<Vec<u8>>, ClipError> {
    let db = app
        .try_state::<tauri_plugin_db::ManagedState>()
        .ok_or(ClipError::Failed)?;
    if !may_leave(db.pool(), &meeting_id).await? {
        return Err(ClipError::NoMeeting);
    }
    let ranges = ranges
        .into_iter()
        .map(|range| (range.start_ms, range.end_ms))
        .collect();
    app.fs_sync()
        .session_audio_clips(&meeting_id, ranges)
        .await
        .map_err(ClipError::from)
}
