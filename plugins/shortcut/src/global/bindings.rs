//! What the Global Shortcuts portal binds. On Wayland every Librelog
//! shortcut lives in one portal session: desktops keep one shortcut set per
//! app, so a second session's set would replace the first's. [`Held`] stands
//! in for the OS in [`super::Keys`], so each family keeps the same rules as
//! on X11 (who yields to whom, partial Capture registration), and the session
//! binds whatever it holds.
//!
//! The portal only suggests each trigger: the desktop asks the user to
//! approve or change it, and keeps what it stored for an id over a later
//! suggestion (GNOME, KDE). So each id carries the trigger it asks for: a
//! shortcut changed in Settings is a new id, which the desktop asks about,
//! while an unchanged one keeps its id and any key the user gave it there.
//! A stable id rebound with a new suggestion would keep its old key: KDE's
//! portal takes the key kglobalaccel stored for an id over the suggestion,
//! and GNOME's keeps what it stored too. KDE also keeps every id it was
//! ever given, so [`stale`] names the ones a later session no longer binds
//! (see `portal::forget_stale`).

use std::cell::RefCell;

use tauri_plugin_global_shortcut::Shortcut;

use super::{Action, Backend, trigger::trigger_for};
use crate::CaptureAction;
use crate::chord::Chord;

/// Control+Alt+Escape is KWin's Kill Window.
const CANCEL_TRIGGER: &str = "CTRL+ALT+period";

/// The shortcuts held for the portal session, as the OS would hold them.
#[derive(Default)]
pub(super) struct Held(RefCell<Vec<(Shortcut, Action)>>, RefCell<Vec<HeldChord>>);

/// A modifier-only or mouse dictation shortcut: its position in the
/// configured list, and how Settings wrote it.
type HeldChord = (usize, Chord, String);

impl Backend for Held {
    fn register(&self, key: Shortcut, action: Action) -> Result<(), String> {
        let mut held = self.0.borrow_mut();
        if held.iter().any(|(other, _)| *other == key) {
            return Err("already registered".into());
        }
        held.push((key, action));
        Ok(())
    }

    fn unregister(&self, key: Shortcut) -> Result<(), String> {
        self.0.borrow_mut().retain(|(other, _)| *other != key);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Binding {
    pub id: String,
    pub description: String,
    pub trigger: String,
    pub does: Does,
    /// The Librelog shortcut it stands for; none for the cancel one.
    pub key: Option<Shortcut>,
    /// The modifiers alone or mouse button it stands for instead, and how
    /// Settings wrote them. Only a compositor binds these.
    pub chord: Option<(Chord, String)>,
}

/// `{base}-{trigger}`, with the trigger's `+` as `-`.
fn shortcut_id(base: &str, trigger: &str) -> String {
    format!("{base}-{}", trigger.replace('+', "-"))
}

/// Every id base [`Held::bindings`] gives out.
const BASES: &[&str] = &[
    "dictate",
    "cancel-dictation",
    "paste-last-dictation",
    "annotate",
    "paste-last-annotation",
    "capture-area",
    "capture-fullscreen",
    "capture-window",
    "capture-record",
    "capture-gif",
    "switch-dictation-preset",
    "transform-typed-text",
    "toggle-meeting",
    "dictation-action",
];

/// The ids among `known` (what the desktop keeps for Librelog) that Librelog
/// gave out once and `bound` no longer has. Ids it never gave out are left.
pub(super) fn stale(known: &[String], bound: &[String]) -> Vec<String> {
    known
        .iter()
        .filter(|id| !bound.contains(id))
        .filter(|id| {
            BASES.iter().any(|base| {
                id.strip_prefix(base)
                    .and_then(|rest| rest.strip_prefix('-'))
                    .and_then(|trigger| trigger.chars().last())
                    .is_some_and(|last| last.is_ascii_alphanumeric() || last == '_')
            })
        })
        .cloned()
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Does {
    Act(Action),
    /// Cancels dictation, and turns Annotate's ink off: Escape on X11.
    Cancel,
}

impl Held {
    /// Replaces the modifier-only and mouse shortcuts.
    pub fn set_chords(&self, chords: Vec<HeldChord>) {
        *self.1.borrow_mut() = chords;
    }

    /// The session's shortcuts in a stable order. Escape is never bound
    /// (the portal cannot take it only while dictating or inking, and would
    /// keep it from every app): a cancel shortcut, Control+Alt+period unless
    /// the user picks another, stands in for it while dictation or Annotate
    /// has a shortcut.
    #[cfg(target_os = "linux")]
    pub fn bindings(&self) -> Result<Vec<Binding>, String> {
        self.bindings_for(super::trigger::kde())
    }

    /// [`Self::bindings`] with its triggers in KDE's form or not.
    pub fn bindings_for(&self, kde: bool) -> Result<Vec<Binding>, String> {
        let mut held: Vec<(Shortcut, Action)> = self
            .0
            .borrow()
            .iter()
            .copied()
            .filter(|(_, action)| {
                !matches!(action, Action::Cancel | Action::AnnotatePen | Action::Mute)
            })
            .collect();
        held.sort_by_key(|(_, action)| order(*action));
        let mut bindings = Vec::new();
        let mut dictations = 0;
        for (key, action) in &held {
            let (base, description) = match action {
                Action::Dictate(_) => {
                    dictations += 1;
                    ("dictate".to_string(), dictate(dictations))
                }
                Action::PasteLast => (
                    "paste-last-dictation".into(),
                    "Paste the last Librelog dictation".into(),
                ),
                Action::Annotate => (
                    "annotate".into(),
                    "Start, stop or draw with Librelog Annotate".into(),
                ),
                Action::PasteLastAnnotation => (
                    "paste-last-annotation".into(),
                    "Paste the last Librelog annotation".into(),
                ),
                Action::Capture(capture) => capture_binding(*capture),
                Action::SwitchPreset => (
                    "switch-dictation-preset".into(),
                    "Switch the Librelog dictation preset".into(),
                ),
                Action::TransformTypedText => (
                    "transform-typed-text".into(),
                    "Clean up the selected text with Librelog".into(),
                ),
                Action::ToggleMeeting => (
                    "toggle-meeting".into(),
                    "Start or stop a Librelog meeting recording".into(),
                ),
                Action::Run(index) => (
                    "dictation-action".into(),
                    format!("Librelog dictation shortcut ({})", index + 1),
                ),
                Action::AcceptAutocomplete => (
                    "accept-autocomplete".into(),
                    "Accept the Librelog autocomplete suggestion".into(),
                ),
                Action::Cancel | Action::AnnotatePen | Action::Mute => continue,
            };
            let trigger = trigger_for(*key, kde)?;
            bindings.push(Binding {
                id: shortcut_id(&base, &trigger),
                description,
                trigger,
                does: Does::Act(*action),
                key: Some(*key),
                chord: None,
            });
        }
        let at = dictations;
        for (index, (source, chord, written)) in self.1.borrow().iter().enumerate() {
            dictations += 1;
            bindings.insert(
                at + index,
                Binding {
                    id: shortcut_id("dictate", written),
                    description: dictate(dictations),
                    trigger: written.clone(),
                    does: Does::Act(Action::Dictate(*source)),
                    key: None,
                    chord: Some((*chord, written.clone())),
                },
            );
        }
        if dictations > 0
            || held
                .iter()
                .any(|(_, action)| matches!(action, Action::Annotate))
        {
            let at = bindings
                .iter()
                .position(|binding| !matches!(binding.does, Does::Act(Action::Dictate(_))))
                .unwrap_or(bindings.len());
            bindings.insert(
                at,
                Binding {
                    id: shortcut_id("cancel-dictation", CANCEL_TRIGGER),
                    description: "Cancel Librelog dictation".into(),
                    trigger: CANCEL_TRIGGER.into(),
                    does: Does::Cancel,
                    key: None,
                    chord: None,
                },
            );
        }
        Ok(bindings)
    }
}

fn dictate(number: usize) -> String {
    if number == 1 {
        "Dictate with Librelog".to_string()
    } else {
        format!("Dictate with Librelog ({number})")
    }
}

fn order(action: Action) -> (u8, usize) {
    match action {
        Action::Dictate(source) => (0, source),
        Action::Cancel => (1, 0),
        Action::PasteLast => (2, 0),
        Action::Annotate => (3, 0),
        Action::PasteLastAnnotation => (4, 0),
        Action::Capture(capture) => (5, capture as usize),
        Action::SwitchPreset => (6, 0),
        Action::TransformTypedText => (7, 0),
        Action::ToggleMeeting => (8, 0),
        Action::AnnotatePen => (9, 0),
        Action::Run(index) => (10, index),
        Action::Mute => (11, 0),
        Action::AcceptAutocomplete => (12, 0),
    }
}

fn capture_binding(action: CaptureAction) -> (String, String) {
    let (id, description) = match action {
        CaptureAction::Area => ("capture-area", "Capture an area with Librelog"),
        CaptureAction::Fullscreen => ("capture-fullscreen", "Capture the screen with Librelog"),
        CaptureAction::Window => ("capture-window", "Capture a window with Librelog"),
        CaptureAction::Record => ("capture-record", "Record the screen with Librelog"),
        CaptureAction::Gif => ("capture-gif", "Record a GIF with Librelog"),
        CaptureAction::Replay => ("save-replay", "Save the last seconds with Librelog"),
        CaptureAction::Memory => ("screen-memory", "Pause Librelog's screen memory"),
    };
    (id.into(), description.into())
}

/// Whether the desktop's description of a trigger (`Ctrl+Alt+Space`,
/// `Press <ctrl><alt>space`) names the keys Librelog asked for
/// (`CTRL+ALT+space`).
pub(super) fn same_trigger(asked: &str, described: &str) -> bool {
    fn keys(trigger: &str) -> std::collections::BTreeSet<String> {
        let trigger = trigger.trim();
        let trigger = trigger.strip_prefix("Press ").unwrap_or(trigger);
        // KDE writes `Alt+$` and `Alt++`; GNOME `<alt>dollar`.
        let (trigger, plus) = match trigger.strip_suffix("++") {
            Some(rest) => (rest, true),
            None => (trigger, false),
        };
        let separators: &[char] = if trigger.contains('+') || plus {
            &['+']
        } else {
            &['<', '>', ' ']
        };
        trigger
            .split(separators)
            .chain(plus.then_some("plus"))
            .filter(|key| !key.is_empty())
            .map(|key| match key.to_lowercase().as_str() {
                "control" | "primary" => "ctrl".to_string(),
                "logo" | "meta" | "win" | "mod4" => "super".to_string(),
                "pgup" | "prior" => "page_up".to_string(),
                "pgdown" | "next" => "page_down".to_string(),
                key => symbol_name(key).unwrap_or(key).to_string(),
            })
            .collect()
    }
    keys(asked) == keys(described)
}

/// The xkb name of a symbol the desktop writes as itself.
fn symbol_name(key: &str) -> Option<&'static str> {
    let mut chars = key.chars();
    let (Some(symbol), None) = (chars.next(), chars.next()) else {
        return None;
    };
    Some(match symbol {
        '!' => "exclam",
        '@' => "at",
        '#' => "numbersign",
        '$' => "dollar",
        '%' => "percent",
        '^' => "asciicircum",
        '&' => "ampersand",
        '*' => "asterisk",
        '(' => "parenleft",
        ')' => "parenright",
        '_' => "underscore",
        '+' => "plus",
        '{' => "braceleft",
        '}' => "braceright",
        '|' => "bar",
        ':' => "colon",
        '"' => "quotedbl",
        '~' => "asciitilde",
        '<' => "less",
        '>' => "greater",
        '?' => "question",
        '.' => "period",
        ',' => "comma",
        '-' => "minus",
        '=' => "equal",
        '/' => "slash",
        ';' => "semicolon",
        '\'' => "apostrophe",
        '`' => "grave",
        '[' => "bracketleft",
        ']' => "bracketright",
        '\\' => "backslash",
        _ => return None,
    })
}

/// Paste shortcuts fire once the shortcut's keys are up: a Control+V sent
/// while its Alt or Shift is still down reaches the app as another chord.
/// A desktop that never reports the release pastes after [`RELEASE_WAIT`].
#[derive(Default)]
pub(super) struct ReleaseGate {
    presses: u64,
    pending: Option<u64>,
}

pub(super) const RELEASE_WAIT: std::time::Duration = std::time::Duration::from_millis(1_500);

impl ReleaseGate {
    /// A press: call [`Self::timed_out`] with it after [`RELEASE_WAIT`].
    pub fn press(&mut self) -> u64 {
        self.presses += 1;
        self.pending = Some(self.presses);
        self.presses
    }

    /// The release: whether it fires the paste.
    pub fn release(&mut self) -> bool {
        self.pending.take().is_some()
    }

    /// Whether `press`, still unreleased, fires now.
    pub fn timed_out(&mut self, press: u64) -> bool {
        if self.pending == Some(press) {
            self.pending = None;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Keys, parse_shortcut};
    use super::*;

    fn key(shortcut: &str) -> Shortcut {
        parse_shortcut(shortcut).unwrap()
    }

    fn ids(held: &Held) -> Vec<(String, String)> {
        held.bindings_for(false)
            .unwrap()
            .into_iter()
            .map(|binding| (binding.id, binding.trigger))
            .collect()
    }

    /// Wayland used to bind dictation and paste-last only: Annotate and
    /// Capture shortcuts answered "unavailable".
    #[test]
    fn one_portal_session_binds_every_family_with_the_x11_rules() {
        let held = Held::default();
        let mut keys = Keys::default();
        keys.set_capture(
            &held,
            vec![
                (CaptureAction::Area, Ok(key("Alt+Shift+Digit4"))),
                (CaptureAction::Gif, Ok(key("Alt+Shift+Digit6"))),
            ],
        )
        .unwrap();
        keys.add_dictation(
            &held,
            vec![(0, key("Control+Alt+Space")), (2, key("Alt+Shift+Digit6"))],
        )
        .unwrap();
        keys.set_paste_last(&held, Some(key("Alt+Shift+KeyV")))
            .unwrap();
        assert_eq!(
            keys.set_annotate(&held, Some(key("Alt+Shift+KeyV")), None),
            Err(super::super::TAKEN_BY_PASTE_LAST.into())
        );
        keys.set_annotate(
            &held,
            Some(key("Alt+Shift+KeyA")),
            Some(key("Alt+Shift+KeyP")),
        )
        .unwrap();
        keys.set_preset(&held, Some(key("Alt+Shift+KeyL"))).unwrap();

        // Capture's GIF gave way to the second dictation shortcut.
        assert_eq!(
            ids(&held),
            [
                ("dictate-CTRL-ALT-space", "CTRL+ALT+space"),
                ("dictate-ALT-SHIFT-6", "ALT+SHIFT+6"),
                ("cancel-dictation-CTRL-ALT-period", "CTRL+ALT+period"),
                ("paste-last-dictation-ALT-SHIFT-v", "ALT+SHIFT+v"),
                ("annotate-ALT-SHIFT-a", "ALT+SHIFT+a"),
                ("paste-last-annotation-ALT-SHIFT-p", "ALT+SHIFT+p"),
                ("capture-area-ALT-SHIFT-4", "ALT+SHIFT+4"),
                ("switch-dictation-preset-ALT-SHIFT-l", "ALT+SHIFT+l"),
            ]
            .map(|(id, trigger)| (id.to_string(), trigger.to_string()))
        );

        // Annotate alone still gets the cancel shortcut, to turn ink off.
        keys.remove_dictation(&held).unwrap();
        keys.set_paste_last(&held, None).unwrap();
        keys.set_capture(&held, vec![]).unwrap();
        keys.set_preset(&held, None).unwrap();
        assert_eq!(
            ids(&held).into_iter().map(|(id, _)| id).collect::<Vec<_>>(),
            [
                "cancel-dictation-CTRL-ALT-period",
                "annotate-ALT-SHIFT-a",
                "paste-last-annotation-ALT-SHIFT-p"
            ]
        );
        keys.set_annotate(&held, None, None).unwrap();
        assert!(held.bindings_for(false).unwrap().is_empty());
    }

    /// Ids used to be positions: a desktop kept the key it stored for
    /// `dictate-0`, so a shortcut changed in Settings never changed, and
    /// removing the first of two shortcuts moved the second onto its id.
    #[test]
    fn a_changed_shortcut_is_a_new_id_and_an_unchanged_one_keeps_its_own() {
        let held = Held::default();
        let mut keys = Keys::default();
        let dictation_ids = |held: &Held| -> Vec<String> {
            ids(held)
                .into_iter()
                .map(|(id, _)| id)
                .filter(|id| id.starts_with("dictate-"))
                .collect()
        };
        keys.add_dictation(
            &held,
            vec![(0, key("Control+Alt+Space")), (1, key("Alt+KeyD"))],
        )
        .unwrap();
        let second = dictation_ids(&held)[1].clone();
        keys.remove_dictation(&held).unwrap();
        keys.add_dictation(&held, vec![(0, key("Alt+KeyD"))])
            .unwrap();
        assert_eq!(dictation_ids(&held), [second]);
        keys.remove_dictation(&held).unwrap();
        keys.add_dictation(&held, vec![(0, key("Alt+KeyJ"))])
            .unwrap();
        assert_eq!(dictation_ids(&held), ["dictate-ALT-j"]);
    }

    /// A compositor that binds shortcuts itself takes a modifier alone.
    #[test]
    fn modifiers_alone_dictate_beside_the_keys() {
        let held = Held::default();
        let chord = crate::chord::parse("AltRight").unwrap().unwrap();
        held.set_chords(vec![(1, chord, "AltRight".into())]);
        assert_eq!(
            ids(&held).into_iter().map(|(id, _)| id).collect::<Vec<_>>(),
            ["dictate-AltRight", "cancel-dictation-CTRL-ALT-period"]
        );
        Keys::default()
            .add_dictation(&held, vec![(0, key("Alt+KeyD"))])
            .unwrap();
        assert_eq!(
            held.bindings_for(false)
                .unwrap()
                .into_iter()
                .map(|binding| binding.does)
                .collect::<Vec<_>>(),
            [
                Does::Act(Action::Dictate(0)),
                Does::Act(Action::Dictate(1)),
                Does::Cancel
            ]
        );
    }

    /// KDE kept every id a changed shortcut left behind, listed under
    /// Librelog in System Settings.
    #[test]
    fn only_ids_librelog_gave_out_and_no_longer_binds_are_stale() {
        let known = [
            "dictate-CTRL-ALT-space",
            "dictate-ALT-d",
            "capture-area-ALT-dollar",
            "capture-area-ALT-SHIFT-4",
            "dictate",
            "dictate-",
            "something-else",
        ]
        .map(String::from);
        let bound = ["dictate-CTRL-ALT-space", "capture-area-ALT-dollar"].map(String::from);
        assert_eq!(
            stale(&known, &bound),
            ["dictate-ALT-d", "capture-area-ALT-SHIFT-4"]
        );
    }

    #[test]
    fn the_desktops_own_wording_of_a_trigger_matches_what_was_asked() {
        assert!(same_trigger("CTRL+ALT+space", "Ctrl+Alt+Space"));
        assert!(same_trigger("CTRL+ALT+space", "Press <ctrl><alt>space"));
        assert!(same_trigger("LOGO+SHIFT+Page_Up", "Super+Shift+Page_Up"));
        assert!(same_trigger("CTRL+ALT+period", "Ctrl+Alt+."));
        assert!(same_trigger("ALT+dollar", "Alt+$"));
        assert!(same_trigger("ALT+plus", "Alt++"));
        assert!(same_trigger("ALT+SHIFT+4", "<Alt><Shift>4"));
        assert!(!same_trigger("CTRL+ALT+space", "Ctrl+Alt+D"));
        assert!(!same_trigger("CTRL+ALT+space", "Alt+Space"));
    }

    #[test]
    fn a_paste_shortcut_fires_once_on_release_or_after_the_wait() {
        let mut gate = ReleaseGate::default();
        let first = gate.press();
        assert!(gate.release());
        assert!(!gate.timed_out(first));
        assert!(!gate.release());

        // No release came: the wait fires it, and a late release does not.
        let second = gate.press();
        assert!(gate.timed_out(second));
        assert!(!gate.release());

        // A newer press supersedes an older one's wait.
        let third = gate.press();
        let fourth = gate.press();
        assert!(!gate.timed_out(third));
        assert!(gate.timed_out(fourth));
    }
}
