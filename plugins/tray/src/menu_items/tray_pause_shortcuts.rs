use tauri::{
    AppHandle, Result,
    menu::{MenuItem, MenuItemKind},
};
use tauri_plugin_shortcut::ShortcutPluginExt;

use super::MenuItemHandler;

/// Pauses every Librelog shortcut, for a game or another app that wants the
/// same keys, and resumes them. The pause lasts until resumed or the app
/// quits.
pub struct TrayPauseShortcuts;

impl MenuItemHandler for TrayPauseShortcuts {
    const ID: &'static str = "anlg_tray_pause_shortcuts";

    fn build(app: &AppHandle<tauri::Wry>) -> Result<MenuItemKind<tauri::Wry>> {
        let labels = crate::labels::labels();
        let label = if app.shortcut().paused() {
            labels.resume_shortcuts
        } else {
            labels.pause_shortcuts
        };
        let item = MenuItem::with_id(app, Self::ID, label, true, None::<&str>)?;
        Ok(MenuItemKind::MenuItem(item))
    }

    // The menu follows `ShortcutsPausedEvent`, as it does when Settings
    // resumes.
    fn handle(app: &AppHandle<tauri::Wry>) {
        let shortcuts = app.shortcut();
        shortcuts.set_paused(!shortcuts.paused());
    }
}
