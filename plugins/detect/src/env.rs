use anlg_meeting_detect::env::Env;
use tauri::{AppHandle, EventTarget, Runtime};
use tauri_plugin_windows::WindowImpl;
use tauri_specta::Event;

use crate::DetectEvent;

pub(crate) struct TauriEnv<R: Runtime> {
    pub(crate) app_handle: AppHandle<R>,
}

impl<R: Runtime> Clone for TauriEnv<R> {
    fn clone(&self) -> Self {
        Self {
            app_handle: self.app_handle.clone(),
        }
    }
}

impl<R: Runtime> Env for TauriEnv<R> {
    fn emit(&self, event: anlg_meeting_detect::DetectEvent) {
        let _ = DetectEvent::from(event).emit_to(
            &self.app_handle,
            EventTarget::AnyLabel {
                label: tauri_plugin_windows::AppWindow::Main.label(),
            },
        );
    }

    fn is_do_not_disturb(&self) -> bool {
        anlg_meeting_detect::is_do_not_disturb()
    }

    fn is_detect_enabled(&self) -> bool {
        read_detect_enabled_settings(&self.app_handle).unwrap_or(true)
    }
}

fn read_detect_enabled_settings<R: Runtime>(app_handle: &AppHandle<R>) -> Option<bool> {
    use tauri_plugin_settings::SettingsPluginExt;

    let path = app_handle.settings().settings_path().ok()?;
    let content = std::fs::read_to_string(path.as_str()).ok()?;
    let settings: serde_json::Value = serde_json::from_str(&content).ok()?;

    settings
        .get("notification")
        .and_then(|n| n.get("detect"))
        .and_then(|d| d.as_bool())
}
