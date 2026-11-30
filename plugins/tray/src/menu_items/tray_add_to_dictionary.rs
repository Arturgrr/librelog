use tauri::{
    AppHandle, Result,
    menu::{MenuItem, MenuItemKind},
};

use super::MenuItemHandler;

/// "Add to Dictionary…" was chosen: the frontend reads the selected text, if
/// any, and opens the Dictionary with it in a new term's field.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, specta::Type, tauri_specta::Event)]
pub struct AddToDictionaryEvent {}

pub struct TrayAddToDictionary;

impl MenuItemHandler for TrayAddToDictionary {
    const ID: &'static str = "anlg_tray_add_to_dictionary";

    fn build(app: &AppHandle<tauri::Wry>) -> Result<MenuItemKind<tauri::Wry>> {
        let item = MenuItem::with_id(
            app,
            Self::ID,
            crate::labels::labels().add_to_dictionary,
            true,
            None::<&str>,
        )?;
        Ok(MenuItemKind::MenuItem(item))
    }

    fn handle(app: &AppHandle<tauri::Wry>) {
        use tauri_specta::Event;

        if let Err(e) = (AddToDictionaryEvent {}).emit(app) {
            tracing::warn!("failed_emit_add_to_dictionary: {e}");
        }
    }
}
