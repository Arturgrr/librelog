use std::sync::atomic::{AtomicBool, Ordering};

use tauri::{
    AppHandle, Result,
    menu::{CheckMenuItem, MenuItemKind},
};

use super::MenuItemHandler;

static ON: AtomicBool = AtomicBool::new(false);

/// "Listening for Wake Word" was chosen: the frontend turns the wake word off,
/// and says so back with `set_tray_wake_word`.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, specta::Type, tauri_specta::Event)]
pub struct WakeWordOffEvent;

/// Shown checked while the microphone is listened to for the wake word;
/// choosing it turns that off.
pub struct TrayWakeWord;

/// The wake word is listened for or not, as the frontend says; true if that
/// changed.
pub(crate) fn set(on: bool) -> bool {
    ON.swap(on, Ordering::SeqCst) != on
}

pub(crate) fn on() -> bool {
    ON.load(Ordering::SeqCst)
}

impl MenuItemHandler for TrayWakeWord {
    const ID: &'static str = "anlg_tray_wake_word";

    fn build(app: &AppHandle<tauri::Wry>) -> Result<MenuItemKind<tauri::Wry>> {
        let item = CheckMenuItem::with_id(
            app,
            Self::ID,
            crate::labels::labels().listening_for_wake_word,
            true,
            on(),
            None::<&str>,
        )?;
        Ok(MenuItemKind::Check(item))
    }

    fn handle(app: &AppHandle<tauri::Wry>) {
        use tauri_specta::Event;

        if let Err(e) = WakeWordOffEvent.emit(app) {
            tracing::warn!("failed_emit_wake_word_off: {e}");
        }
    }
}
