use crate::{CaptureAction, DesktopShortcut, DesktopShortcutsState};

/// What the shortcuts tell the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Dictation(ShortcutEvent),
    /// Paste the last dictation again: its shortcut was tapped. With `pick`,
    /// it was held: choose which dictation to paste first.
    PasteLast {
        pick: bool,
    },
    Annotate(AnnotateShortcutEvent),
    PasteLastAnnotation,
    Capture(CaptureAction),
    /// Switch dictation to its next preset.
    SwitchPreset,
    /// Transform the text selected in the focused app.
    TypedText,
    /// Start a meeting recording, or stop the one recording.
    Meeting,
    /// An action shortcut was pressed and released: `id` is the one it was
    /// configured with.
    Action {
        id: String,
    },
    /// The mute key went down (`muted`) or up while a dictation records.
    Mute {
        muted: bool,
    },
    /// The key that takes the autocomplete suggestion was pressed and released.
    Autocomplete,
    /// What the desktop did with Librelog's shortcuts on Wayland.
    Desktop(DesktopShortcuts),
    /// Every Librelog shortcut was paused, or resumed.
    Paused(bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

/// What the Annotate shortcut asks for, decided by its taps and holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopShortcuts {
    pub state: DesktopShortcutsState,
    pub shortcuts: Vec<DesktopShortcut>,
}
