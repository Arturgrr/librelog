use tauri::{
    AppHandle, Emitter, Manager, Result,
    menu::{MenuItem, MenuItemKind},
};

use super::MenuItemHandler;

// Listened for in apps/desktop/src/shared/zoom.ts, which saves the level and
// applies it to every window.
const ZOOM_COMMAND_EVENT: &str = "anlg:zoom-command";

pub struct ViewZoomIn;
pub struct ViewZoomOut;
pub struct ViewActualSize;

/// Zoom follows the focused window, which ignores it unless it is a main or
/// note window; with none focused, the main window takes it.
fn send_zoom_command(app: &AppHandle<tauri::Wry>, command: &str) {
    let target = app
        .webview_windows()
        .into_iter()
        .find(|(_, window)| window.is_focused().unwrap_or(false))
        .map_or_else(|| "main".to_string(), |(label, _)| label);
    if let Err(error) = app.emit_to(target.as_str(), ZOOM_COMMAND_EVENT, command) {
        tracing::warn!(%error, "failed_emit_zoom_command");
    }
}

fn build_item(
    app: &AppHandle<tauri::Wry>,
    id: &str,
    label: String,
    accelerator: &str,
) -> Result<MenuItemKind<tauri::Wry>> {
    let item = MenuItem::with_id(app, id, label, true, Some(accelerator))?;
    Ok(MenuItemKind::MenuItem(item))
}

impl MenuItemHandler for ViewZoomIn {
    const ID: &'static str = "anlg_view_zoom_in";

    fn build(app: &AppHandle<tauri::Wry>) -> Result<MenuItemKind<tauri::Wry>> {
        build_item(
            app,
            Self::ID,
            crate::labels::labels().zoom_in,
            "CmdOrCtrl+=",
        )
    }

    fn handle(app: &AppHandle<tauri::Wry>) {
        send_zoom_command(app, "in");
    }
}

impl MenuItemHandler for ViewZoomOut {
    const ID: &'static str = "anlg_view_zoom_out";

    fn build(app: &AppHandle<tauri::Wry>) -> Result<MenuItemKind<tauri::Wry>> {
        build_item(
            app,
            Self::ID,
            crate::labels::labels().zoom_out,
            "CmdOrCtrl+-",
        )
    }

    fn handle(app: &AppHandle<tauri::Wry>) {
        send_zoom_command(app, "out");
    }
}

impl MenuItemHandler for ViewActualSize {
    const ID: &'static str = "anlg_view_actual_size";

    fn build(app: &AppHandle<tauri::Wry>) -> Result<MenuItemKind<tauri::Wry>> {
        build_item(
            app,
            Self::ID,
            crate::labels::labels().actual_size,
            "CmdOrCtrl+0",
        )
    }

    fn handle(app: &AppHandle<tauri::Wry>) {
        send_zoom_command(app, "reset");
    }
}
