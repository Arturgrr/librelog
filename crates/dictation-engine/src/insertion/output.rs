//! How text goes into the focused app, as Settings > Dictation chose: the insertion method, the
//! apps where a line break is Shift+Enter, and typing into terminals. Every insertion reads them
//! when its turn comes, dictations and pasting the last one alike.

use std::sync::RwLock;
use std::time::Duration;

use super::{Focus, PASTE_READ_TIMEOUT, SEND_SETTLE, SendAfterInsert};

/// How text reaches the focused app.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type,
)]
#[serde(rename_all = "camelCase")]
pub enum InsertMethod {
    /// Each app the way it takes text best.
    #[default]
    Auto,
    /// The clipboard and Control+V (Command+V on macOS) in every app.
    ControlV,
    /// The clipboard and Control+Shift+V (Windows and Linux).
    ControlShiftV,
    /// The clipboard and Shift+Insert (Windows and Linux).
    ShiftInsert,
    /// Typed as characters, leaving the clipboard alone.
    Type,
    /// Typed as the keys of the keyboard layout, for remote desktops and virtual machines that
    /// pass on keys but not typed characters.
    Keys,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct InsertionOptions {
    pub method: InsertMethod,
    /// Apps (names, bundle ids or executables) where a line break is pressed as Shift+Enter, so
    /// a chat doesn't send part of the message; empty in every app, `None` in none.
    pub shift_enter: Option<Vec<String>>,
    /// Types into terminals in short blocks instead of pasting, so a coding agent shows the text
    /// rather than a "[Pasted text]" placeholder. Only with [`InsertMethod::Auto`].
    pub type_in_terminals: bool,
    /// Inserts no dictation where nothing that takes text has focus, and says so, for it to be
    /// copied instead.
    #[serde(default)]
    pub copy_without_field: bool,
}

static OPTIONS: RwLock<InsertionOptions> = RwLock::new(InsertionOptions {
    method: InsertMethod::Auto,
    shift_enter: None,
    type_in_terminals: false,
    copy_without_field: false,
});

pub fn set(options: InsertionOptions) {
    #[cfg(target_os = "macos")]
    if let Ok(json) = serde_json::to_string(&options) {
        anlg_dictation_ui_macos::set_insertion_options(&json);
    }
    *OPTIONS.write().unwrap_or_else(|e| e.into_inner()) = options;
}

pub fn current() -> InsertionOptions {
    OPTIONS.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// How many characters a terminal gets at once: well under what coding agents fold into a
/// "[Pasted text]" placeholder when it arrives in one read.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub const TYPING_BLOCK: usize = 32;
/// The pause between blocks, so the terminal reads each one apart.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub const BLOCK_PAUSE: Duration = Duration::from_millis(25);

/// `text` in blocks of at most [`TYPING_BLOCK`] characters.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub fn blocks(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    chars
        .chunks(TYPING_BLOCK)
        .map(|block| block.iter().collect())
        .collect()
}

/// Whether `text` breaks a line anywhere.
pub fn has_line_break(text: &str) -> bool {
    text.contains(['\n', '\r'])
}

/// The lines of `text`, `\r\n`, `\n` and `\r` each ending one; an empty line between two breaks
/// is kept.
fn lines(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(['\n', '\r']) {
        lines.push(&rest[..at]);
        let skip = if rest[at..].starts_with("\r\n") { 2 } else { 1 };
        rest = &rest[at + skip..];
    }
    lines.push(rest);
    lines
}

/// The message a line break that could not be pressed leaves: the lines before it are in.
const LINE_BREAK_FAILED: &str = "Only part of the dictation was inserted. Check the field, or copy your last dictation from Settings > Dictation.";

/// Whether a line break in `app` is pressed as Shift+Enter.
pub(super) async fn shift_enter_in(focus: &impl Focus, text: &str) -> bool {
    let Some(apps) = current().shift_enter else {
        return false;
    };
    has_line_break(text)
        && SendAfterInsert {
            apps,
            delay_ms: 0,
            key: Default::default(),
        }
        .allows(focus.app().await.as_ref(), crate::target_app::own_id())
}

/// Inserts `text` at `target`, or with `shift_enter` line by line with Shift+Enter between the
/// lines, each pressed once the line before is in and only while that field still has focus.
/// Returns the target the last line went to.
pub(super) async fn insert_text(
    focus: &impl Focus,
    target: String,
    text: &str,
    shift_enter: bool,
) -> Result<String, String> {
    if !shift_enter {
        focus.insert(target.clone(), text.to_owned()).await?;
        return Ok(target);
    }
    let mut target = target;
    let mut inserted = false;
    for (index, line) in lines(text).into_iter().enumerate() {
        if index > 0 {
            if inserted {
                let read = tokio::time::timeout(PASTE_READ_TIMEOUT, focus.paste_read())
                    .await
                    .unwrap_or(false);
                if !read {
                    return Err(LINE_BREAK_FAILED.into());
                }
                tokio::time::sleep(SEND_SETTLE).await;
            }
            if let Err(reason) = focus.press_shift_return(target.clone()).await {
                tracing::info!(%reason, "did not press Shift+Return in the dictation");
                return Err(LINE_BREAK_FAILED.into());
            }
            target = focus.capture().await?;
        }
        inserted = !line.is_empty();
        if inserted {
            focus.insert(target.clone(), line.to_owned()).await?;
        }
    }
    Ok(target)
}
