use std::sync::OnceLock;

use tauri::{
    AppHandle, Result,
    menu::{MenuItem, MenuItemKind},
};

use super::MenuItemHandler;

type PauseHandler = Box<dyn Fn(&AppHandle<tauri::Wry>) + Send + Sync>;

static PAUSE_HANDLER: OnceLock<PauseHandler> = OnceLock::new();

/// What "Pause Meeting" and "Resume Meeting" do: the transcription plugin, which records
/// meetings, pauses or resumes the one recording.
pub fn set_meeting_pause_handler(handler: impl Fn(&AppHandle<tauri::Wry>) + Send + Sync + 'static) {
    let _ = PAUSE_HANDLER.set(Box::new(handler));
}

/// Pauses the meeting being recorded, or resumes it. Shown only while one records.
pub struct TrayPauseMeeting;

impl MenuItemHandler for TrayPauseMeeting {
    const ID: &'static str = "anlg_tray_pause_meeting";

    fn build(app: &AppHandle<tauri::Wry>) -> Result<MenuItemKind<tauri::Wry>> {
        Ok(MenuItemKind::MenuItem(Self::build_with_paused(app, false)?))
    }

    fn handle(app: &AppHandle<tauri::Wry>) {
        if let Some(handler) = PAUSE_HANDLER.get() {
            handler(app);
        }
    }
}

impl TrayPauseMeeting {
    pub fn build_with_paused(
        app: &AppHandle<tauri::Wry>,
        paused: bool,
    ) -> Result<MenuItem<tauri::Wry>> {
        let labels = crate::labels::labels();
        let label = if paused {
            labels.resume_meeting
        } else {
            labels.pause_meeting
        };
        MenuItem::with_id(app, Self::ID, label, true, None::<&str>)
    }
}
