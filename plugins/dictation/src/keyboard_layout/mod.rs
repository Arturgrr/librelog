//! The keyboard layout (input source) in use, so dictation can follow it to
//! a preset. The observers are ported from Hex's
//! `src/keyboard_input_sources/{macos,windows,x11}.rs` (MIT, Copyright (c)
//! 2026 Christopher Langton); the debounce and the preset mapping live in the
//! desktop app, which owns the presets.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "macos")]
use macos as platform;
#[cfg(target_os = "windows")]
use windows as platform;

use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::Manager;
use tauri_specta::Event;

/// One keyboard layout the user can switch to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct KeyboardLayout {
    /// Stable across restarts: `com.apple.keylayout.Brazilian-ABNT2`,
    /// `04160416`, `br(abnt2)`.
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum KeyboardLayoutSupport {
    Supported,
    /// A Wayland desktop other than KDE Plasma: no protocol names the layout.
    Wayland,
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct KeyboardLayouts {
    pub support: KeyboardLayoutSupport,
    pub layouts: Vec<KeyboardLayout>,
    pub current: Option<String>,
}

impl KeyboardLayouts {
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub(crate) fn unsupported(support: KeyboardLayoutSupport) -> Self {
        Self {
            support,
            layouts: Vec::new(),
            current: None,
        }
    }
}

/// The layout in use, once when watching starts and then on every change.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct KeyboardLayoutEvent {
    pub id: String,
}

/// Reports a layout only when it differs from the one reported last; `None`
/// (no layout to read, or one of Librelog's own windows) is no change.
#[derive(Default)]
pub(crate) struct Changes {
    last: Option<String>,
}

impl Changes {
    pub(crate) fn take(&mut self, current: Option<String>) -> Option<String> {
        let current = current?;
        if self.last.as_ref() == Some(&current) {
            return None;
        }
        self.last = Some(current.clone());
        Some(current)
    }
}

/// Stops its observer when dropped.
pub(crate) struct Watch(Option<Box<dyn FnOnce() + Send>>);

impl Watch {
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub(crate) fn none() -> Self {
        Self(None)
    }

    pub(crate) fn new(stop: impl FnOnce() + Send + 'static) -> Self {
        Self(Some(Box::new(stop)))
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        if let Some(stop) = self.0.take() {
            stop();
        }
    }
}

/// How often Windows and X11 read the layout: they offer no notification a
/// background thread can wait on cheaply, and one read is a single call.
#[cfg(any(target_os = "windows", target_os = "linux"))]
const POLL: std::time::Duration = std::time::Duration::from_millis(250);

/// Reads the layout on a thread until the watch drops; `read` returns `None`
/// once it can no longer read, which ends the thread.
#[cfg(any(target_os = "windows", target_os = "linux"))]
pub(crate) fn poll(
    mut read: impl FnMut() -> Option<Option<String>> + Send + 'static,
    emit: impl Fn(String) + Send + 'static,
) -> Watch {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    std::thread::Builder::new()
        .name("keyboard-layout".into())
        .spawn(move || {
            let mut changes = Changes::default();
            while !stopped.load(Ordering::Acquire) {
                let Some(current) = read() else { break };
                if let Some(id) = changes.take(current) {
                    emit(id);
                }
                std::thread::sleep(POLL);
            }
        })
        .map_or_else(
            |error| {
                tracing::warn!(%error, "cannot watch the keyboard layout");
                Watch::none()
            },
            |_| Watch::new(move || stop.store(true, Ordering::Release)),
        )
}

#[derive(Default)]
pub(crate) struct Watching(Mutex<Option<Watch>>);

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
mod platform {
    use super::*;

    pub(super) async fn layouts<R: tauri::Runtime>(
        _app: &tauri::AppHandle<R>,
    ) -> Result<KeyboardLayouts, String> {
        Ok(KeyboardLayouts::unsupported(
            KeyboardLayoutSupport::Unavailable,
        ))
    }

    pub(super) fn watch<R: tauri::Runtime>(
        _app: &tauri::AppHandle<R>,
        _emit: impl Fn(String) + Send + 'static,
    ) -> Result<Watch, String> {
        Ok(Watch::none())
    }
}

/// The keyboard layouts this computer has, and the one in use.
#[tauri::command]
#[specta::specta]
pub(crate) async fn keyboard_layouts<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<KeyboardLayouts, String> {
    platform::layouts(&app).await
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
        *watch = Some(platform::watch(&app, move |id| {
            let _ = KeyboardLayoutEvent { id }.emit(&handle);
        })?);
    }
    Ok(())
}

/// A Windows layout's 32 bits as its stable ID, `04190419`; `None` for
/// Librelog's own windows, so focusing Settings is no keyboard change, and
/// for a window that reports no layout (a console).
#[cfg(any(target_os = "windows", test))]
pub(crate) fn source_from_window(
    process_id: u32,
    own_process_id: u32,
    layout: u32,
) -> Option<String> {
    (process_id != own_process_id && layout != 0).then(|| format!("{layout:08X}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_names_its_process_layout_but_not_librelogs_own() {
        assert_eq!(
            source_from_window(8, 7, 0x0419_0419).as_deref(),
            Some("04190419")
        );
        assert_eq!(source_from_window(7, 7, 0x0419_0419), None);
        assert_eq!(source_from_window(8, 7, 0), None);
    }
}
