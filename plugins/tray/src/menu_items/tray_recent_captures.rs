use std::sync::Mutex;

use tauri::{
    AppHandle, Result,
    menu::{MenuId, MenuItem, Submenu},
};

/// The latest captures the tray menu offers to open, with labels in the app
/// language. With no items the submenu holds `empty`, disabled.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct TrayRecentCaptures {
    pub title: String,
    pub empty: String,
    pub items: Vec<TrayRecentCapture>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct TrayRecentCapture {
    /// The capture's id, sent back when it is chosen.
    pub id: String,
    pub label: String,
}

/// A recent capture was chosen in the tray menu: open it.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, specta::Type, tauri_specta::Event)]
pub struct OpenRecentCaptureEvent {
    pub id: String,
}

static RECENT: Mutex<Option<TrayRecentCaptures>> = Mutex::new(None);

const ID_PREFIX: &str = "anlg_tray_recent_capture:";
const EMPTY_ID: &str = "anlg_tray_recent_captures_empty";

/// Replaces the captures shown; returns whether they changed.
pub(crate) fn set(recent: Option<TrayRecentCaptures>) -> bool {
    let mut current = RECENT.lock().unwrap_or_else(|e| e.into_inner());
    if *current == recent {
        return false;
    }
    *current = recent;
    true
}

// Menus read `&` as a mnemonic marker.
fn escape(label: &str) -> String {
    label.replace('&', "&&")
}

pub(crate) fn build(app: &AppHandle<tauri::Wry>) -> Result<Option<Submenu<tauri::Wry>>> {
    let Some(recent) = RECENT.lock().unwrap_or_else(|e| e.into_inner()).clone() else {
        return Ok(None);
    };
    let submenu = Submenu::new(app, escape(&recent.title), true)?;
    if recent.items.is_empty() {
        submenu.append(&MenuItem::with_id(
            app,
            EMPTY_ID,
            escape(&recent.empty),
            false,
            None::<&str>,
        )?)?;
    }
    for item in &recent.items {
        submenu.append(&MenuItem::with_id(
            app,
            format!("{ID_PREFIX}{}", item.id),
            escape(&item.label),
            true,
            None::<&str>,
        )?)?;
    }
    Ok(Some(submenu))
}

/// Handles a click on one of the captures: asks the frontend, which knows
/// what opens each kind and whether the app is locked. Other ids are ignored.
pub(crate) fn handle_menu_event(app: &AppHandle<tauri::Wry>, id: &MenuId) {
    use tauri_specta::Event;

    if let Some(id) = id.0.strip_prefix(ID_PREFIX).filter(|id| !id.is_empty()) {
        let _ = OpenRecentCaptureEvent { id: id.into() }.emit(app);
    }
}
