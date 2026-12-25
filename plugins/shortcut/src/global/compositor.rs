//! Shortcuts bound straight with the Wayland compositor, through
//! `xx-hotkey-v1` ([`anlg_wayland_input::hotkeys`]), where it offers it: the
//! keys are exactly those of Settings, no prompt asks for them, and a
//! modifier alone or a mouse button works too. [`super::portal`] serves every
//! other desktop, and one that refuses them all.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use anlg_wayland_input::hotkeys::{self, Answer, Answers, Hotkey, Hotkeys, Modifiers, Trigger};
use tauri::Manager;
use tauri_plugin_global_shortcut::{Modifiers as Held, Shortcut};

use super::bindings::Binding;
use super::desktop::Triggers;
use super::portal::Handler;
use crate::chord::{Chord, Modifier, Side};
use crate::{annotate, press};

/// `BTN_MIDDLE`, and `BTN_SIDE` to `BTN_TASK` for Librelog's buttons 4 to 8.
fn button_code(number: u8) -> Option<u32> {
    match number {
        3 => Some(0x112),
        4..=8 => Some(0x113 + u32::from(number - 4)),
        _ => None,
    }
}

/// Whether this compositor binds shortcuts itself, asked once.
pub fn offered() -> bool {
    static OFFERED: OnceLock<bool> = OnceLock::new();
    *OFFERED.get_or_init(|| super::uses_portal() && hotkeys::offered())
}

/// Whether the compositor could bind `chord`.
pub fn supports(chord: &Chord) -> bool {
    !chord_triggers(chord).is_empty()
}

pub struct Registration {
    hotkeys: Hotkeys,
    ended: Arc<AtomicBool>,
}

impl Registration {
    /// Frees every key; those still down are let go first.
    pub async fn close(self) {
        let _ = tauri::async_runtime::spawn_blocking(move || drop(self.hotkeys)).await;
    }

    pub fn ended(&self) -> bool {
        self.ended.load(Ordering::SeqCst)
    }
}

/// Binds `bindings` and acts on their presses and releases until the
/// registration closes or the compositor goes away, which calls `on_end`.
/// `on_answers` hears the ones it withdraws later.
pub async fn bind(
    app: tauri::AppHandle,
    bindings: Vec<Binding>,
    on_answers: impl Fn(Triggers) + Send + 'static,
    on_end: impl FnOnce() + Send + 'static,
) -> Result<(Registration, Triggers), String> {
    let wanted: Vec<Hotkey> = bindings
        .iter()
        .map(|binding| Hotkey {
            id: binding.id.clone(),
            description: binding.description.clone(),
            triggers: triggers(binding),
        })
        .collect();
    let keys: Vec<(String, String)> = bindings
        .iter()
        .map(|binding| (binding.id.clone(), binding.trigger.clone()))
        .collect();
    let told = keys.clone();
    let handler = Handler::new(bindings);
    let ended = Arc::new(AtomicBool::new(false));
    let over = ended.clone();
    let mut on_end = Some(on_end);
    let on_event = move |event| match event {
        hotkeys::Event::Pressed(id) => handler.on(&app, &id, true),
        hotkeys::Event::Released(id) => {
            anlg_desktop_portal::note_shortcut_release();
            handler.on(&app, &id, false);
        }
        hotkeys::Event::Answered(answers) => on_answers(answered(&told, &answers)),
        hotkeys::Event::Ended => {
            tracing::warn!("the compositor closed Librelog's shortcuts");
            over.store(true, Ordering::SeqCst);
            app.state::<annotate::AnnotateGesture>().release_key();
            press::keys_lost(&app);
            if let Some(on_end) = on_end.take() {
                on_end();
            }
        }
    };
    let app_id = anlg_desktop_portal::app_id().unwrap_or_else(|| "com.librelog.app".into());
    let (hotkeys, answers) =
        tauri::async_runtime::spawn_blocking(move || Hotkeys::bind(&app_id, wanted, on_event))
            .await
            .map_err(|error| error.to_string())??;
    if !answers.values().any(|answer| *answer == Answer::Bound) {
        let _ = tauri::async_runtime::spawn_blocking(move || drop(hotkeys)).await;
        return Err("the compositor refused every shortcut".into());
    }
    Ok((Registration { hotkeys, ended }, answered(&keys, &answers)))
}

fn answered(keys: &[(String, String)], answers: &Answers) -> Triggers {
    let (bound, refused): (Vec<_>, Vec<_>) = keys
        .iter()
        .cloned()
        .partition(|(id, _)| answers.get(id) == Some(&Answer::Bound));
    Triggers {
        keys: bound.into_iter().collect(),
        refused: refused.into_iter().map(|(id, _)| id).collect(),
    }
}

fn triggers(binding: &Binding) -> Vec<Trigger> {
    if let Some((chord, _)) = &binding.chord {
        return chord_triggers(chord);
    }
    // The cancel shortcut has no key of its own in Settings.
    let key = binding
        .key
        .or_else(|| "Control+Alt+Period".parse::<Shortcut>().ok());
    let Some(key) = key else { return Vec::new() };
    let modifiers = Modifiers {
        shift: key.mods.contains(Held::SHIFT),
        control: key.mods.contains(Held::CONTROL),
        alt: key.mods.contains(Held::ALT),
        super_key: key.mods.contains(Held::SUPER),
    };
    keysyms(&key.key.to_string())
        .into_iter()
        .map(|keysym| Trigger::Key { keysym, modifiers })
        .collect()
}

/// The left and right keysyms of each modifier; AltGr types
/// `ISO_Level3_Shift` in the layouts that have one.
const fn modifier_keys(modifier: Modifier) -> (&'static [u32], &'static [u32]) {
    match modifier {
        Modifier::Control => (&[0xffe3], &[0xffe4]),
        Modifier::Alt => (&[0xffe9], &[0xffea, 0xfe03]),
        Modifier::Shift => (&[0xffe1], &[0xffe2]),
        Modifier::Meta => (&[0xffeb], &[0xffec]),
    }
}

/// Every trigger that presses `chord`; none when the protocol can't tell it
/// apart. Modifiers held with others have no side there, so only one alone
/// can have one. Modifiers alone may go down in any order, so each of them
/// may be the last.
fn chord_triggers(chord: &Chord) -> Vec<Trigger> {
    const ALL: [Modifier; 4] = [
        Modifier::Control,
        Modifier::Alt,
        Modifier::Shift,
        Modifier::Meta,
    ];
    let held: Vec<(Modifier, Side)> = ALL
        .into_iter()
        .filter_map(|modifier| Some((modifier, chord.side(modifier)?)))
        .collect();
    let mask = |without: Option<Modifier>| {
        let has = |modifier| {
            without != Some(modifier) && held.iter().any(|(other, _)| *other == modifier)
        };
        Modifiers {
            shift: has(Modifier::Shift),
            control: has(Modifier::Control),
            alt: has(Modifier::Alt),
            super_key: has(Modifier::Meta),
        }
    };
    let sided = held.iter().any(|(_, side)| *side != Side::Either);
    if chord.function || (sided && (held.len() > 1 || chord.button.is_some())) {
        return Vec::new();
    }
    if let Some(button) = chord.button {
        return button_code(button)
            .into_iter()
            .map(|code| Trigger::Button {
                code,
                modifiers: mask(None),
            })
            .collect();
    }
    held.iter()
        .flat_map(|(modifier, side)| {
            let (left, right) = modifier_keys(*modifier);
            let keys = match side {
                Side::Either => [left, right].concat(),
                Side::Left => left.to_vec(),
                Side::Right => right.to_vec(),
                Side::Both => Vec::new(),
            };
            keys.into_iter().map(move |keysym| (*modifier, keysym))
        })
        .map(|(modifier, keysym)| Trigger::Key {
            keysym,
            modifiers: mask(Some(modifier)),
        })
        .collect()
}

/// The keysyms `code` types without Shift on a US layout, as xkb numbers
/// them. A keypad key is matched by what it types without Num Lock.
fn keysyms(code: &str) -> Vec<u32> {
    if let Some(letter) = code.strip_prefix("Key").filter(|key| key.len() == 1) {
        return vec![u32::from(letter.as_bytes()[0].to_ascii_lowercase())];
    }
    if let Some(digit) = code.strip_prefix("Digit").filter(|key| key.len() == 1) {
        return vec![u32::from(digit.as_bytes()[0])];
    }
    if let Some(number) = code
        .strip_prefix('F')
        .and_then(|number| number.parse::<u32>().ok())
        .filter(|number| (1..=35).contains(number))
    {
        return vec![0xffbe + number - 1];
    }
    let character = |character: char| vec![u32::from(character)];
    match code {
        "Space" => character(' '),
        "Minus" => character('-'),
        "Equal" => character('='),
        "BracketLeft" => character('['),
        "BracketRight" => character(']'),
        "Backslash" | "IntlBackslash" => character('\\'),
        "Semicolon" => character(';'),
        "Quote" => character('\''),
        "Backquote" => character('`'),
        "Comma" => character(','),
        "Period" => character('.'),
        "Slash" => character('/'),
        "IntlYen" => vec![0xa5],
        "Backspace" => vec![0xff08],
        "Tab" => vec![0xff09],
        "Enter" => vec![0xff0d],
        "Pause" => vec![0xff13],
        "ScrollLock" => vec![0xff14],
        "Delete" => vec![0xffff],
        "Home" => vec![0xff50],
        "ArrowLeft" => vec![0xff51],
        "ArrowUp" => vec![0xff52],
        "ArrowRight" => vec![0xff53],
        "ArrowDown" => vec![0xff54],
        "PageUp" => vec![0xff55],
        "PageDown" => vec![0xff56],
        "End" => vec![0xff57],
        "PrintScreen" => vec![0xff61],
        "Insert" => vec![0xff63],
        "ContextMenu" => vec![0xff67],
        "NumLock" => vec![0xff7f],
        "CapsLock" => vec![0xffe5],
        "NumpadEnter" => vec![0xff8d],
        "NumpadEqual" => vec![0xffbd],
        "NumpadMultiply" => vec![0xffaa],
        "NumpadAdd" => vec![0xffab],
        "NumpadComma" => vec![0xffac],
        "NumpadSubtract" => vec![0xffad],
        "NumpadDecimal" => vec![0xff9f, 0xffae],
        "NumpadDivide" => vec![0xffaf],
        "Numpad0" => vec![0xff9e, 0xffb0],
        "Numpad1" => vec![0xff9c, 0xffb1],
        "Numpad2" => vec![0xff99, 0xffb2],
        "Numpad3" => vec![0xff9b, 0xffb3],
        "Numpad4" => vec![0xff96, 0xffb4],
        "Numpad5" => vec![0xff9d, 0xffb5],
        "Numpad6" => vec![0xff98, 0xffb6],
        "Numpad7" => vec![0xff95, 0xffb7],
        "Numpad8" => vec![0xff97, 0xffb8],
        "Numpad9" => vec![0xff9a, 0xffb9],
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chord;

    fn of(shortcut: &str) -> Vec<Trigger> {
        chord_triggers(&chord::parse(shortcut).unwrap().unwrap())
    }

    fn key(keysym: u32, modifiers: Modifiers) -> Trigger {
        Trigger::Key { keysym, modifiers }
    }

    #[test]
    fn a_modifier_alone_keeps_its_side_and_several_work_in_any_order() {
        let none = Modifiers::default();
        assert_eq!(of("ControlLeft"), [key(0xffe3, none)]);
        assert_eq!(of("AltRight"), [key(0xffea, none), key(0xfe03, none)]);
        let control = Modifiers {
            control: true,
            ..none
        };
        let super_key = Modifiers {
            super_key: true,
            ..none
        };
        assert_eq!(
            of("Control+Super"),
            [
                key(0xffe3, super_key),
                key(0xffe4, super_key),
                key(0xffeb, control),
                key(0xffec, control),
            ]
        );
        assert_eq!(
            of("Control+Mouse4"),
            [Trigger::Button {
                code: 0x113,
                modifiers: control
            }]
        );
        // The protocol has no side for a held modifier, nor for both keys.
        for shortcut in ["AltLeft+AltRight", "AltRight+Mouse3"] {
            assert!(of(shortcut).is_empty(), "{shortcut}");
        }
    }

    /// Every key the portal takes has its number here too.
    #[test]
    fn keys_go_by_the_number_of_the_symbol_the_portal_names() {
        for (code, keysym) in [
            ("KeyQ", 0x71),
            ("Digit4", 0x34),
            ("F9", 0xffc6),
            ("F35", 0xffe0),
            ("Period", 0x2e),
        ] {
            assert_eq!(keysyms(code), [keysym]);
        }
        assert_eq!(keysyms("Numpad5").len(), 2);
        assert!(keysyms("Escape").is_empty());
    }
}
