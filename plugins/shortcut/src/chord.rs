//! Shortcuts no accelerator can hold: modifiers alone, a modifier's left or
//! right key, both of them together, and the middle and side mouse buttons,
//! with or without modifiers. Settings write them as `+`-joined tokens:
//! `Alt`, `AltRight`, `AltLeft+AltRight`, `Control+Alt`, `Mouse4`,
//! `Shift+Mouse5`. One platform-independent [`Detector`] reads every native
//! backend's raw key and button events: macOS's event tap, the Windows
//! low-level hooks and X11's raw input. Chords with sides and mouse codes,
//! the 80 ms both-sides window and the extra-key discard follow Hex's
//! `src/app_settings/hotkeys.rs` and `docs/features/dictation.md` (MIT,
//! © 2026 Christopher Langton).

use std::time::{Duration, Instant};

use crate::press::Input;

/// Both keys of one modifier must go down within this of each other, in
/// either order; one held and the other added later is not the chord.
pub const BOTH_SIDES_WINDOW: Duration = Duration::from_millis(80);
/// A key or click joining a modifier-only chord sooner than this after it
/// pressed makes it another app's shortcut (⌥ on the way to ⌥⌘V), and the
/// press is discarded. Later, the dictation goes on.
pub const MODIFIER_ONLY_MIN: Duration = Duration::from_millis(300);
/// A key reported down this long ago without its release lost it.
const STALE_KEY: Duration = Duration::from_secs(10);

pub const CLICKS: &str = "Left and right clicks can't be shortcuts. Choose another mouse button.";
pub const SIDES_NEED_NO_KEY: &str = "Left or right modifiers work alone or with a mouse button. Choose a key with modifiers of either side.";
pub const INVALID: &str = "This shortcut can't be used. Choose another one.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Modifier {
    Control,
    Alt,
    Shift,
    Meta,
}

impl Modifier {
    const ALL: [Self; 4] = [Self::Control, Self::Alt, Self::Shift, Self::Meta];

    const fn index(self) -> usize {
        self as usize
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hand {
    Left,
    Right,
}

/// Which of a modifier's keys a chord holds: `Either` is one or both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Either,
    Left,
    Right,
    Both,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Chord {
    /// By [`Modifier`]; none is a modifier the chord leaves up.
    pub modifiers: [Option<Side>; 4],
    /// macOS's Fn / Globe key.
    pub function: bool,
    /// The mouse button, numbered from 1 (left), 3 being the middle one.
    pub button: Option<u8>,
}

impl Chord {
    pub fn side(&self, modifier: Modifier) -> Option<Side> {
        self.modifiers[modifier.index()]
    }

    pub fn is_modifier_only(&self) -> bool {
        self.button.is_none()
    }
}

/// A modifier token: `Control`, `Alt`, `Shift` or `Super` for either side
/// (with tauri's aliases), or a `KeyboardEvent.code` for one side.
fn modifier_token(token: &str) -> Option<(Modifier, Option<Hand>)> {
    use Hand::{Left, Right};
    use Modifier::*;
    Some(match token {
        "ControlLeft" => (Control, Some(Left)),
        "ControlRight" => (Control, Some(Right)),
        "AltLeft" => (Alt, Some(Left)),
        "AltRight" => (Alt, Some(Right)),
        "ShiftLeft" => (Shift, Some(Left)),
        "ShiftRight" => (Shift, Some(Right)),
        "MetaLeft" => (Meta, Some(Left)),
        "MetaRight" => (Meta, Some(Right)),
        _ => match token.to_ascii_lowercase().as_str() {
            "control" | "ctrl" => (Control, None),
            "alt" | "option" => (Alt, None),
            "shift" => (Shift, None),
            "super" | "meta" | "command" | "cmd" => (Meta, None),
            _ => return None,
        },
    })
}

fn mouse_number(token: &str) -> Option<&str> {
    token
        .strip_prefix("Mouse")
        .filter(|number| !number.is_empty() && number.chars().all(|c| c.is_ascii_digit()))
}

/// The chord `shortcut` writes, or `None` when it is no chord: an
/// accelerator such as `Control+Alt+Space`, or one of macOS's older native
/// forms (`Fn`, `RightCommand`, `DoubleTap+…`). A chord that can never be
/// held, such as a left click, is an error.
pub fn parse(shortcut: &str) -> Option<Result<Chord, String>> {
    let tokens: Vec<&str> = shortcut.split('+').collect();
    if shortcut == "Fn"
        || shortcut.starts_with("DoubleTap+")
        || tokens.iter().any(|token| token.is_empty())
    {
        return None;
    }
    let (last, rest) = tokens.split_last()?;
    let button = mouse_number(last);
    let held = if button.is_some() { rest } else { &tokens[..] };
    let mut chord = Chord::default();
    for token in held {
        if *token == "Fn" {
            chord.function = true;
            continue;
        }
        let Some((modifier, hand)) = modifier_token(token) else {
            let has_sides = tokens
                .iter()
                .any(|token| modifier_token(token).is_some_and(|(_, hand)| hand.is_some()));
            return has_sides.then(|| Err(SIDES_NEED_NO_KEY.into()));
        };
        let slot = &mut chord.modifiers[modifier.index()];
        *slot = Some(match (*slot, hand) {
            (None, None) => Side::Either,
            (None, Some(Hand::Left)) => Side::Left,
            (None, Some(Hand::Right)) => Side::Right,
            (Some(Side::Left), Some(Hand::Right)) | (Some(Side::Right), Some(Hand::Left)) => {
                Side::Both
            }
            (Some(side), _) if hand.is_none() == (side == Side::Either) => side,
            _ => return Some(Err(INVALID.into())),
        });
    }
    if let Some(number) = button {
        chord.button = Some(match number.parse::<u8>() {
            Ok(1 | 2) => return Some(Err(CLICKS.into())),
            Ok(number @ 3..=32) => number,
            _ => return Some(Err(INVALID.into())),
        });
    }
    Some(Ok(chord))
}

/// A physical key or button, as a native backend reports it. `Other` is
/// any other key, by the platform's own code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Modifier(Modifier, Hand),
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Function,
    Button(u8),
    Other(u32),
}

/// What one event did to a chord: the dictation input, whether the event
/// is kept from the focused app, and, for Windows, whether the release of
/// Alt or Windows ends a chord they made alone and must be masked so it
/// does not open a menu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Step {
    pub input: Option<Input>,
    pub consume: bool,
    pub mask: bool,
}

#[derive(Default)]
struct Held {
    /// When each modifier's left and right key went down.
    modifiers: [[Option<Instant>; 2]; 4],
    function: bool,
    /// The other keys down, with when.
    keys: Vec<(u32, Instant)>,
    button: bool,
}

impl Held {
    fn hands(&self, modifier: Modifier) -> [bool; 2] {
        self.modifiers[modifier.index()].map(|at| at.is_some())
    }
}

/// Turns one [`Chord`] into the presses and releases [`crate::press`]
/// reads. It presses on the event that completes the chord, exactly its
/// keys and nothing else down, and releases when any of them lifts.
pub struct Detector {
    chord: Chord,
    held: Held,
    pressed: Option<Instant>,
    /// Something joined the press since: told once.
    joined: bool,
    /// No press until the chord's keys are all up.
    dirty: bool,
    /// The bound button's press was kept from the app, so its release is.
    button_taken: bool,
}

impl Detector {
    pub fn new(chord: Chord) -> Self {
        Self {
            chord,
            held: Held::default(),
            pressed: None,
            joined: false,
            dirty: false,
            button_taken: false,
        }
    }

    #[cfg(target_os = "linux")]
    pub fn chord(&self) -> Chord {
        self.chord
    }

    pub fn event(&mut self, key: Key, down: bool, now: Instant) -> Step {
        self.held
            .keys
            .retain(|(_, at)| now.saturating_duration_since(*at) < STALE_KEY);
        if down && self.is_down(key) {
            return Step {
                consume: key == Key::Button(self.chord.button.unwrap_or(0)) && self.button_taken,
                ..Step::default()
            };
        }
        let joins = down && !self.names(key);
        self.set(key, down, now);
        if self
            .chord
            .button
            .is_some_and(|button| key == Key::Button(button))
        {
            return self.button(down, now);
        }
        if !down {
            return self.lift(key);
        }
        if let Some(pressed) = self.pressed {
            if !joins || self.chord.button.is_some() {
                return Step::default();
            }
            if now.saturating_duration_since(pressed) < MODIFIER_ONLY_MIN {
                self.pressed = None;
                self.dirty = true;
                return Step {
                    input: Some(Input::Discard),
                    ..Step::default()
                };
            }
            return Step {
                input: (!std::mem::replace(&mut self.joined, true)).then_some(Input::Join),
                ..Step::default()
            };
        }
        if self.chord.is_modifier_only() && !joins && !self.dirty && self.exact() {
            self.pressed = Some(now);
            self.joined = false;
            return Step {
                input: Some(Input::Press),
                ..Step::default()
            };
        }
        Step::default()
    }

    fn button(&mut self, down: bool, now: Instant) -> Step {
        if !down {
            let consume = std::mem::take(&mut self.button_taken);
            return Step {
                input: self.pressed.take().map(|_| Input::Release),
                consume,
                mask: false,
            };
        }
        if self.pressed.is_some() || !self.exact() {
            return Step::default();
        }
        self.pressed = Some(now);
        self.button_taken = true;
        Step {
            input: Some(Input::Press),
            consume: true,
            mask: false,
        }
    }

    fn lift(&mut self, key: Key) -> Step {
        if self.dirty && !self.any_named_down() {
            self.dirty = false;
        }
        if self.pressed.is_none() || !self.names(key) || self.holds() {
            return Step::default();
        }
        self.pressed = None;
        Step {
            input: Some(Input::Release),
            consume: false,
            mask: self.chord.is_modifier_only()
                && matches!(key, Key::Modifier(Modifier::Alt | Modifier::Meta, _)),
        }
    }

    fn is_down(&self, key: Key) -> bool {
        match key {
            Key::Modifier(modifier, hand) => self.held.hands(modifier)[hand as usize],
            Key::Function => self.held.function,
            Key::Button(button) => self.chord.button == Some(button) && self.held.button,
            Key::Other(code) => self.held.keys.iter().any(|(held, _)| *held == code),
        }
    }

    fn set(&mut self, key: Key, down: bool, now: Instant) {
        match key {
            Key::Modifier(modifier, hand) => {
                self.held.modifiers[modifier.index()][hand as usize] = down.then_some(now);
            }
            Key::Function => self.held.function = down,
            Key::Button(button) if self.chord.button == Some(button) => self.held.button = down,
            Key::Button(_) => {}
            Key::Other(code) => {
                self.held.keys.retain(|(held, _)| *held != code);
                if down {
                    self.held.keys.push((code, now));
                }
            }
        }
    }

    /// Whether `key` is one of the chord's keys.
    fn names(&self, key: Key) -> bool {
        match key {
            Key::Modifier(modifier, hand) => matches!(
                (self.chord.side(modifier), hand),
                (Some(Side::Either | Side::Both), _)
                    | (Some(Side::Left), Hand::Left)
                    | (Some(Side::Right), Hand::Right)
            ),
            Key::Function => self.chord.function,
            Key::Button(button) => self.chord.button == Some(button),
            Key::Other(_) => false,
        }
    }

    /// The chord's keys are down, and nothing else is.
    fn exact(&self) -> bool {
        let modifiers = Modifier::ALL.iter().all(|&modifier| {
            let [left, right] = self.held.hands(modifier);
            match self.chord.side(modifier) {
                None => !left && !right,
                Some(Side::Either) => left || right,
                Some(Side::Left) => left && !right,
                Some(Side::Right) => right && !left,
                Some(Side::Both) => {
                    let [left, right] = self.held.modifiers[modifier.index()];
                    left.zip(right).is_some_and(|(left, right)| {
                        left.max(right).duration_since(left.min(right)) <= BOTH_SIDES_WINDOW
                    })
                }
            }
        });
        modifiers && self.held.function == self.chord.function && self.held.keys.is_empty()
    }

    /// The chord's keys are still down, whatever else is.
    fn holds(&self) -> bool {
        let modifiers = Modifier::ALL.iter().all(|&modifier| {
            let [left, right] = self.held.hands(modifier);
            match self.chord.side(modifier) {
                None => true,
                Some(Side::Either) => left || right,
                Some(Side::Left) => left,
                Some(Side::Right) => right,
                Some(Side::Both) => left && right,
            }
        });
        modifiers && (!self.chord.function || self.held.function)
    }

    fn any_named_down(&self) -> bool {
        Modifier::ALL.iter().any(|&modifier| {
            let [left, right] = self.held.hands(modifier);
            self.names(Key::Modifier(modifier, Hand::Left)) && left
                || self.names(Key::Modifier(modifier, Hand::Right)) && right
        }) || (self.chord.function && self.held.function)
    }
}

/// Every configured chord over the same events, each with its position in
/// the configured list.
pub struct Chords(Vec<(usize, Detector)>);

impl Chords {
    pub fn new(chords: impl IntoIterator<Item = (usize, Chord)>) -> Self {
        Self(
            chords
                .into_iter()
                .map(|(source, chord)| (source, Detector::new(chord)))
                .collect(),
        )
    }

    #[cfg(target_os = "linux")]
    pub fn buttons(&self) -> impl Iterator<Item = Chord> + '_ {
        self.0
            .iter()
            .map(|(_, detector)| detector.chord())
            .filter(|chord| chord.button.is_some())
    }

    /// Runs `key` through every chord; `input` hears each one's input by
    /// its source. The event is kept from the app when any chord takes it.
    pub fn event(
        &mut self,
        key: Key,
        down: bool,
        now: Instant,
        mut input: impl FnMut(usize, Input),
    ) -> Step {
        let mut step = Step::default();
        for (source, detector) in &mut self.0 {
            let one = detector.event(key, down, now);
            if let Some(one) = one.input {
                input(*source, one);
            }
            step.consume |= one.consume;
            step.mask |= one.mask;
        }
        step
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT_ALT: Key = Key::Modifier(Modifier::Alt, Hand::Left);
    const RIGHT_ALT: Key = Key::Modifier(Modifier::Alt, Hand::Right);
    const LEFT_CONTROL: Key = Key::Modifier(Modifier::Control, Hand::Left);

    fn chord(shortcut: &str) -> Chord {
        parse(shortcut).unwrap().unwrap()
    }

    /// The inputs a chord makes of `(ms, key, down)` events.
    fn run(shortcut: &str, events: &[(u64, Key, bool)]) -> Vec<(u64, Input)> {
        let start = Instant::now();
        let mut detector = Detector::new(chord(shortcut));
        events
            .iter()
            .filter_map(|&(ms, key, down)| {
                detector
                    .event(key, down, start + Duration::from_millis(ms))
                    .input
                    .map(|input| (ms, input))
            })
            .collect()
    }

    #[test]
    fn parses_chords_and_leaves_accelerators_and_older_native_forms_alone() {
        for shortcut in [
            "Control+Alt+Space",
            "Fn",
            "RightCommand",
            "DoubleTap+AltLeft",
            "KeyD",
        ] {
            assert_eq!(parse(shortcut), None, "{shortcut}");
        }
        let both = chord("AltRight+AltLeft");
        assert_eq!(both.side(Modifier::Alt), Some(Side::Both));
        assert_eq!(
            chord("Control+Option").side(Modifier::Control),
            Some(Side::Either)
        );
        assert_eq!(chord("MetaLeft").side(Modifier::Meta), Some(Side::Left));
        assert_eq!(chord("Shift+Mouse4").button, Some(4));
        assert!(chord("Fn+Control").function);
        assert_eq!(parse("Mouse1"), Some(Err(CLICKS.into())));
        assert_eq!(parse("Alt+Mouse2"), Some(Err(CLICKS.into())));
        assert_eq!(parse("Mouse33"), Some(Err(INVALID.into())));
        assert_eq!(parse("Alt+AltLeft"), Some(Err(INVALID.into())));
        assert_eq!(parse("AltRight+KeyD"), Some(Err(SIDES_NEED_NO_KEY.into())));
    }

    #[test]
    fn a_sided_modifier_presses_alone_and_never_with_its_other_side() {
        assert_eq!(
            run(
                "AltRight",
                &[
                    (0, RIGHT_ALT, true),
                    (500, RIGHT_ALT, false),
                    (600, LEFT_ALT, true),
                    (700, RIGHT_ALT, true),
                    (800, RIGHT_ALT, false),
                    (900, LEFT_ALT, false),
                ]
            ),
            [(0, Input::Press), (500, Input::Release)]
        );
        assert_eq!(
            run(
                "Alt",
                &[
                    (0, LEFT_ALT, true),
                    (50, RIGHT_ALT, true),
                    (90, LEFT_ALT, false)
                ]
            ),
            [(0, Input::Press)],
            "either side holds Alt while the other is down"
        );
    }

    #[test]
    fn both_sides_press_only_within_the_window_in_either_order() {
        let both = "AltLeft+AltRight";
        assert_eq!(
            run(
                both,
                &[
                    (0, RIGHT_ALT, true),
                    (60, LEFT_ALT, true),
                    (900, RIGHT_ALT, false)
                ]
            ),
            [(60, Input::Press), (900, Input::Release)]
        );
        assert_eq!(
            run(
                both,
                &[
                    (0, LEFT_ALT, true),
                    (200, RIGHT_ALT, true),
                    (300, RIGHT_ALT, false),
                    (320, RIGHT_ALT, true),
                ]
            ),
            [],
            "one held and the other added later is nothing until both lift"
        );
    }

    #[test]
    fn a_key_joining_a_modifier_only_chord_soon_discards_it_and_later_only_joins() {
        let key = Key::Other(40);
        assert_eq!(
            run(
                "Control+Alt",
                &[
                    (0, LEFT_CONTROL, true),
                    (10, LEFT_ALT, true),
                    (100, key, true),
                    (150, key, false),
                    (200, LEFT_ALT, false),
                    (210, LEFT_ALT, true),
                ]
            ),
            [(10, Input::Press), (100, Input::Discard)],
            "no press again until the chord's keys are all up"
        );
        assert_eq!(
            run(
                "Alt",
                &[
                    (0, LEFT_ALT, true),
                    (400, key, true),
                    (900, LEFT_ALT, false)
                ]
            ),
            [(0, Input::Press), (400, Input::Join), (900, Input::Release)]
        );
        assert_eq!(run("Alt", &[(0, key, true), (10, LEFT_ALT, true)]), []);
    }

    #[test]
    fn a_mouse_chord_takes_its_button_only_when_it_presses_and_masks_no_release() {
        let mut detector = Detector::new(chord("Shift+Mouse4"));
        let now = Instant::now();
        let shift = Key::Modifier(Modifier::Shift, Hand::Left);
        let button = Key::Button(4);
        let untouched = detector.event(button, true, now);
        assert_eq!(untouched, Step::default());
        assert_eq!(detector.event(button, false, now), Step::default());
        detector.event(shift, true, now);
        let down = detector.event(button, true, now);
        assert_eq!((down.input, down.consume), (Some(Input::Press), true));
        let up = detector.event(button, false, now);
        assert_eq!((up.input, up.consume), (Some(Input::Release), true));

        let mut alt = Detector::new(chord("AltLeft"));
        alt.event(LEFT_ALT, true, now);
        assert!(
            alt.event(LEFT_ALT, false, now).mask,
            "Alt alone opens no menu"
        );
    }
}
