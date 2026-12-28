use std::path::Path;
use std::sync::Arc;

use anlg_capture_engine::{
    AnnotationCard, AreaChoice, AreaFrame, CaptureEntry, CaptureOutcome, CaptureStatus, Error,
    RecordingRequest, RecordingStart, ScreenshotRequest, Session, SystemShortcuts, VideoEdit,
    VideoExport, VideoProject,
};
use tauri::Manager;

use crate::CaptureCards;

type Result<T> = std::result::Result<T, String>;

fn session<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> Arc<Session> {
    app.state::<Arc<Session>>().inner().clone()
}

/// Runs `work` on a worker thread with the session.
async fn on_worker<R: tauri::Runtime, T: Send + 'static>(
    app: &tauri::AppHandle<R>,
    work: impl FnOnce(Arc<Session>) -> std::result::Result<T, Error> + Send + 'static,
) -> Result<T> {
    let session = session(app);
    tauri::async_runtime::spawn_blocking(move || work(session))
        .await
        .map_err(|error| Error::Task(error.to_string()))
        .and_then(|done| done)
        .map_err(|error| error.to_string())
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn status<R: tauri::Runtime>(app: tauri::AppHandle<R>) -> Result<CaptureStatus> {
    Ok(session(&app).status())
}

/// Shows the selector (none for `fullscreen`) and saves the screenshot as
/// the request asks; then emits `captured`.
#[tauri::command]
#[specta::specta]
pub(crate) async fn screenshot<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    request: ScreenshotRequest,
) -> Result<CaptureOutcome> {
    session(&app)
        .screenshot(request)
        .await
        .map_err(|error| error.to_string())
}

/// Shows the live selector and the countdown, and returns once frames are
/// being written.
#[tauri::command]
#[specta::specta]
pub(crate) async fn start_recording<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    request: RecordingRequest,
) -> Result<RecordingStart> {
    session(&app)
        .start_recording(request)
        .await
        .map_err(|error| error.to_string())
}

/// Ends the recording and finishes it (the GIF made, for a GIF); then emits
/// `captured`.
#[tauri::command]
#[specta::specta]
pub(crate) async fn stop_recording<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<CaptureOutcome> {
    session(&app)
        .stop_recording()
        .await
        .map_err(|error| error.to_string())
}

/// Ends the recording, or its selector or countdown, and deletes the movie.
#[tauri::command]
#[specta::specta]
pub(crate) async fn cancel_recording<R: tauri::Runtime>(app: tauri::AppHandle<R>) -> Result<()> {
    session(&app)
        .cancel_recording()
        .await
        .map_err(|error| error.to_string())
}

/// Newest first; entries whose file is gone are dropped.
#[tauri::command]
#[specta::specta]
pub(crate) async fn list_captures<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<Vec<CaptureEntry>> {
    on_worker(&app, |session| session.list_captures()).await
}

/// Deletes a library capture's file; one saved to the user's folder goes to
/// the Trash.
#[tauri::command]
#[specta::specta]
pub(crate) async fn delete_capture<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    id: String,
) -> Result<()> {
    on_worker(&app, move |session| session.delete_capture(&id)).await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn copy_capture<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    id: String,
) -> Result<()> {
    on_worker(&app, move |session| session.copy_capture(&id)).await
}

/// Copies the capture's file to `destPath`, an absolute file path; returns
/// the entry, which is unchanged.
#[tauri::command]
#[specta::specta]
pub(crate) async fn save_capture_as<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    id: String,
    dest_path: String,
) -> Result<CaptureEntry> {
    on_worker(&app, move |session| {
        session.save_capture_as(&id, &dest_path)
    })
    .await
}

/// Saves an edited screenshot, a base64 PNG of at most 80 MB: over the
/// capture's file when `replace` (as a JPEG when it is one), else as a new
/// capture beside it. `copy` also puts it on the clipboard.
#[tauri::command]
#[specta::specta]
pub(crate) async fn save_edited<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    id: String,
    png_base64: String,
    replace: bool,
    copy: bool,
) -> Result<CaptureEntry> {
    on_worker(&app, move |session| {
        session.save_edited(&id, &png_base64, replace, copy)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn show_card<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    id: String,
) -> Result<()> {
    on_worker(&app, move |session| session.show_card(&id)).await
}

/// Shows the card a finished annotation leaves, like a capture's.
#[tauri::command]
#[specta::specta]
pub(crate) async fn show_annotation_card<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    card: AnnotationCard,
) -> Result<()> {
    on_worker(&app, move |session| session.show_annotation_card(card)).await
}

/// Which meeting is being recorded (its session's id), or null: a capture
/// made meanwhile can be attached to it from its card.
#[tauri::command]
#[specta::specta]
pub(crate) async fn set_meeting<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    meeting: Option<String>,
) -> Result<()> {
    session(&app).set_meeting(meeting);
    Ok(())
}

/// The capture or annotation is in its meeting now, or was taken out of it;
/// its card shows it.
#[tauri::command]
#[specta::specta]
pub(crate) async fn card_attached<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    id: String,
    attached: bool,
) -> Result<()> {
    on_worker(&app, move |session| session.card_attached(&id, attached)).await
}

/// Closes a capture's card, if it has one up.
#[tauri::command]
#[specta::specta]
pub(crate) async fn close_card<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    id: String,
) -> Result<()> {
    on_worker(&app, move |session| {
        session.close_card(&id);
        Ok(())
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn close_cards<R: tauri::Runtime>(app: tauri::AppHandle<R>) -> Result<()> {
    session(&app)
        .close_cards()
        .map_err(|error| error.to_string())
}

/// Which of macOS's own screenshot shortcuts are on (true = on).
#[tauri::command]
#[specta::specta]
pub(crate) async fn system_shortcuts<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<SystemShortcuts> {
    on_worker(&app, |session| session.system_shortcuts()).await
}

/// Turns macOS's ⌘⇧3, ⌘⇧4 and ⌘⇧5 off, remembering how they were, and
/// returns what is on afterwards.
#[tauri::command]
#[specta::specta]
pub(crate) async fn replace_system_shortcuts<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<SystemShortcuts> {
    on_worker(&app, |session| session.replace_system_shortcuts()).await
}

/// Puts macOS's screenshot shortcuts back as they were.
#[tauri::command]
#[specta::specta]
pub(crate) async fn restore_system_shortcuts<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<SystemShortcuts> {
    on_worker(&app, |session| session.restore_system_shortcuts()).await
}

/// Writes a base64 PNG of at most 80 MB to `dest_path`, an absolute file
/// path, replacing what is there.
#[tauri::command]
#[specta::specta]
pub(crate) async fn export_png<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    dest_path: String,
    png_base64: String,
) -> Result<()> {
    on_worker(&app, move |session| {
        session.export_png(Path::new(&dest_path), &png_base64)
    })
    .await
}

/// The cards up, for the Linux card window; none elsewhere.
#[tauri::command]
#[specta::specta]
pub(crate) async fn card_stack<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<CaptureCards> {
    #[cfg(target_os = "linux")]
    if let Some(overlays) = session(&app).overlays() {
        return Ok(overlays.cards().into());
    }
    let _ = app;
    Ok(CaptureCards::default())
}

/// A button on a Linux card: `copy`, `save`, `edit`, `open`, `attach`
/// or `close`.
/// False when that card is gone.
#[tauri::command]
#[specta::specta]
pub(crate) async fn card_pressed<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    id: String,
    action: String,
) -> Result<bool> {
    #[cfg(target_os = "linux")]
    if let Some(overlays) = session(&app).overlays() {
        return Ok(overlays.press(&id, &action));
    }
    let _ = (app, id, action);
    Ok(false)
}

/// The pointer entered (or left) a Linux card, which then stays.
#[tauri::command]
#[specta::specta]
pub(crate) async fn card_hovered<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    id: String,
    hovered: bool,
) -> Result<()> {
    #[cfg(target_os = "linux")]
    if let Some(overlays) = session(&app).overlays() {
        overlays.hover(&id, hovered);
        return Ok(());
    }
    let _ = (app, id, hovered);
    Ok(())
}

/// What the Linux area selector shows; null when no selector is up.
#[tauri::command]
#[specta::specta]
pub(crate) async fn area_frame<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<Option<AreaFrame>> {
    #[cfg(target_os = "linux")]
    if let Some(overlays) = session(&app).overlays() {
        return Ok(overlays.area_frame());
    }
    let _ = app;
    Ok(None)
}

/// Forgets the screen the Linux sharing dialog remembers, so the next
/// recording asks which screen to record again. Nothing to do elsewhere.
#[tauri::command]
#[specta::specta]
pub(crate) async fn forget_screen_choice<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<()> {
    #[cfg(target_os = "linux")]
    if let Some(overlays) = session(&app).overlays() {
        return overlays.forget_screen().map_err(|error| error.to_string());
    }
    let _ = app;
    Ok(())
}

/// The Linux area selector's answer.
#[tauri::command]
#[specta::specta]
pub(crate) async fn area_chosen<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    choice: AreaChoice,
) -> Result<()> {
    #[cfg(target_os = "linux")]
    if let Some(overlays) = session(&app).overlays() {
        overlays.choose_area(choice);
        return Ok(());
    }
    let _ = (app, choice);
    Ok(())
}

/// A recording with its clicks and its edit, for the video editor.
#[tauri::command]
#[specta::specta]
pub(crate) async fn video_project<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    id: String,
) -> Result<VideoProject> {
    on_worker(&app, move |session| session.video_project(&id)).await
}

/// Keeps a recording's edit with it (null forgets it); the movie stays as
/// it was recorded.
#[tauri::command]
#[specta::specta]
pub(crate) async fn save_video_edit<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    id: String,
    edit: Option<VideoEdit>,
) -> Result<()> {
    on_worker(&app, move |session| session.save_video_edit(&id, edit)).await
}

/// Writes the edited recording as a new capture beside it (macOS). Null
/// when it was cancelled.
#[tauri::command]
#[specta::specta]
pub(crate) async fn export_video<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    id: String,
    request: VideoExport,
) -> Result<Option<CaptureEntry>> {
    on_worker(&app, move |session| session.export_video(&id, request)).await
}

/// How far the export is, 0 to 1; null when there is none.
#[tauri::command]
#[specta::specta]
pub(crate) async fn export_progress<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<Option<f64>> {
    Ok(session(&app).export_progress())
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn cancel_export<R: tauri::Runtime>(app: tauri::AppHandle<R>) -> Result<()> {
    session(&app)
        .cancel_export()
        .map_err(|error| error.to_string())
}
