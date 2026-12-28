use std::path::Path;

use anlg_capture_engine::{CaptureEvent, Host};
use tauri_specta::Event;

#[cfg(target_os = "linux")]
use crate::windows;

/// Emits what Capture says as the app's events, and shows its windows on
/// Linux.
pub(crate) struct AppHost(pub tauri::AppHandle);

impl Host for AppHost {
    fn emit(&self, event: CaptureEvent) {
        let _ = crate::CaptureEvent::from(event).emit(&self.0);
    }

    fn reveal(&self, path: &Path) -> Result<(), String> {
        tauri_plugin_opener::reveal_item_in_dir(path).map_err(|error| error.to_string())
    }

    #[cfg(target_os = "linux")]
    fn show_cards(&self, cards: &anlg_capture_engine::CaptureCards) {
        let _ = crate::CaptureCards::from(cards.clone()).emit(&self.0);
        windows::show_cards(&self.0, cards);
    }

    #[cfg(target_os = "linux")]
    fn settle_cards(&self) {
        windows::settle_cards(&self.0);
    }

    #[cfg(target_os = "linux")]
    fn open_selector(&self) -> Result<(), String> {
        windows::open_selector(&self.0)
    }

    #[cfg(target_os = "linux")]
    fn selector_open(&self) -> bool {
        windows::selector_open(&self.0)
    }

    #[cfg(target_os = "linux")]
    fn close_selector(&self) {
        windows::close_selector(&self.0);
    }

    #[cfg(target_os = "linux")]
    fn selector_screens(&self) -> anlg_capture_engine::Screens {
        windows::selector_screens(&self.0)
    }
}
