//! Linux insertion. AT-SPI's `EditableText` first: it needs no permission
//! and leaves the clipboard alone, but only native editable fields take it
//! (not terminals, Chromium, Electron or Firefox, nor apps without an
//! accessible field, nor Qt apps). Everything else, and a field that leaves
//! its text unchanged, gets the clipboard and the paste keys, as on macOS:
//! see [`paste`]. Only a password field refuses, and a field that took part
//! of the text is reported rather than pasted into again.
//!
//! Where AT-SPI sees no app, KWin or X11 names the active window, so a
//! terminal still gets Control+Shift+V. Plasma keeps Qt apps off AT-SPI unless
//! accessibility is on, so a password field in a Qt app can't be told there
//! and gets the paste.

mod accessible;
mod canvas;
mod input_method;
mod live;
mod paste;
mod remote;
mod route;
mod system;

pub use accessible::{caret_box, focused_field, followed_field, no_text_field};
pub use live::{finish as finish_live_typing, update as type_live};
pub use remote::set_data_dir;
pub use system::{copy_file, x11_activate, x11_active_window, x11_session};

use route::{Chord, KeyPath, Target};

use crate::insertion::output;

const FOCUS_CHANGED: &str =
    "The focused field changed. Copy your last dictation from Settings > Dictation.";
/// Pasting after a partial edit would insert part of the text twice.
const NOT_TYPED: &str =
    "Could not type your dictation. Copy your last dictation from Settings > Dictation.";
const INCOMPLETE: &str = "The app may not have inserted all of the dictation. Check the field, or copy your last dictation from Settings > Dictation.";

async fn focused_target() -> Result<Target, String> {
    let focus = accessible::focus().await;
    let editable_app = match &focus {
        accessible::Focus::Editable { app, .. } => app.pid,
        _ => None,
    };
    let options = crate::insertion::output::current();
    // Plasma keeps Qt apps off AT-SPI unless accessibility is turned on.
    let kwin = match focus {
        accessible::Focus::Unknown { app: None } => crate::kwin::active_window().await,
        _ => None,
    };
    tauri::async_runtime::spawn_blocking(move || {
        route::target(
            focus,
            || kwin.map(system::kwin_app).or_else(system::x11_active_app),
            std::process::id(),
            system::exists,
        )
        .map(|target| target.with_method(editable_app, &options))
    })
    .await
    .map_err(|e| e.to_string())?
}

pub async fn capture() -> Result<String, String> {
    let target = focused_target().await?;
    // The first paste may need the desktop's approval: ask while the user
    // speaks rather than when the transcript is ready.
    if matches!(target, Target::Paste { .. } | Target::Type { .. })
        && system::key_paths().contains(&KeyPath::Portal)
    {
        remote::prepare();
    }
    serde_json::to_string(&target).map_err(|e| e.to_string())
}

pub async fn insert(target: String, text: String) -> Result<(), String> {
    let target: Target = serde_json::from_str(&target).map_err(|e| e.to_string())?;
    let method = crate::insertion::output::current().method;
    let chord = match target {
        // Return in a shell runs the line: a terminal gets text that breaks lines pasted.
        Target::Type { terminal, .. } if !(terminal && output::has_line_break(&text)) => {
            return type_text(text).await;
        }
        Target::Type { terminal, .. } | Target::Paste { terminal, .. } => {
            Chord::for_paste(method, terminal)
        }
        Target::Accessible { object } => {
            let object = serde_json::from_str(&object).map_err(|e| e.to_string())?;
            match accessible::insert(object, &text).await {
                accessible::Inserted::Yes => return Ok(()),
                accessible::Inserted::FocusChanged => return Err(FOCUS_CHANGED.into()),
                accessible::Inserted::Password => return Err(route::PASSWORD.into()),
                accessible::Inserted::Incomplete(reason) => {
                    tracing::warn!(%reason, "AT-SPI may not have inserted all of the dictation");
                    return Err(INCOMPLETE.into());
                }
                accessible::Inserted::Refused(reason) => {
                    tracing::info!(%reason, "AT-SPI did not insert the dictation; pasting it");
                    Chord::Paste
                }
            }
        }
    };
    tauri::async_runtime::spawn_blocking(move || {
        let mut clipboard = match system::SystemClipboard::open() {
            Ok(clipboard) => clipboard,
            Err(error) => {
                tracing::warn!(%error, "the clipboard is unavailable");
                return Err(paste::NO_CLIPBOARD.to_string());
            }
        };
        let paths = system::key_paths();
        let mut keys = system::Keys(paths);
        let keyboard = if keys.0.is_empty() {
            Err("no display session".to_string())
        } else {
            Ok(&mut keys)
        };
        paste::paste(&mut clipboard, keyboard, &text, chord, std::thread::sleep)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Types `text` in blocks, with a pause between them so a terminal reads each apart.
async fn type_text(text: String) -> Result<(), String> {
    for (index, block) in output::blocks(&text).into_iter().enumerate() {
        if index > 0 {
            tokio::time::sleep(output::BLOCK_PAUSE).await;
        }
        let typed = tauri::async_runtime::spawn_blocking(move || {
            let paths = system::key_paths();
            if paths.is_empty() {
                return Err("no display session".to_string());
            }
            system::Keys(paths).type_text(&block)
        })
        .await
        .map_err(|e| e.to_string())?;
        if let Err(error) = typed {
            tracing::warn!(%error, "could not type the dictation");
            return Err(if index == 0 { NOT_TYPED } else { INCOMPLETE }.into());
        }
    }
    Ok(())
}

/// Presses Return where `target`'s insertion went, while it is still focused there. The portal
/// is used only once approved: its dialog would take the focus Return is meant for.
pub async fn press_return(target: String) -> Result<(), String> {
    press_after(target, Chord::Return).await
}

/// Presses Control+Return as [`press_return`] presses Return.
pub async fn press_control_return(target: String) -> Result<(), String> {
    press_after(target, Chord::ControlReturn).await
}

/// Presses Shift+Return as [`press_return`] presses Return.
pub async fn press_shift_return(target: String) -> Result<(), String> {
    press_after(target, Chord::ShiftReturn).await
}

/// Presses `key` `count` times where focus is now, through the first way to send keys that takes
/// it; the portal only once approved, as [`press_return`] does.
pub async fn press_edit_key(key: super::EditKey, count: usize) -> Result<(), String> {
    let chord = match key {
        super::EditKey::Backspace => Chord::Backspace,
        super::EditKey::PageDown => Chord::PageDown,
        super::EditKey::PageUp => Chord::PageUp,
        super::EditKey::Back => Chord::AltLeft,
    };
    tauri::async_runtime::spawn_blocking(move || {
        let paths: Vec<_> = system::key_paths()
            .into_iter()
            .filter(|path| *path != KeyPath::Portal || remote::approved())
            .collect();
        if paths.is_empty() {
            return Err("no approved way to send keys in this session".to_string());
        }
        let mut keys = system::Keys(paths);
        for _ in 0..count {
            paste::Keyboard::send(&mut keys, chord)?;
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

async fn press_after(target: String, chord: Chord) -> Result<(), String> {
    let target: Target = serde_json::from_str(&target).map_err(|e| e.to_string())?;
    if !target.still_focused(&focused_target().await?) {
        return Err(FOCUS_CHANGED.into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let paths: Vec<_> = system::key_paths()
            .into_iter()
            .filter(|path| *path != KeyPath::Portal || remote::approved())
            .collect();
        if paths.is_empty() {
            return Err("no approved way to send keys in this session".to_string());
        }
        paste::Keyboard::send(&mut system::Keys(paths), chord)
    })
    .await
    .map_err(|e| e.to_string())?
}
