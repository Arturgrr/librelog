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

#[macro_export]
macro_rules! common_event_derives {
    ($item:item) => {
        #[derive(
            serde::Serialize, serde::Deserialize, Clone, specta::Type, tauri_specta::Event,
        )]
        $item
    };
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

common_event_derives! {
    #[serde(tag = "type", rename_all = "camelCase")]
    pub enum ShortcutEvent {
        /// A dictation starts; `source` is the position of the shortcut that
        /// started it in the configured list.
        Pressed {
            source: u32,
        },
        Released,
        /// The shortcut's keys were down when Return was pressed: the
        /// dictation ends as with `Released`, and Return follows its text.
        ReleasedToSend,
        /// Cancels the dictation that records, or else the last one still
        /// being transcribed or cleaned up.
        Cancelled,
        /// Lets go of the dictation that records, and no other.
        Discarded,
        /// A long dictation's cancel shortcut was pressed once: it keeps
        /// recording until a second press within a few seconds discards it.
        CancelAsked,
        /// A held dictation was locked by a double tap: it records
        /// hands-free from now on.
        HandsFree,
    }
}

common_event_derives! {
    /// Every Librelog shortcut was paused from the tray, or resumed.
    pub struct ShortcutsPausedEvent {
        pub paused: bool,
    }
}

common_event_derives! {
    /// What the Annotate shortcut asks for, decided by its taps and holds.
    #[serde(tag = "type", rename_all = "camelCase")]
    pub enum AnnotateShortcutEvent {
        Start,
        Stop,
        /// Held while recording: ink follows the pointer until release.
        InkOn,
        InkOff,
        /// Escape while ink is on.
        Escape,
        /// The pen shortcut, held only while a recording runs: drawing on or
        /// off.
        Pen,
    }
}

common_event_derives! {
    /// Paste the last annotation: its shortcut was pressed.
    pub struct PasteLastAnnotationEvent {}
}

common_event_derives! {
    /// Paste the last dictation again: its shortcut was tapped, or its tray
    /// item chosen. With `pick`, its shortcut was held, or "Paste a
    /// Dictation…" chosen: choose which dictation to paste first.
    pub struct PasteLastEvent {
        #[serde(default)]
        pub pick: bool,
    }
}

common_event_derives! {
    /// Transform the text selected in the focused app as a dictation's text
    /// would be: its shortcut was pressed.
    pub struct TypedTextEvent {}
}

/// A shortcut that does one thing in the app, such as pasting the last
/// dictation as heard, named by the app's own `id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ActionShortcut {
    pub id: String,
    pub shortcut: String,
}

common_event_derives! {
    /// An action shortcut was pressed and released: `id` is the one it was
    /// configured with.
    pub struct ActionShortcutEvent {
        pub id: String,
    }
}

common_event_derives! {
    /// The key that takes the autocomplete suggestion was pressed and released.
    pub struct AutocompleteShortcutEvent {}
}

common_event_derives! {
    /// The mute key went down (`muted`) or up while a dictation records.
    pub struct MuteShortcutEvent {
        pub muted: bool,
    }
}

common_event_derives! {
    /// Start a meeting recording, or stop the one recording: its shortcut was
    /// pressed.
    pub struct MeetingShortcutEvent {}
}

common_event_derives! {
    /// Switch dictation to another preset: the next one when its shortcut
    /// was pressed (`preset` is none), or the one at `preset` when it was
    /// chosen in the tray menu.
    pub struct DictationPresetEvent {
        pub preset: Option<u32>,
    }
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

common_event_derives! {
    /// A Capture shortcut was pressed, or its menu bar item chosen.
    pub struct CaptureShortcutEvent {
        pub action: CaptureAction,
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

common_event_derives! {
    /// What the desktop did with Librelog's shortcuts on Wayland.
    pub struct DesktopShortcutsEvent {
        pub state: DesktopShortcutsState,
        pub shortcuts: Vec<DesktopShortcut>,
    }
}
