use tauri::{
    AppHandle, Result,
    menu::{MenuItem, MenuItemKind},
};

use super::MenuItemHandler;

/// "Stop recording" was chosen for `session_id`. The frontend stops it, so its
/// post-stop work runs; the app stops the capture itself if it doesn't.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, specta::Type, tauri_specta::Event)]
pub struct TrayStopRecordingEvent {
    pub session_id: String,
}

/// The elapsed time and note title of the running recording. Linux tray hosts
/// may show neither the icon's tooltip nor its title.
pub struct TrayRecordingStatus;

impl MenuItemHandler for TrayRecordingStatus {
    const ID: &'static str = "anlg_tray_recording_status";

    fn build(app: &AppHandle<tauri::Wry>) -> Result<MenuItemKind<tauri::Wry>> {
        let item = MenuItem::with_id(app, Self::ID, "", false, None::<&str>)?;
        Ok(MenuItemKind::MenuItem(item))
    }

    fn handle(_app: &AppHandle<tauri::Wry>) {}
}

pub struct TrayStopRecording;

impl MenuItemHandler for TrayStopRecording {
    const ID: &'static str = "anlg_tray_stop_recording";

    fn build(app: &AppHandle<tauri::Wry>) -> Result<MenuItemKind<tauri::Wry>> {
        let item = MenuItem::with_id(
            app,
            Self::ID,
            crate::labels::labels().stop_recording,
            true,
            None::<&str>,
        )?;
        Ok(MenuItemKind::MenuItem(item))
    }

    fn handle(app: &AppHandle<tauri::Wry>) {
        use tauri_specta::Event;

        let Some(session_id) = crate::ext::recording_session_id() else {
            return;
        };
        if let Err(error) = (TrayStopRecordingEvent { session_id }).emit(app) {
            tracing::warn!(%error, "failed to emit the menu bar stop");
        }
    }
}
