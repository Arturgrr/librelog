//! Shortcuts as the settings keep them, shared with the current app: up to six
//! ways to press each, and whether it is on.

use gpui::{Keystroke, Modifiers, SharedString};
use serde_json::{Map, Value, json};

use crate::{
    hotkeys::Kind,
    i18n::{fill, tr},
    store::Settings,
};

pub const MAX_SHORTCUTS: usize = 6;
pub const DICTATION: &str = "dictation_shortcuts";
pub const PALETTE: &str = "command_palette_shortcut";
pub const VOICE_CHAT: &str = "voice_chat_shortcut";
const BESIDE: &str = "shortcut_bindings";
const DOUBLE_TAP: &str = "DoubleTap+";

/// Each modifier for either side, then its left and right keys.
const SIDES: [[&str; 3]; 4] = [
    ["Control", "ControlLeft", "ControlRight"],
    ["Alt", "AltLeft", "AltRight"],
    ["Shift", "ShiftLeft", "ShiftRight"],
    ["Super", "MetaLeft", "MetaRight"],
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Group {
    General,
    Meetings,
    Dictation,
    Captures,
    Annotate,
    Assistant,
}

/// One of the shortcuts that can be changed.
pub struct Shortcut {
    pub key: &'static str,
    /// Its row.
    pub id: &'static str,
    pub group: Group,
    pub kind: Kind,
    /// The switch that turns it off without losing its keys.
    pub switch: Option<&'static str>,
    pub description: fn() -> SharedString,
}

pub const SHORTCUTS: &[Shortcut] = &[
    Shortcut {
        key: PALETTE,
        id: "command-palette-shortcut",
        group: Group::General,
        kind: Kind::App,
        switch: None,
        description: || {
            tr(
                "Lists everything Librelog can do, such as starting a meeting or opening a settings page. Works while Librelog is in front.",
            )
        },
    },
    Shortcut {
        key: "meeting_shortcut",
        id: "meeting-shortcut",
        group: Group::Meetings,
        kind: Kind::Action,
        switch: None,
        description: || {
            tr(
                "Starts recording a meeting in a new note from any app, and stops the meeting being recorded.",
            )
        },
    },
    Shortcut {
        key: DICTATION,
        id: "dictation-shortcuts",
        group: Group::Dictation,
        kind: Kind::Dictation,
        switch: None,
        description: || {
            tr(
                "Each one starts dictation, the way its mode says. Modifiers alone and mouse buttons work too.",
            )
        },
    },
    Shortcut {
        key: "dictation_raw_shortcut",
        id: "raw-dictation-shortcut",
        group: Group::Dictation,
        kind: Kind::Dictation,
        switch: None,
        description: || {
            tr(
                "Types exactly what was heard, skipping replacements, Dictionary spellings, styles, AI and spoken commands.",
            )
        },
    },
    Shortcut {
        key: "dictation_cleanup_shortcut",
        id: "cleanup-dictation-shortcut",
        group: Group::Dictation,
        kind: Kind::Dictation,
        switch: None,
        description: || {
            tr("Cleans up the dictation with your AI model even while Clean up with AI is off.")
        },
    },
    Shortcut {
        key: "dictation_memo_shortcut",
        id: "memo-shortcut",
        group: Group::Dictation,
        kind: Kind::Dictation,
        switch: None,
        description: || tr("Saves what you say as a new note in Librelog instead of typing it."),
    },
    Shortcut {
        key: "dictation_cancel_shortcut",
        id: "cancel-shortcut",
        group: Group::Dictation,
        kind: Kind::Cancel,
        switch: None,
        description: || {
            if cfg!(target_os = "linux") {
                tr(
                    "Cancels the dictation you are recording, or else the last one still being transcribed. On Wayland, use Control + Alt + period instead.",
                )
            } else {
                tr(
                    "Cancels the dictation you are recording, or else the last one still being transcribed. A dictation longer than 10 seconds asks for a second press.",
                )
            }
        },
    },
    Shortcut {
        key: "dictation_mute_shortcut",
        id: "mute-shortcut",
        group: Group::Dictation,
        kind: Kind::Mute,
        switch: Some("dictation_mute_enabled"),
        description: || {
            if cfg!(target_os = "linux") {
                tr(
                    "While dictating, hold the mute key to leave out what the microphone hears until you let go. Not available on Wayland.",
                )
            } else {
                tr(
                    "While dictating, hold the mute key to leave out what the microphone hears until you let go.",
                )
            }
        },
    },
    Shortcut {
        key: "dictation_paste_last_shortcut",
        id: "paste-last-shortcut",
        group: Group::Dictation,
        kind: Kind::Action,
        switch: Some("dictation_paste_last_enabled"),
        description: || {
            tr(
                "Pastes your last dictation into the focused app again. Hold it to choose which dictation to paste.",
            )
        },
    },
    Shortcut {
        key: "dictation_paste_raw_shortcut",
        id: "paste-raw-shortcut",
        group: Group::Dictation,
        kind: Kind::Action,
        switch: None,
        description: || {
            tr(
                "Pastes your last dictation exactly as it was heard, before cleanup, prompts, replacements or spoken commands.",
            )
        },
    },
    Shortcut {
        key: "dictation_repeat_shortcut",
        id: "repeat-dictation-shortcut",
        group: Group::Dictation,
        kind: Kind::Action,
        switch: None,
        description: || {
            tr(
                "Processes the words of your last dictation again with the settings, prompt and app of now, and types the result.",
            )
        },
    },
    Shortcut {
        key: "dictation_undo_shortcut",
        id: "undo-dictation-shortcut",
        group: Group::Dictation,
        kind: Kind::Action,
        switch: None,
        description: || {
            tr(
                "Erases the text your last dictation typed, as long as it is still right before the cursor.",
            )
        },
    },
    Shortcut {
        key: "dictation_preset_shortcut",
        id: "switch-preset-shortcut",
        group: Group::Dictation,
        kind: Kind::Action,
        switch: None,
        description: || {
            tr(
                "Switches dictation to the next preset. During a dictation, the switch waits until it finishes.",
            )
        },
    },
    Shortcut {
        key: "dictation_scratchpad_shortcut",
        id: "scratchpad-shortcut",
        group: Group::Dictation,
        kind: Kind::Action,
        switch: None,
        description: || {
            tr(
                "Opens a small notes window that stays in front of other apps, and puts it away when pressed again.",
            )
        },
    },
    #[cfg(not(windows))]
    Shortcut {
        key: "dictation_typed_text_shortcut",
        id: "typed-text-shortcut",
        group: Group::Dictation,
        kind: Kind::Action,
        switch: None,
        description: || {
            tr(
                "Select text in any app and press it: your AI model cleans it up as it would a dictation.",
            )
        },
    },
    Shortcut {
        key: "capture_shortcut_area",
        id: "capture-area-shortcut",
        group: Group::Captures,
        kind: Kind::Action,
        switch: None,
        description: || {
            if cfg!(target_os = "linux") {
                tr(
                    "Opens your desktop's screenshot tool, where you pick an area, a window or the screen.",
                )
            } else {
                tr("Drag over what you want. Space switches to picking a window.")
            }
        },
    },
    Shortcut {
        key: "capture_shortcut_fullscreen",
        id: "capture-fullscreen-shortcut",
        group: Group::Captures,
        kind: Kind::Action,
        switch: None,
        description: || {
            if cfg!(target_os = "linux") {
                tr("Takes the whole screen at once.")
            } else {
                tr("Takes the display under the pointer at once.")
            }
        },
    },
    Shortcut {
        key: "capture_shortcut_window",
        id: "capture-window-shortcut",
        group: Group::Captures,
        kind: Kind::Action,
        switch: None,
        description: || {
            if cfg!(target_os = "linux") {
                tr("Opens your desktop's screenshot tool, where you pick the window.")
            } else {
                tr("Click the window you want.")
            }
        },
    },
    Shortcut {
        key: "capture_shortcut_record",
        id: "capture-record-shortcut",
        group: Group::Captures,
        kind: Kind::Action,
        switch: None,
        description: || {
            tr("Records a movie of an area, a window or the whole screen. Press it again to stop.")
        },
    },
    Shortcut {
        key: "capture_shortcut_gif",
        id: "capture-gif-shortcut",
        group: Group::Captures,
        kind: Kind::Action,
        switch: None,
        description: || tr("Records an animated GIF. Press it again to stop."),
    },
    Shortcut {
        key: "replay_shortcut",
        id: "replay-shortcut",
        group: Group::Captures,
        kind: Kind::Action,
        switch: None,
        description: || tr("Saves the last 15 seconds as a video, in any app."),
    },
    Shortcut {
        key: "screen_memory_shortcut",
        id: "screen-memory-shortcut",
        group: Group::Captures,
        kind: Kind::Action,
        switch: None,
        description: || tr("Pauses the screen memory, or resumes it."),
    },
    Shortcut {
        key: "annotate_shortcut",
        id: "annotate-shortcut",
        group: Group::Annotate,
        kind: Kind::Action,
        switch: None,
        description: || {
            if cfg!(target_os = "linux") {
                tr(
                    "Press to start recording the screen you share, and again to finish. While recording, hold it to draw, for up to 8 seconds at a time.",
                )
            } else {
                tr(
                    "Press to start recording the display under the pointer, and again to finish. While recording, hold it to draw.",
                )
            }
        },
    },
    Shortcut {
        key: "annotate_paste_shortcut",
        id: "annotate-paste-shortcut",
        group: Group::Annotate,
        kind: Kind::Action,
        switch: None,
        description: || {
            tr("Pastes the contact sheet's file path, then the summary, into the focused app.")
        },
    },
    Shortcut {
        key: "annotate_pen_shortcut",
        id: "annotate-pen-shortcut",
        group: Group::Annotate,
        kind: Kind::Action,
        switch: None,
        description: || {
            if cfg!(target_os = "linux") {
                tr(
                    "Turns drawing on or off while recording; the rest of the time the keys type as usual. Not available on Wayland.",
                )
            } else {
                tr(
                    "Turns drawing on or off while recording; the rest of the time the keys type as usual.",
                )
            }
        },
    },
    Shortcut {
        key: "coding_task_shortcut",
        id: "coding-task-shortcut",
        group: Group::Assistant,
        kind: Kind::Action,
        switch: None,
        description: || {
            tr(
                "Press it, say what the coding agent should do and press it again. You check the text before it runs. Needs dictation on.",
            )
        },
    },
    // No voice of Windows is spoken with yet.
    #[cfg(not(windows))]
    Shortcut {
        key: VOICE_CHAT,
        id: "voice-chat-shortcut",
        group: Group::Assistant,
        kind: Kind::Action,
        switch: None,
        description: || tr("Opens the chat and starts listening. Press it again to end."),
    },
];

impl Shortcut {
    pub fn of(key: &str) -> &'static Self {
        SHORTCUTS
            .iter()
            .find(|shortcut| shortcut.key == key)
            .expect("a shortcut of the table")
    }

    /// Taken only while its feature has something to do, so it fights with none.
    pub fn is_held_in_context(&self) -> bool {
        matches!(self.kind, Kind::Cancel | Kind::Mute)
    }

    /// The switch of its feature: while that is off, its keys are free.
    fn feature(&self) -> Option<&'static str> {
        match self.group {
            Group::General | Group::Meetings => None,
            Group::Dictation => Some("dictation_enabled"),
            Group::Captures => match self.key {
                "replay_shortcut" => Some("replay_enabled"),
                "screen_memory_shortcut" => Some("screen_memory_enabled"),
                _ => Some("capture_enabled"),
            },
            Group::Annotate => Some("annotate_enabled"),
            // The voice chat asks for dictation itself.
            Group::Assistant => (self.key == "coding_task_shortcut").then_some("dictation_enabled"),
        }
    }
}

/// How a shortcut of dictation starts and ends it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Mode {
    HoldOrDoubleTap,
    Hold,
    #[default]
    Tap,
    DoubleTap,
}

impl Mode {
    pub const ALL: [Self; 4] = [
        Self::HoldOrDoubleTap,
        Self::Hold,
        Self::Tap,
        Self::DoubleTap,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::HoldOrDoubleTap => "holdOrDoubleTap",
            Self::Hold => "hold",
            Self::Tap => "tap",
            Self::DoubleTap => "doubleTap",
        }
    }

    fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.name() == name)
    }

    pub fn label(self) -> SharedString {
        match self {
            Self::HoldOrDoubleTap => tr("Hold or double-tap"),
            Self::Hold => tr("Hold"),
            Self::Tap => tr("Tap"),
            Self::DoubleTap => tr("Double tap"),
        }
    }

    pub fn caption(self) -> SharedString {
        match self {
            Self::HoldOrDoubleTap => tr("Hold to talk, or double-tap to talk hands-free"),
            Self::Hold => tr("Hold to talk, let go to finish"),
            Self::Tap => tr("Tap to talk hands-free, tap again to finish"),
            Self::DoubleTap => tr("Double-tap to talk hands-free, tap again to finish"),
        }
    }

    /// Builds from before the modes know only this.
    fn is_hands_free(self) -> bool {
        self != Self::Hold && self != Self::HoldOrDoubleTap
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Binding {
    pub shortcut: String,
    /// Only those of dictation have one.
    pub mode: Option<Mode>,
}

impl Binding {
    pub fn new(shortcut: impl Into<String>) -> Self {
        Self {
            shortcut: shortcut.into(),
            mode: None,
        }
    }

    fn is_like(&self, other: &Self) -> bool {
        identity(&self.shortcut) == identity(&other.shortcut) && self.mode == other.mode
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bindings {
    pub on: bool,
    pub list: Vec<Binding>,
}

impl Bindings {
    pub fn are_usual(&self, usual: &[Binding]) -> bool {
        self.list.len() == usual.len()
            && self
                .list
                .iter()
                .zip(usual)
                .all(|(one, other)| one.is_like(other))
    }

    pub fn has(&self, shortcut: &str) -> bool {
        self.list
            .iter()
            .any(|binding| identity(&binding.shortcut) == identity(shortcut))
    }
}

pub fn usual(shortcut: &Shortcut) -> Vec<Binding> {
    let value = anlg_settings_core::setting(shortcut.key).default_value();
    let text = value.as_ref().and_then(Value::as_str).unwrap_or_default();
    if shortcut.key == DICTATION {
        let list: Vec<String> = serde_json::from_str(text).unwrap_or_default();
        return list
            .into_iter()
            .map(|shortcut| Binding {
                shortcut,
                mode: Some(Mode::Tap),
            })
            .collect();
    }
    (!text.is_empty())
        .then(|| Binding::new(text))
        .into_iter()
        .collect()
}

fn beside(settings: &Settings) -> Map<String, Value> {
    serde_json::from_str(&settings.text(BESIDE)).unwrap_or_default()
}

fn off_list(entry: &Value) -> Option<Vec<Binding>> {
    let binding = |entry: &Value| {
        Some(Binding {
            shortcut: entry["shortcut"].as_str()?.to_owned(),
            mode: entry["mode"].as_str().and_then(Mode::parse),
        })
    };
    Some(
        entry["off"]
            .as_array()?
            .iter()
            .filter_map(binding)
            .collect(),
    )
}

/// The setting holds the first way to press it, for everything that reads only
/// one; the others are beside it.
pub fn read(shortcut: &Shortcut, settings: &Settings) -> Bindings {
    let beside = beside(settings);
    let entry = beside.get(shortcut.key).unwrap_or(&Value::Null);
    let off = off_list(entry);
    if shortcut.key == DICTATION {
        let list = dictation_bindings(settings);
        return if list.is_empty() {
            Bindings {
                on: false,
                list: off.unwrap_or_default(),
            }
        } else {
            Bindings { on: true, list }
        };
    }
    let main = settings.text(shortcut.key);
    if let (true, Some(list)) = (main.is_empty(), off) {
        return Bindings { on: false, list };
    }
    let mut list = if !main.is_empty() {
        vec![Binding::new(main)]
    } else if shortcut.is_held_in_context() {
        usual(shortcut)
    } else {
        Vec::new()
    };
    let more = entry["more"].as_array().into_iter().flatten();
    list.extend(
        more.filter_map(Value::as_str)
            .filter(|more| !more.is_empty())
            .map(Binding::new),
    );
    Bindings {
        on: !list.is_empty() && shortcut.switch.is_none_or(|switch| settings.is_on(switch)),
        list,
    }
}

fn dictation_bindings(settings: &Settings) -> Vec<Binding> {
    let modes = settings.list("dictation_shortcut_modes");
    let usual = if settings.is_on("dictation_hands_free") {
        Mode::Tap
    } else {
        Mode::HoldOrDoubleTap
    };
    let only = settings.text("dictation_shortcut");
    let list = if settings.row(DICTATION).is_none() && settings.row("dictation_shortcut").is_some()
    {
        vec![only.into()]
    } else {
        settings.list(DICTATION)
    };
    list.iter()
        .enumerate()
        .filter_map(|(at, shortcut)| {
            let shortcut = shortcut.as_str().filter(|shortcut| !shortcut.is_empty())?;
            let mode = modes.get(at).and_then(|mode| Mode::parse(mode.as_str()?));
            Some(Binding {
                shortcut: shortcut.to_owned(),
                mode: Some(mode.unwrap_or(usual)),
            })
        })
        .collect()
}

/// The settings that hold `next`.
pub fn write(shortcut: &Shortcut, next: &Bindings, settings: &Settings) -> Vec<(String, Value)> {
    let list = &next.list[..next.list.len().min(MAX_SHORTCUTS)];
    let mut beside = beside(settings);
    beside.remove(shortcut.key);
    // With a switch of its own, it keeps its keys where they are.
    let on = !list.is_empty() && (next.on || shortcut.switch.is_some());
    let is_list = shortcut.key == DICTATION;
    if !on {
        let off: Vec<Value> = list
            .iter()
            .map(|binding| match binding.mode {
                Some(mode) => json!({ "shortcut": binding.shortcut, "mode": mode.name() }),
                None => json!({ "shortcut": binding.shortcut }),
            })
            .collect();
        beside.insert(shortcut.key.into(), json!({ "off": off }));
    } else if list.len() > 1 && !is_list {
        let more: Vec<_> = list[1..].iter().map(|binding| &binding.shortcut).collect();
        beside.insert(shortcut.key.into(), json!({ "more": more }));
    }
    let mut values = vec![(BESIDE.to_owned(), Value::Object(beside).to_string().into())];
    let mut set = |key: &str, value: Value| values.push((key.to_owned(), value));
    let stored = if on { list } else { &[] };
    if is_list {
        let keys: Vec<_> = stored.iter().map(|binding| &binding.shortcut).collect();
        let mode = |binding: &Binding| binding.mode.unwrap_or_default();
        let modes: Vec<_> = stored.iter().map(|binding| mode(binding).name()).collect();
        set(DICTATION, json!(keys).to_string().into());
        set("dictation_shortcut_modes", json!(modes).to_string().into());
        // Builds from before the modes read only the first one.
        if let Some(first) = stored.first() {
            set("dictation_shortcut", first.shortcut.clone().into());
            set("dictation_hands_free", mode(first).is_hands_free().into());
        }
        return values;
    }
    let first = stored.first().map(|binding| binding.shortcut.as_str());
    set(shortcut.key, first.unwrap_or_default().into());
    if let Some(switch) = shortcut.switch {
        set(switch, (next.on && !list.is_empty()).into());
    }
    values
}

/// The key that another shortcut has too, and whose it is.
pub fn conflict(shortcut: &Shortcut, settings: &Settings) -> Option<(String, &'static Shortcut)> {
    let works = |shortcut: &Shortcut| {
        !shortcut.is_held_in_context()
            && shortcut
                .feature()
                .is_none_or(|feature| settings.is_on(feature))
    };
    if !works(shortcut) {
        return None;
    }
    let own = read(shortcut, settings);
    own.list.iter().filter(|_| own.on).find_map(|binding| {
        let other = SHORTCUTS.iter().find(|other| {
            let bindings = read(other, settings);
            other.key != shortcut.key
                && works(other)
                && bindings.on
                && bindings.has(&binding.shortcut)
        })?;
        Some((binding.shortcut.clone(), other))
    })
}

/// Shortcuts that differ only in the order or the spelling of their modifiers
/// are the same one.
pub fn identity(shortcut: &str) -> String {
    if shortcut.starts_with(DOUBLE_TAP) {
        return shortcut.to_owned();
    }
    let mut parts: Vec<String> = shortcut
        .to_lowercase()
        .split('+')
        .map(|part| {
            match part {
                "ctrl" => "control",
                "option" => "alt",
                "meta" | "command" | "cmd" => "super",
                other => other,
            }
            .to_owned()
        })
        .collect();
    let is_modifier = |part: &String| {
        part == "fn"
            || SIDES
                .iter()
                .flatten()
                .any(|side| side.eq_ignore_ascii_case(part))
    };
    let key = parts.pop_if(|last| !is_modifier(last));
    parts.sort();
    parts.dedup();
    parts.extend(key);
    parts.join("+")
}

/// The sides of a shortcut that is one modifier alone.
pub fn sides(shortcut: &str) -> Option<&'static [&'static str; 3]> {
    SIDES.iter().find(|sides| sides.contains(&shortcut))
}

/// What is drawn for each of its keys.
pub fn labels(shortcut: &str) -> Vec<SharedString> {
    match shortcut.strip_prefix(DOUBLE_TAP) {
        Some(key) => vec![label(key), "×2".into()],
        None => shortcut.split('+').map(label).collect(),
    }
}

pub fn written(shortcut: &str) -> String {
    labels(shortcut).join(" ")
}

fn label(key: &str) -> SharedString {
    let mac = cfg!(target_os = "macos");
    let modifier = |name: &str| match (name, mac) {
        ("Control", true) => "⌃",
        ("Control", false) => "Ctrl",
        ("Alt", true) => "⌥",
        ("Alt", false) => "Alt",
        ("Shift", true) => "⇧",
        ("Shift", false) => "Shift",
        (_, true) => "⌘",
        (_, false) => "Super",
    };
    for [either, left, right] in SIDES {
        let name = modifier(either);
        if key == either {
            return name.into();
        }
        if key == left {
            return if mac {
                format!("L{name}").into()
            } else {
                fill(tr("Left {name}"), "name", name)
            };
        }
        if key == right {
            return if mac {
                format!("R{name}").into()
            } else {
                fill(tr("Right {name}"), "name", name)
            };
        }
    }
    if let Some(button) = key.strip_prefix("Mouse") {
        return fill(tr("Mouse {button}"), "button", button);
    }
    match key {
        "Fn" => tr("Fn / Globe"),
        "RightCommand" => tr("Right Command"),
        "CapsLock" => tr("⇪ Caps Lock"),
        "ArrowLeft" => "←".into(),
        "ArrowRight" => "→".into(),
        "ArrowUp" => "↑".into(),
        "ArrowDown" => "↓".into(),
        key => key
            .strip_prefix("Key")
            .or_else(|| key.strip_prefix("Digit"))
            .unwrap_or(key)
            .to_owned()
            .into(),
    }
}

/// The modifiers that are down, as shortcuts write them.
pub fn held(modifiers: Modifiers) -> Vec<&'static str> {
    [
        (modifiers.control, "Control"),
        (modifiers.alt, "Alt"),
        (modifiers.shift, "Shift"),
        (modifiers.platform, "Super"),
        (modifiers.function, "Fn"),
    ]
    .into_iter()
    .filter_map(|(down, name)| down.then_some(name))
    .collect()
}

/// What was pressed, as the shortcuts are written: by the place of the key on an
/// American keyboard. `down` are the modifiers, that the window leaves out of
/// the letters they change.
pub fn pressed(keystroke: &Keystroke, down: Modifiers) -> Option<String> {
    let (code, shifted) = code(&keystroke.key)?;
    let modifiers = keystroke.modifiers;
    // The arrows and the like come with Fn on a Mac.
    let all = Modifiers {
        control: modifiers.control || down.control,
        alt: modifiers.alt || down.alt,
        shift: modifiers.shift || down.shift || shifted,
        platform: modifiers.platform || down.platform,
        function: false,
    };
    let mut parts: Vec<String> = held(all).into_iter().map(str::to_owned).collect();
    parts.push(code);
    Some(parts.join("+"))
}

/// Whether these keys open the palette. Those without Ctrl or ⌘ still type into
/// a text while `writes`.
pub fn opens_palette(
    settings: &Settings,
    keystroke: &Keystroke,
    down: Modifiers,
    writes: bool,
) -> bool {
    let all = keystroke.modifiers | down;
    if !all.modified() || (writes && !all.control && !all.platform) {
        return false;
    }
    let state = read(Shortcut::of(PALETTE), settings);
    state.on && pressed(keystroke, down).is_some_and(|keys| state.has(&keys))
}

/// Why a shortcut can't be one of those that only work inside the app.
pub fn refused_inside(shortcut: &str) -> Option<SharedString> {
    let whole = identity(shortcut);
    let Some((modifiers, key)) = whole.rsplit_once('+') else {
        return Some(tr("Use a key with a modifier, such as ⌘ or Ctrl."));
    };
    let main = if cfg!(target_os = "macos") {
        "super"
    } else {
        "control"
    };
    let own = ["keyk", "keyn", "keyq", "backslash", "comma"];
    (modifiers == main && own.contains(&key))
        .then(|| tr("Librelog already uses this shortcut. Choose another one."))
}

/// The code of a key, and whether its symbol takes Shift.
fn code(key: &str) -> Option<(String, bool)> {
    const SYMBOLS: [(&str, &str, &str); 21] = [
        ("1", "!", "Digit1"),
        ("2", "@", "Digit2"),
        ("3", "#", "Digit3"),
        ("4", "$", "Digit4"),
        ("5", "%", "Digit5"),
        ("6", "^", "Digit6"),
        ("7", "&", "Digit7"),
        ("8", "*", "Digit8"),
        ("9", "(", "Digit9"),
        ("0", ")", "Digit0"),
        ("-", "_", "Minus"),
        ("=", "+", "Equal"),
        ("[", "{", "BracketLeft"),
        ("]", "}", "BracketRight"),
        ("\\", "|", "Backslash"),
        (";", ":", "Semicolon"),
        ("'", "\"", "Quote"),
        ("`", "~", "Backquote"),
        (",", "<", "Comma"),
        (".", ">", "Period"),
        ("/", "?", "Slash"),
    ];
    if let Some((_, shifted, code)) = SYMBOLS
        .iter()
        .find(|(plain, shifted, _)| key == *plain || key == *shifted)
    {
        return Some((code.to_string(), key == *shifted));
    }
    let code = match key {
        "enter" => "Enter",
        "tab" => "Tab",
        "space" | " " => "Space",
        "backspace" => "Backspace",
        "delete" => "Delete",
        "insert" => "Insert",
        "home" => "Home",
        "end" => "End",
        "pageup" => "PageUp",
        "pagedown" => "PageDown",
        "left" => "ArrowLeft",
        "right" => "ArrowRight",
        "up" => "ArrowUp",
        "down" => "ArrowDown",
        _ => {
            let mut letters = key.chars();
            return match (letters.next(), letters.as_str()) {
                (Some(letter), "") if letter.is_ascii_alphabetic() => {
                    Some((format!("Key{}", letter.to_ascii_uppercase()), false))
                }
                (Some('f'), number) if (1..=24).contains(&number.parse().unwrap_or(0)) => {
                    Some((format!("F{number}"), false))
                }
                _ => None,
            };
        }
    };
    Some((code.to_owned(), false))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(settings: &mut Settings, key: &str, next: &Bindings) -> Bindings {
        let shortcut = Shortcut::of(key);
        for (key, value) in write(shortcut, next, settings) {
            settings.set(&key, value);
        }
        read(shortcut, settings)
    }

    #[test]
    fn a_shortcut_keeps_its_keys_while_it_is_off() {
        let mut settings = Settings::default();
        let next = Bindings {
            on: true,
            list: ["Control+Alt+KeyA", "Control+Alt+KeyB"]
                .map(Binding::new)
                .into(),
        };
        let key = "annotate_shortcut";
        assert_eq!(after(&mut settings, key, &next), next);
        assert_eq!(settings.text(key), "Control+Alt+KeyA");
        let off = Bindings { on: false, ..next };
        assert_eq!(after(&mut settings, key, &off), off);
        assert_eq!(settings.text(key), "");
    }

    #[test]
    fn those_of_dictation_have_modes_and_older_builds_see_the_first() {
        let mut settings = Settings::default();
        let binding = |shortcut: &str, mode| Binding {
            shortcut: shortcut.into(),
            mode: Some(mode),
        };
        let next = Bindings {
            on: true,
            list: vec![
                binding("AltRight", Mode::Hold),
                binding("Control+Alt+Space", Mode::DoubleTap),
            ],
        };
        assert_eq!(after(&mut settings, DICTATION, &next), next);
        assert_eq!(settings.text("dictation_shortcut"), "AltRight");
        assert!(!settings.is_on("dictation_hands_free"));
        let off = Bindings { on: false, ..next };
        assert_eq!(after(&mut settings, DICTATION, &off), off);
        assert!(settings.list(DICTATION).is_empty());
    }

    #[test]
    fn a_switch_of_its_own_turns_a_shortcut_off() {
        let mut settings = Settings::default();
        let key = "dictation_mute_shortcut";
        let next = Bindings {
            on: false,
            list: vec![Binding::new("F9")],
        };
        assert_eq!(after(&mut settings, key, &next), next);
        assert_eq!(settings.text(key), "F9");
        let on = Bindings { on: true, ..next };
        assert_eq!(after(&mut settings, key, &on), on);
    }

    #[test]
    fn two_shortcuts_can_not_have_the_same_keys() {
        let mut settings = Settings::default();
        for key in ["annotate_enabled", "dictation_enabled"] {
            settings.set(key, true.into());
        }
        settings.set("annotate_shortcut", "Alt+Control+KeyA".into());
        settings.set("dictation_raw_shortcut", "ctrl+Alt+KeyA".into());
        let of = |settings: &Settings, key| {
            conflict(Shortcut::of(key), settings).map(|(_, other)| other.key)
        };
        assert_eq!(
            of(&settings, "annotate_shortcut"),
            Some("dictation_raw_shortcut")
        );
        settings.set("dictation_enabled", false.into());
        assert_eq!(of(&settings, "annotate_shortcut"), None);
    }

    #[test]
    fn what_is_pressed_is_written_by_the_place_of_the_key() {
        let down = Modifiers {
            shift: true,
            control: true,
            ..Default::default()
        };
        let press = |key: &str| {
            let key = Keystroke {
                key: key.into(),
                ..Default::default()
            };
            pressed(&key, down)
        };
        assert_eq!(press("d").as_deref(), Some("Control+Shift+KeyD"));
        assert_eq!(press("!").as_deref(), Some("Control+Shift+Digit1"));
        assert_eq!(press("f13").as_deref(), Some("Control+Shift+F13"));
        assert_eq!(press("dead_acute"), None);
    }
}
