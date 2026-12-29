use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::{Event, ShortcutEvent, ShortcutMode, Shortcuts};

/// What a dictation shortcut's keys did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    Press,
    Release,
    /// The press turned out to be part of another shortcut (macOS).
    Discard,
    /// Another key or click joined the press, too late to discard it.
    Join,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Turn {
    Start,
    Stop,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Idle,
    /// Recording while the key is held.
    Held,
    /// Recording until the next press.
    HandsFree,
}

/// The second release within this of the first locks a Hold or double-tap
/// dictation, as on macOS (`anlg_shortcut_macos`'s `DOUBLE_TAP_WINDOW`).
const LOCK_WINDOW: Duration = Duration::from_millis(300);
/// A Double tap's taps: each released within this, the second pressed
/// within this of the first's release (`anlg_shortcut_macos`'s
/// `TAP_MAX_HOLD` and `DOUBLE_TAP_GAP`).
const TAP_MAX_HOLD: Duration = Duration::from_millis(400);
const DOUBLE_TAP_GAP: Duration = Duration::from_millis(400);
/// A press while the key is down, sooner than this after the last, is the
/// key repeating (KWin repeats held shortcuts). Later, the desktop lost the
/// release, and it is a new press.
const REPEAT_GAP: Duration = Duration::from_secs(1);

/// Return with a held shortcut finishes and sends only once it has been held this long: sooner,
/// it is another app's shortcut, such as Command-Return.
const HELD_BEFORE_RETURN: Duration = Duration::from_millis(300);

/// How one shortcut's presses are read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Reading {
    pub mode: ShortcutMode,
    /// Its keys are modifiers alone, which other shortcuts hold too: a hands-free dictation ends
    /// as they come up with no other key pressed, not as they go down, so Command-Tab or
    /// Command-C leaves it recording and Return pressed with them can send it.
    pub ends_on_release: bool,
}

/// One dictation shortcut's [`ShortcutMode`] over the presses and releases
/// any backend reports: the host's accelerators, the Wayland portal and
/// macOS's event tap alike. The macOS processor's hold and double-tap lock
/// (`anlg_shortcut_macos::HotKeyProcessor`), and Hex's Tap and Double tap
/// (`src/linux/input.rs`, `src/windows/input.rs`; MIT, © 2026 Christopher
/// Langton). A desktop that never reports releases can only Tap.
#[derive(Debug, Default)]
struct Gesture {
    mode: ShortcutMode,
    ends_on_release: bool,
    /// The press that ends the hands-free dictation is down, and nothing joined it yet.
    ending: bool,
    phase: Phase,
    /// The last press heard while the key is down.
    down: Option<Instant>,
    pressed_at: Option<Instant>,
    /// When the last tap that may begin a double tap was released.
    last_tap: Option<Instant>,
    /// The press that started or ended a hands-free dictation: its release
    /// does nothing.
    swallow: bool,
}

impl Gesture {
    fn new(reading: Reading) -> Self {
        Self {
            mode: reading.mode,
            ends_on_release: reading.ends_on_release,
            ..Self::default()
        }
    }

    /// Whether this press is a new one, not the key repeating.
    fn new_press(&mut self, now: Instant) -> bool {
        if let Some(last) = self.down.replace(now)
            && now.saturating_duration_since(last) < REPEAT_GAP
        {
            return false;
        }
        self.pressed_at = Some(now);
        // Only the press that started or ended a hands-free dictation keeps
        // its release from doing anything; an older one's was lost.
        self.swallow = false;
        true
    }

    fn press(&mut self, now: Instant) -> Option<Turn> {
        if !self.new_press(now) {
            return None;
        }
        if self.phase == Phase::HandsFree && self.ends_on_release {
            self.ending = true;
            return None;
        }
        if self.phase != Phase::Idle {
            self.phase = Phase::Idle;
            self.last_tap = None;
            self.swallow = true;
            return Some(Turn::Stop);
        }
        match self.mode {
            ShortcutMode::Hold | ShortcutMode::HoldOrDoubleTap => {
                self.phase = Phase::Held;
                Some(Turn::Start)
            }
            ShortcutMode::Tap => self.hands_free(),
            ShortcutMode::DoubleTap => {
                let second = self
                    .last_tap
                    .take()
                    .is_some_and(|tap| now.saturating_duration_since(tap) <= DOUBLE_TAP_GAP);
                if second { self.hands_free() } else { None }
            }
        }
    }

    fn hands_free(&mut self) -> Option<Turn> {
        self.phase = Phase::HandsFree;
        self.swallow = true;
        Some(Turn::Start)
    }

    fn release(&mut self, now: Instant) -> Option<Turn> {
        self.down.take()?;
        let pressed_at = self.pressed_at.take();
        if std::mem::take(&mut self.swallow) {
            return None;
        }
        if std::mem::take(&mut self.ending) {
            self.phase = Phase::Idle;
            self.last_tap = None;
            return Some(Turn::Stop);
        }
        match (self.mode, self.phase) {
            (ShortcutMode::Hold, Phase::Held) => {
                self.phase = Phase::Idle;
                Some(Turn::Stop)
            }
            (ShortcutMode::HoldOrDoubleTap, Phase::Held) => {
                let locks = self
                    .last_tap
                    .take()
                    .is_some_and(|tap| now.saturating_duration_since(tap) < LOCK_WINDOW);
                if locks {
                    self.phase = Phase::HandsFree;
                    return None;
                }
                self.phase = Phase::Idle;
                self.last_tap = Some(now);
                Some(Turn::Stop)
            }
            (ShortcutMode::DoubleTap, Phase::Idle) => {
                self.last_tap = pressed_at
                    .filter(|at| now.saturating_duration_since(*at) <= TAP_MAX_HOLD)
                    .map(|_| now);
                None
            }
            _ => None,
        }
    }

    /// Another key joined the press: one that would have ended the dictation no longer does.
    fn join(&mut self) {
        if std::mem::take(&mut self.ending) {
            self.swallow = true;
        }
    }

    /// Return was pressed: whether it ends the dictation with the shortcut's keys still down.
    fn ends_with_return(&mut self, now: Instant) -> bool {
        let held = self.phase == Phase::Held
            && self.ends_on_release
            && self.down.is_some()
            && self
                .pressed_at
                .is_some_and(|at| now.saturating_duration_since(at) >= HELD_BEFORE_RETURN);
        if !self.ending && !held {
            return false;
        }
        self.reset();
        true
    }

    /// Forgets the dictation, but not whether the key is down.
    fn reset(&mut self) {
        self.ending = false;
        self.phase = Phase::Idle;
        self.last_tap = None;
        self.swallow = self.down.is_some();
    }

    /// The press belonged to another shortcut: its release never comes
    /// (macOS's processor and [`crate::chord`] report none), so the key is
    /// up as far as the dictation knows.
    fn discard(&mut self) {
        self.reset();
        self.down = None;
        self.pressed_at = None;
        self.swallow = false;
    }

    /// A press that only stops a capture no shortcut started: its release
    /// does nothing. Whether it was a new press.
    fn stop_press(&mut self, now: Instant) -> bool {
        if !self.new_press(now) {
            return false;
        }
        self.reset();
        true
    }
}

/// Several shortcuts can start the same dictation. The first one to start
/// it owns it until it ends, so another one meanwhile does nothing, not even
/// count toward its own double tap. `source` is the shortcut's position in
/// the configured list.
#[derive(Default)]
pub struct Presses(Mutex<State>);

#[derive(Default)]
struct State {
    gestures: Vec<Gesture>,
    /// The shortcut holding the dictation, and which press that was.
    owner: Option<(usize, u64)>,
    presses: u64,
    /// The press that held the shortcut when a capture became active.
    active: Option<u64>,
    /// A capture records; the cancel shortcut is taken for it.
    capturing: bool,
    /// The capture was started by something other than a shortcut, such
    /// as the CLI: any shortcut's press stops it.
    unowned: bool,
    /// A press newer than the one a capture began with, still holding the
    /// dictation when that capture ended. It either started the next
    /// capture, which is about to become active, or joined the one that
    /// ended (a quick double tap while it started) and holds nothing now.
    orphan: Option<u64>,
}

impl State {
    fn gesture(&mut self, source: usize) -> &mut Gesture {
        if self.gestures.len() <= source {
            self.gestures.resize_with(source + 1, Gesture::default);
        }
        &mut self.gestures[source]
    }

    fn release_owner(&mut self) {
        if let Some((source, _)) = self.owner.take() {
            self.gesture(source).reset();
        }
    }

    fn owner_press(&self) -> Option<u64> {
        self.owner.map(|(_, press)| press)
    }
}

/// What one input did: the event for the dictation, and whether a double
/// tap just locked a held dictation.
struct Outcome {
    event: Option<ShortcutEvent>,
    locked: bool,
}

impl Presses {
    /// How each shortcut is read, by its position in the configured list.
    pub fn configure(&self, readings: impl IntoIterator<Item = Reading>) {
        let mut state = self.lock();
        state.gestures = readings.into_iter().map(Gesture::new).collect();
        state.owner = None;
        state.orphan = None;
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn input(&self, source: usize, input: Input, now: Instant) -> Outcome {
        let mut state = self.lock();
        let nothing = Outcome {
            event: None,
            locked: false,
        };
        if state.owner.is_some_and(|(owner, _)| owner != source) {
            return nothing;
        }
        // No capture became active for it: it holds nothing, and this press
        // starts afresh instead of stopping a dictation that already ended.
        if input == Input::Press
            && !state.capturing
            && state.orphan.is_some()
            && state.orphan == state.owner_press()
        {
            state.orphan = None;
            state.release_owner();
        }
        if input == Input::Press && state.capturing && state.unowned && state.owner.is_none() {
            if !state.gesture(source).stop_press(now) {
                return nothing;
            }
            state.unowned = false;
            return Outcome {
                event: Some(ShortcutEvent::Released),
                locked: false,
            };
        }
        let owned = state.owner.is_some();
        let held = state.gesture(source).phase == Phase::Held;
        let turn = match input {
            Input::Press => state.gesture(source).press(now),
            Input::Release => state.gesture(source).release(now),
            Input::Discard if state.gesture(source).ending => {
                // The shortcut it belongs to is another app's: the dictation goes on.
                let gesture = state.gesture(source);
                gesture.discard();
                gesture.phase = Phase::HandsFree;
                None
            }
            Input::Discard => {
                state.gesture(source).discard();
                owned.then_some(Turn::Stop)
            }
            Input::Join => {
                state.gesture(source).join();
                None
            }
        };
        let locked = owned && held && state.gesture(source).phase == Phase::HandsFree;
        let event = match turn {
            Some(Turn::Start) if !owned => {
                state.presses += 1;
                state.owner = Some((source, state.presses));
                Some(ShortcutEvent::Pressed {
                    source: source as u32,
                })
            }
            Some(Turn::Stop) if owned => {
                state.owner = None;
                Some(if input == Input::Discard {
                    ShortcutEvent::Discarded
                } else {
                    ShortcutEvent::Released
                })
            }
            _ => None,
        };
        Outcome { event, locked }
    }

    /// Return was pressed: whether it ends the dictation whose shortcut is down, to be sent.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    fn ends_with_return(&self, now: Instant) -> bool {
        let mut state = self.lock();
        let Some((source, _)) = state.owner else {
            return false;
        };
        let ends = state.gesture(source).ends_with_return(now);
        if ends {
            state.owner = None;
        }
        ends
    }

    pub fn reset(&self) {
        let mut state = self.lock();
        state.owner = None;
        state.orphan = None;
        state.gestures.iter_mut().for_each(Gesture::reset);
    }

    /// A capture began, held by the current press if any; `by_shortcut` is
    /// false for one the CLI started, which any press then stops.
    pub fn activate(&self, by_shortcut: bool) {
        let mut state = self.lock();
        if !by_shortcut && state.orphan.is_some() && state.orphan == state.owner_press() {
            state.release_owner();
        }
        state.orphan = None;
        state.active = state.owner_press();
        state.capturing = true;
        state.unowned = !by_shortcut;
    }

    /// A capture ended. Forgets the press that held it, whose release may
    /// never come, but not a newer press: when a shortcut is released and
    /// pressed again before this arrives, that press starts the next capture
    /// and its release must still stop it. If no capture comes of it, its
    /// next press starts one.
    pub fn deactivate(&self) {
        let mut state = self.lock();
        let active = state.active.take();
        if state.owner_press() == active {
            state.release_owner();
        } else {
            state.orphan = state.owner_press();
        }
        state.capturing = false;
        state.unowned = false;
    }

    /// Whether the cancel shortcut is taken now: while any capture records.
    pub fn armed(&self) -> bool {
        self.lock().capturing
    }
}

/// A dictation shortcut's keys did `input`: the dictation hears what its
/// mode makes of it.
pub fn input(shortcuts: &Shortcuts, source: usize, input: Input) {
    let outcome = shortcuts.inner.presses.input(source, input, Instant::now());
    if let Some(event) = outcome.event {
        shortcuts.emit(Event::Dictation(event));
    }
    // Sent whether or not the capture is active yet: its stop phrase may
    // end it from now on.
    if outcome.locked {
        shortcuts.emit(Event::Dictation(ShortcutEvent::HandsFree));
    }
}

/// Return was pressed: with a dictation shortcut's keys down, it finishes the dictation and sends
/// it. Whether it did, so the focused app must not hear it too.
#[cfg(target_os = "macos")]
pub fn return_pressed(shortcuts: &Shortcuts) -> bool {
    let ends = shortcuts.inner.presses.ends_with_return(Instant::now());
    if ends {
        anlg_shortcut_macos::own_presses::note();
        shortcuts.emit(Event::Dictation(ShortcutEvent::ReleasedToSend));
    }
    ends
}

/// The cancel shortcut was pressed: a long dictation asks first
/// ([`crate::cancel_confirm`]).
pub fn cancel_pressed(shortcuts: &Shortcuts) {
    if crate::cancel_confirm::pressed(shortcuts) {
        cancel(shortcuts);
    }
}

pub fn cancel(shortcuts: &Shortcuts) {
    shortcuts.inner.presses.reset();
    if !crate::cancel_confirm::heard_again(shortcuts) {
        shortcuts.emit(Event::Dictation(ShortcutEvent::Cancelled));
    }
}

/// The desktop took the shortcuts back, so nothing could end the dictation
/// that records: it is let go, and the ones before it carry on.
#[cfg(target_os = "linux")]
pub fn keys_lost(shortcuts: &Shortcuts) {
    shortcuts.inner.presses.reset();
    shortcuts.emit(Event::Dictation(ShortcutEvent::Discarded));
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRESS: Input = Input::Press;
    const RELEASE: Input = Input::Release;

    fn events(presses: &Presses, start: Instant, inputs: &[(u64, usize, Input)]) -> Vec<String> {
        inputs
            .iter()
            .filter_map(|&(ms, source, input)| {
                presses
                    .input(source, input, start + Duration::from_millis(ms))
                    .event
            })
            .map(|event| match event {
                ShortcutEvent::Pressed { source } => format!("start {source}"),
                ShortcutEvent::Released => "stop".into(),
                ShortcutEvent::Discarded => "discard".into(),
                _ => "other".into(),
            })
            .collect()
    }

    fn with(modes: &[ShortcutMode]) -> Presses {
        let presses = Presses::default();
        presses.configure(modes.iter().map(|&mode| Reading {
            mode,
            ends_on_release: false,
        }));
        presses
    }

    fn modifiers_alone(mode: ShortcutMode) -> Presses {
        let presses = Presses::default();
        presses.configure([Reading {
            mode,
            ends_on_release: true,
        }]);
        presses
    }

    /// Command-Tab ended a dictation started with Command, so it could not start in one app and
    /// go on in another.
    #[test]
    fn a_modifier_shared_with_another_shortcut_ends_a_dictation_only_when_tapped_alone() {
        let start = Instant::now();
        for joined in [Input::Discard, Input::Join] {
            let presses = modifiers_alone(ShortcutMode::Tap);
            let mut inputs = vec![(0, 0, PRESS), (100, 0, RELEASE), (2_000, 0, PRESS)];
            inputs.push((2_100, 0, joined));
            // Nothing reports the release of a discarded press.
            if joined == Input::Join {
                inputs.push((2_200, 0, RELEASE));
            }
            assert_eq!(events(&presses, start, &inputs), ["start 0"]);
            assert_eq!(events(&presses, start, &[(5_000, 0, PRESS)]), [""; 0]);
            assert_eq!(events(&presses, start, &[(5_100, 0, RELEASE)]), ["stop"]);
        }
    }

    /// Every dictation was sent, or none: Return pressed with the shortcut now asks for it.
    #[test]
    fn return_ends_a_dictation_only_while_its_shortcut_is_down_to_end_it() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let presses = modifiers_alone(ShortcutMode::Tap);
        assert!(!presses.ends_with_return(at(0)));
        presses.input(0, PRESS, at(0));
        assert!(
            !presses.ends_with_return(at(50)),
            "the press that starts it"
        );
        presses.input(0, RELEASE, at(100));
        assert!(
            !presses.ends_with_return(at(1_000)),
            "typed while dictating"
        );
        presses.input(0, PRESS, at(2_000));
        assert!(presses.ends_with_return(at(2_050)));
        assert!(!presses.ends_with_return(at(2_060)), "once");
        let after = [
            (2_070, 0, Input::Join),
            (2_100, 0, RELEASE),
            (4_000, 0, PRESS),
        ];
        assert_eq!(events(&presses, start, &after), ["start 0"]);

        let held = modifiers_alone(ShortcutMode::Hold);
        held.input(0, PRESS, at(0));
        assert!(!held.ends_with_return(at(100)), "Command-Return elsewhere");
        assert!(held.ends_with_return(at(900)));
        assert!(held.input(0, RELEASE, at(950)).event.is_none());
    }

    #[test]
    fn the_first_shortcut_to_start_owns_the_dictation_until_it_ends() {
        let presses = with(&[ShortcutMode::Hold, ShortcutMode::Hold]);
        let start = Instant::now();
        assert_eq!(
            events(
                &presses,
                start,
                &[
                    (0, 0, PRESS),
                    (10, 1, PRESS),
                    (20, 1, RELEASE),
                    (30, 0, RELEASE),
                    (40, 1, PRESS),
                    (50, 0, Input::Discard),
                    (60, 1, RELEASE),
                ],
            ),
            ["start 0", "stop", "start 1", "stop"]
        );
    }

    /// Windows and Linux had only press-and-hold or a toggle for every
    /// shortcut, and the double-tap lock only on macOS and KDE.
    #[test]
    fn each_mode_starts_and_stops_as_it_says_on_every_platform() {
        let start = Instant::now();
        let run = |mode, inputs: &[(u64, Input)]| {
            let inputs: Vec<_> = inputs.iter().map(|&(ms, i)| (ms, 0, i)).collect();
            events(&with(&[mode]), start, &inputs)
        };
        let hold = [(0, PRESS), (900, RELEASE)];
        assert_eq!(run(ShortcutMode::Hold, &hold), ["start 0", "stop"]);
        assert_eq!(
            run(ShortcutMode::HoldOrDoubleTap, &hold),
            ["start 0", "stop"]
        );
        assert_eq!(run(ShortcutMode::Tap, &hold), ["start 0"]);
        assert!(run(ShortcutMode::DoubleTap, &hold).is_empty());

        // Two quick taps, then one more later.
        let taps = [
            (0, PRESS),
            (100, RELEASE),
            (250, PRESS),
            (350, RELEASE),
            (3_000, PRESS),
            (3_100, RELEASE),
        ];
        assert_eq!(
            run(ShortcutMode::Hold, &taps),
            ["start 0", "stop", "start 0", "stop", "start 0", "stop"]
        );
        // The second tap's release is held back: hands-free until the next press.
        assert_eq!(
            run(ShortcutMode::HoldOrDoubleTap, &taps),
            ["start 0", "stop", "start 0", "stop"]
        );
        assert_eq!(
            run(ShortcutMode::Tap, &taps),
            ["start 0", "stop", "start 0"]
        );
        assert_eq!(run(ShortcutMode::DoubleTap, &taps), ["start 0", "stop"]);

        // Taps too far apart never lock or start a double tap.
        let slow = [(0, PRESS), (100, RELEASE), (900, PRESS), (1_000, RELEASE)];
        assert_eq!(
            run(ShortcutMode::HoldOrDoubleTap, &slow),
            ["start 0", "stop", "start 0", "stop"]
        );
        assert!(run(ShortcutMode::DoubleTap, &slow).is_empty());
    }

    #[test]
    fn a_repeating_held_press_is_one_press_and_a_lost_release_is_not_forever() {
        let start = Instant::now();
        let presses = with(&[ShortcutMode::Tap]);
        assert_eq!(
            events(
                &presses,
                start,
                &[
                    (0, 0, PRESS),
                    (500, 0, PRESS),
                    (900, 0, PRESS),
                    (1_300, 0, RELEASE)
                ],
            ),
            ["start 0"]
        );
        let presses = with(&[ShortcutMode::Hold]);
        assert_eq!(
            events(&presses, start, &[(0, 0, PRESS), (5_000, 0, PRESS)]),
            ["start 0", "stop"]
        );
    }

    /// The stop phrase never ended a held dictation whose double tap locked
    /// it before its capture became active.
    #[test]
    fn a_double_tap_locks_a_held_dictation_before_its_capture_is_active() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let presses = with(&[ShortcutMode::HoldOrDoubleTap]);
        presses.input(0, PRESS, at(0));
        presses.input(0, RELEASE, at(100));
        presses.input(0, PRESS, at(200));
        assert!(presses.input(0, RELEASE, at(300)).locked);
    }

    /// A CLI dictation took two Tap presses to stop, and the cancel
    /// shortcut wasn't taken for it.
    #[test]
    fn one_press_of_any_shortcut_stops_a_capture_the_cli_started() {
        let start = Instant::now();
        let presses = with(&[ShortcutMode::Tap, ShortcutMode::DoubleTap]);
        presses.activate(false);
        assert!(presses.armed());
        assert_eq!(
            events(&presses, start, &[(0, 0, PRESS), (100, 0, RELEASE)]),
            ["stop"]
        );
        presses.deactivate();
        presses.activate(false);
        assert_eq!(events(&presses, start, &[(2_000, 1, PRESS)]), ["stop"]);
        presses.deactivate();
        assert_eq!(
            events(&presses, start, &[(4_000, 0, PRESS), (4_100, 0, RELEASE)]),
            ["start 0"]
        );
    }

    /// macOS never reports the release of a press another shortcut took, so
    /// the next held dictation never stopped.
    #[test]
    fn a_discarded_press_leaves_the_next_one_to_start_and_stop_as_usual() {
        let start = Instant::now();
        let presses = with(&[ShortcutMode::Hold]);
        assert_eq!(
            events(
                &presses,
                start,
                &[
                    (0, 0, PRESS),
                    (50, 0, Input::Discard),
                    (600, 0, PRESS),
                    (1_100, 0, RELEASE)
                ],
            ),
            ["start 0", "discard", "start 0", "stop"]
        );
    }

    /// A capture a quick double tap held, ended by its stop phrase, the
    /// microphone or the CLI, took two presses to dictate again.
    #[test]
    fn a_double_tap_that_joined_a_capture_ended_elsewhere_holds_nothing_after() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let presses = with(&[ShortcutMode::HoldOrDoubleTap]);
        presses.input(0, PRESS, at(0));
        presses.activate(true);
        presses.input(0, RELEASE, at(100));
        presses.input(0, PRESS, at(200));
        presses.input(0, RELEASE, at(300));
        presses.deactivate();
        assert_eq!(events(&presses, start, &[(2_000, 0, PRESS)]), ["start 0"]);
    }

    #[test]
    fn a_hands_free_capture_ended_elsewhere_lets_the_next_press_start_one() {
        let start = Instant::now();
        let presses = with(&[ShortcutMode::Tap]);
        assert_eq!(
            events(&presses, start, &[(0, 0, PRESS), (100, 0, RELEASE)]),
            ["start 0"]
        );
        presses.activate(true);
        // Cancelled from the indicator.
        presses.deactivate();
        assert_eq!(events(&presses, start, &[(2_000, 0, PRESS)]), ["start 0"]);
    }

    #[test]
    fn a_quick_second_press_still_stops_its_capture_when_the_first_ends_late() {
        let start = Instant::now();
        let presses = with(&[ShortcutMode::Hold, ShortcutMode::Hold]);
        let pass = |ms, source, input| {
            presses
                .input(source, input, start + Duration::from_millis(ms))
                .event
                .is_some()
        };

        assert!(pass(0, 0, PRESS));
        presses.activate(true);
        assert!(pass(100, 0, RELEASE));
        assert!(pass(200, 0, PRESS));
        presses.deactivate();
        assert!(pass(300, 0, RELEASE));

        // A release that never came no longer blocks the next dictation.
        assert!(pass(400, 0, PRESS));
        presses.activate(true);
        presses.deactivate();
        assert!(pass(500, 1, PRESS));
    }
}
