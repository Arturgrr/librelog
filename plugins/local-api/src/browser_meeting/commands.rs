use tauri::{Manager, State};

use super::{BrowserMeeting, BrowserMeetingEvent, BrowserMeetingStatus};

/// Listens for the browser extension and tells the installed browsers.
#[tauri::command]
#[specta::specta]
pub(crate) async fn start_browser_meeting_bridge<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> BrowserMeetingStatus {
    let identifier = app.config().identifier.clone();
    app.state::<BrowserMeeting>().start(&identifier).await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn stop_browser_meeting_bridge(
    bridge: State<'_, BrowserMeeting>,
) -> Result<(), String> {
    bridge.stop().await;
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub(crate) fn browser_meeting_status(bridge: State<'_, BrowserMeeting>) -> BrowserMeetingStatus {
    bridge.status()
}

/// Answers one tab. False when it already left.
#[tauri::command]
#[specta::specta]
pub(crate) fn send_browser_meeting_event(
    bridge: State<'_, BrowserMeeting>,
    connection: String,
    event: BrowserMeetingEvent,
) -> bool {
    bridge.send(&connection, event)
}
