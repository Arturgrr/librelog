use std::sync::atomic::{AtomicBool, Ordering};

use tauri::{
    AppHandle, Result,
    menu::{CheckMenuItem, MenuItemKind},
};

use super::MenuItemHandler;

static ON: AtomicBool = AtomicBool::new(false);

/// "Privacy Mode" was chosen: the frontend turns it `on` or off, and says so
/// back with `set_tray_privacy_mode`.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, specta::Type, tauri_specta::Event)]
pub struct PrivacyModeEvent {
    pub on: bool,
}

/// Pauses dictation history and captures until turned off, checked while on.
pub struct TrayPrivacyMode;

/// Privacy mode is on or off, as the frontend says; true if that changed.
pub(crate) fn set(on: bool) -> bool {
    ON.swap(on, Ordering::SeqCst) != on
}

pub(crate) fn on() -> bool {
    ON.load(Ordering::SeqCst)
}

impl MenuItemHandler for TrayPrivacyMode {
    const ID: &'static str = "anlg_tray_privacy_mode";

    fn build(app: &AppHandle<tauri::Wry>) -> Result<MenuItemKind<tauri::Wry>> {
        let item = CheckMenuItem::with_id(
            app,
            Self::ID,
            crate::labels::labels().privacy_mode,
            true,
            on(),
            None::<&str>,
        )?;
        Ok(MenuItemKind::Check(item))
    }

    fn handle(app: &AppHandle<tauri::Wry>) {
        use tauri_specta::Event;

        if let Err(e) = (PrivacyModeEvent { on: !on() }).emit(app) {
            tracing::warn!("failed_emit_privacy_mode: {e}");
        }
    }
}
