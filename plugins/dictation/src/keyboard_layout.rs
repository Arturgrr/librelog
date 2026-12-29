use std::sync::{Arc, Mutex};

use anlg_dictation_engine::keyboard_layout::{self as engine, OnMain};
pub use engine::{KeyboardLayout, KeyboardLayoutSupport, KeyboardLayouts};
use serde::{Deserialize, Serialize};
use tauri::Manager;
use tauri_specta::Event;

/// The layout in use, once when watching starts and then on every change.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct KeyboardLayoutEvent {
    pub id: String,
}

#[derive(Default)]
pub(crate) struct Watching(Mutex<Option<engine::Watch>>);

fn on_main<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> OnMain {
    let app = app.clone();
    Arc::new(move |work| {
        app.run_on_main_thread(work)
            .map_err(|error| error.to_string())
    })
}

/// The keyboard layouts this computer has, and the one in use.
#[tauri::command]
#[specta::specta]
pub(crate) async fn keyboard_layouts<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<KeyboardLayouts, String> {
    engine::layouts(on_main(&app)).await
}

/// Starts (or starts over) or stops reporting the layout in use as `KeyboardLayoutEvent`s.
#[tauri::command]
#[specta::specta]
pub(crate) async fn watch_keyboard_layout<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    on: bool,
) -> Result<(), String> {
    let state = app.state::<Watching>();
    let mut watch = state.0.lock().unwrap_or_else(|error| error.into_inner());
    // A webview that reloaded never turned its watch off, and waits for the layout in use: a
    // new watch reports it. The old one stops first, since macOS keeps one observer.
    watch.take();
    if on {
        let handle = app.clone();
        *watch = Some(engine::watch(on_main(&app), move |id| {
            let _ = KeyboardLayoutEvent { id }.emit(&handle);
        })?);
    }
    Ok(())
}
