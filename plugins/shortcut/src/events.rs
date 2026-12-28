use anlg_global_shortcuts as shortcuts;
use anlg_global_shortcuts::{CaptureAction, DesktopShortcut, DesktopShortcutsState};

#[macro_export]
macro_rules! common_event_derives {
    ($item:item) => {
        #[derive(
            serde::Serialize, serde::Deserialize, Clone, specta::Type, tauri_specta::Event,
        )]
        $item
    };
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

common_event_derives! {
    /// A Capture shortcut was pressed, or its menu bar item chosen.
    pub struct CaptureShortcutEvent {
        pub action: CaptureAction,
    }
}

common_event_derives! {
    /// What the desktop did with Librelog's shortcuts on Wayland.
    pub struct DesktopShortcutsEvent {
        pub state: DesktopShortcutsState,
        pub shortcuts: Vec<DesktopShortcut>,
    }
}

impl From<shortcuts::ShortcutEvent> for ShortcutEvent {
    fn from(event: shortcuts::ShortcutEvent) -> Self {
        match event {
            shortcuts::ShortcutEvent::Pressed { source } => Self::Pressed { source },
            shortcuts::ShortcutEvent::Released => Self::Released,
            shortcuts::ShortcutEvent::ReleasedToSend => Self::ReleasedToSend,
            shortcuts::ShortcutEvent::Cancelled => Self::Cancelled,
            shortcuts::ShortcutEvent::Discarded => Self::Discarded,
            shortcuts::ShortcutEvent::CancelAsked => Self::CancelAsked,
            shortcuts::ShortcutEvent::HandsFree => Self::HandsFree,
        }
    }
}

impl From<shortcuts::AnnotateShortcutEvent> for AnnotateShortcutEvent {
    fn from(event: shortcuts::AnnotateShortcutEvent) -> Self {
        match event {
            shortcuts::AnnotateShortcutEvent::Start => Self::Start,
            shortcuts::AnnotateShortcutEvent::Stop => Self::Stop,
            shortcuts::AnnotateShortcutEvent::InkOn => Self::InkOn,
            shortcuts::AnnotateShortcutEvent::InkOff => Self::InkOff,
            shortcuts::AnnotateShortcutEvent::Escape => Self::Escape,
            shortcuts::AnnotateShortcutEvent::Pen => Self::Pen,
        }
    }
}

impl From<shortcuts::DesktopShortcuts> for DesktopShortcutsEvent {
    fn from(desktop: shortcuts::DesktopShortcuts) -> Self {
        Self {
            state: desktop.state,
            shortcuts: desktop.shortcuts,
        }
    }
}
