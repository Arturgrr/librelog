use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum Modifier {
    Command,
    RightCommand,
    Option,
    Shift,
    Control,
    Fn,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
pub struct HotKey {
    pub key: Option<u16>,
    pub modifiers: Vec<Modifier>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Options {
    #[serde(default)]
    pub use_double_tap_only: bool,
    #[serde(default = "default_true")]
    pub double_tap_lock_enabled: bool,
    #[serde(default = "default_min_key_time_ms")]
    pub minimum_key_time_ms: u64,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            use_double_tap_only: false,
            double_tap_lock_enabled: true,
            minimum_key_time_ms: default_min_key_time_ms(),
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_min_key_time_ms() -> u64 {
    150
}

/// How a dictation shortcut's presses start and stop a dictation, the same
/// on every platform. From Hex's `src/rune_ui/shortcut_mode.rs` (MIT,
/// © 2026 Christopher Langton).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ShortcutMode {
    /// Hold to talk; a quick double tap keeps it recording until the next
    /// press.
    HoldOrDoubleTap,
    Hold,
    /// Press to start and press again to finish.
    #[default]
    Tap,
    /// Two quick taps start, and the next press finishes.
    DoubleTap,
}

/// One dictation shortcut as Settings stores it, and how it triggers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct DictationShortcut {
    pub shortcut: String,
    pub mode: ShortcutMode,
}

/// A shortcut that does one thing in the app, such as pasting the last
/// dictation as heard, named by the app's own `id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ActionShortcut {
    pub id: String,
    pub shortcut: String,
}

/// What a Capture shortcut, or its menu bar item, asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum CaptureAction {
    Area,
    Fullscreen,
    Window,
    Record,
    Gif,
    /// Keeps the last seconds of the screen.
    Replay,
    /// Pauses or resumes the screen memory.
    Memory,
}

impl CaptureAction {
    /// The screen history's own two, set apart from Capture's.
    pub(crate) fn of_history(self) -> bool {
        matches!(self, Self::Replay | Self::Memory)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Area => "capture area",
            Self::Fullscreen => "capture full screen",
            Self::Window => "capture window",
            Self::Record => "record video",
            Self::Gif => "record GIF",
            Self::Replay => "save replay",
            Self::Memory => "pause screen memory",
        }
    }
}

/// Capture's shortcuts; null or empty leaves one unbound.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct CaptureShortcuts {
    pub area: Option<String>,
    pub fullscreen: Option<String>,
    pub window: Option<String>,
    pub record: Option<String>,
    pub gif: Option<String>,
}

/// The screen history's shortcuts; null or empty leaves one unbound.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct HistoryShortcuts {
    pub replay: Option<String>,
    pub memory: Option<String>,
}

/// Where the Wayland desktop's shortcut dialog stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum DesktopShortcutsState {
    /// Not Wayland, or no shortcut is set.
    Unused,
    /// The desktop is asking the user.
    Waiting,
    Bound,
    /// The user dismissed the dialog; it is not shown again until they ask.
    Dismissed,
    Failed {
        message: String,
    },
}

/// One shortcut the desktop was asked for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct DesktopShortcut {
    pub id: String,
    /// The shortcut as Settings stores it; none for the cancel shortcut.
    pub shortcut: Option<String>,
    /// The keys the desktop says it bound, in its own words.
    pub trigger: Option<String>,
    /// The desktop bound other keys than Librelog asked for.
    pub differs: bool,
    /// The desktop won't bind it, so it does nothing.
    pub refused: bool,
    /// It can only be tapped, never held.
    pub tap: bool,
}
