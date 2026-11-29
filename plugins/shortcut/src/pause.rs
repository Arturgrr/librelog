use std::sync::atomic::{AtomicBool, Ordering};

use tauri::{AppHandle, Manager, Runtime};
use tauri_specta::Event;

use crate::ShortcutsPausedEvent;

/// Whether every Librelog shortcut is paused, from the tray until resumed.
/// Never saved: Librelog always starts with its shortcuts on. The app
/// releases every shortcut while paused, as while Settings records one, so
/// the keys reach other apps.
#[derive(Default)]
pub struct Pause(AtomicBool);

pub fn paused<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.state::<Pause>().0.load(Ordering::SeqCst)
}

/// Says so ([`ShortcutsPausedEvent`]) when it changes.
pub fn set_paused<R: Runtime>(app: &AppHandle<R>, paused: bool) {
    if app.state::<Pause>().0.swap(paused, Ordering::SeqCst) != paused {
        tracing::info!(paused, "global shortcuts paused or resumed");
        let _ = ShortcutsPausedEvent { paused }.emit(app);
    }
}

#[tauri::command]
#[specta::specta]
pub(crate) fn shortcuts_paused(app: AppHandle) -> bool {
    paused(&app)
}

#[tauri::command]
#[specta::specta]
pub(crate) fn set_shortcuts_paused(app: AppHandle, paused: bool) {
    set_paused(&app, paused);
}
