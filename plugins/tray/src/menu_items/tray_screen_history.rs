use std::sync::Mutex;

use tauri::{
    AppHandle, Result,
    menu::{MenuItem, MenuItemKind},
};
use tauri_plugin_shortcut::{CaptureAction, CaptureShortcutEvent};

use super::MenuItemHandler;

/// What the menu shows of the replay and the screen memory while either is
/// on, in the app's language; a missing label hides its item.
#[derive(
    Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type,
)]
#[serde(rename_all = "camelCase")]
pub struct TrayScreenHistory {
    /// Said on hover, such as "Screen memory on".
    pub tooltip: Option<String>,
    /// "Save the last 15 seconds".
    pub replay: Option<String>,
    /// "Pause screen memory", or "Resume…".
    pub memory: Option<String>,
}

static SHOWN: Mutex<TrayScreenHistory> = Mutex::new(TrayScreenHistory {
    tooltip: None,
    replay: None,
    memory: None,
});

/// True when that changed.
pub(crate) fn set(shown: TrayScreenHistory) -> bool {
    let mut current = SHOWN.lock().unwrap_or_else(|e| e.into_inner());
    let changed = *current != shown;
    *current = shown;
    changed
}

fn shown() -> TrayScreenHistory {
    SHOWN.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub(crate) fn tooltip() -> Option<String> {
    shown().tooltip
}

/// The items to show now.
pub(crate) fn build(app: &AppHandle<tauri::Wry>) -> Result<Vec<MenuItemKind<tauri::Wry>>> {
    let shown = shown();
    let mut items = Vec::new();
    if shown.replay.is_some() {
        items.push(TraySaveReplay::build(app)?);
    }
    if shown.memory.is_some() {
        items.push(TrayScreenMemory::build(app)?);
    }
    Ok(items)
}

fn item(
    app: &AppHandle<tauri::Wry>,
    id: &str,
    label: Option<String>,
) -> Result<MenuItemKind<tauri::Wry>> {
    let label = label.unwrap_or_default();
    MenuItem::with_id(app, id, label, true, None::<&str>).map(MenuItemKind::MenuItem)
}

// The same events as the shortcuts, so a click takes their path.
fn emit(app: &AppHandle<tauri::Wry>, action: CaptureAction) {
    use tauri_specta::Event;

    let _ = CaptureShortcutEvent { action }.emit(app);
}

pub struct TraySaveReplay;

impl MenuItemHandler for TraySaveReplay {
    const ID: &'static str = "anlg_tray_save_replay";

    fn build(app: &AppHandle<tauri::Wry>) -> Result<MenuItemKind<tauri::Wry>> {
        item(app, Self::ID, shown().replay)
    }

    fn handle(app: &AppHandle<tauri::Wry>) {
        emit(app, CaptureAction::Replay);
    }
}

pub struct TrayScreenMemory;

impl MenuItemHandler for TrayScreenMemory {
    const ID: &'static str = "anlg_tray_screen_memory";

    fn build(app: &AppHandle<tauri::Wry>) -> Result<MenuItemKind<tauri::Wry>> {
        item(app, Self::ID, shown().memory)
    }

    fn handle(app: &AppHandle<tauri::Wry>) {
        emit(app, CaptureAction::Memory);
    }
}
