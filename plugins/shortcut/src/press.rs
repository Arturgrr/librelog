use std::sync::Mutex;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager, Runtime};
use tauri_specta::Event;

use crate::{ShortcutEvent, ShortcutMode};

/// What a dictation shortcut's keys did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    Press,
    Release,
    /// The press turned out to be part of another shortcut (macOS).
    Discard,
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

/// One dictation shortcut's [`ShortcutMode`] over the presses and releases
/// any backend reports: tauri-plugin-global-shortcut, the Wayland portal and
/// macOS's event tap alike. The macOS processor's hold and double-tap lock
/// (`anlg_shortcut_macos::HotKeyProcessor`), and Hex's Tap and Double tap
/// (`src/linux/input.rs`, `src/windows/input.rs`; MIT, © 2026 Christopher
/// Langton). A desktop that never reports releases can only Tap.
#[derive(Debug, Default)]
struct Gesture {
    mode: ShortcutMode,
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
    fn new(mode: ShortcutMode) -> Self {
        Self {
            mode,
            ..Self::default()
        }
    }

    fn press(&mut self, now: Instant) -> Option<Turn> {
        if let Some(last) = self.down.replace(now)
            && now.saturating_duration_since(last) < REPEAT_GAP
        {
            return None;
        }
        self.pressed_at = Some(now);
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

    /// Forgets the dictation, but not whether the key is down.
    fn reset(&mut self) {
        self.phase = Phase::Idle;
        self.last_tap = None;
        self.swallow = self.down.is_some();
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
    capturing: bool,
    /// The cancel shortcut is taken: a capture records hands-free.
    armed: bool,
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

    /// Whether the cancel shortcut should now be taken, when that changed.
    fn rearm(&mut self) -> Option<bool> {
        let armed = self.capturing
            && self
                .owner
                .is_some_and(|(source, _)| self.gestures[source].phase == Phase::HandsFree);
        (armed != std::mem::replace(&mut self.armed, armed)).then_some(armed)
    }
}

/// What one input did: the event for the dictation, and whether the cancel
/// shortcut is now taken or let go.
struct Outcome {
    event: Option<ShortcutEvent>,
    armed: Option<bool>,
}

impl Presses {
    /// Each shortcut's mode, by its position in the configured list.
    pub fn configure(&self, modes: impl IntoIterator<Item = ShortcutMode>) {
        let mut state = self.lock();
        state.gestures = modes.into_iter().map(Gesture::new).collect();
        state.owner = None;
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn input(&self, source: usize, input: Input, now: Instant) -> Outcome {
        let mut state = self.lock();
        if state.owner.is_some_and(|(owner, _)| owner != source) {
            return Outcome {
                event: None,
                armed: None,
            };
        }
        let owned = state.owner.is_some();
        let turn = match input {
            Input::Press => state.gesture(source).press(now),
            Input::Release => state.gesture(source).release(now),
            Input::Discard => {
                state.gesture(source).reset();
                owned.then_some(Turn::Stop)
            }
        };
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
        let armed = state.rearm();
        Outcome { event, armed }
    }

    pub fn reset(&self) {
        let mut state = self.lock();
        state.owner = None;
        state.gestures.iter_mut().for_each(Gesture::reset);
    }

    /// A capture began, held by the current press if any. Whether the
    /// cancel shortcut is taken for it.
    pub fn activate(&self) -> bool {
        let mut state = self.lock();
        state.active = state.owner.map(|(_, press)| press);
        state.capturing = true;
        state.rearm();
        state.armed
    }

    /// A capture ended. Forgets the press that held it, whose release may
    /// never come, but not a newer press: when a shortcut is released and
    /// pressed again before this arrives, that press starts the next capture
    /// and its release must still stop it.
    pub fn deactivate(&self) {
        let mut state = self.lock();
        if state.owner.map(|(_, press)| press) == state.active.take() {
            state.release_owner();
        }
        state.capturing = false;
        state.rearm();
    }

    /// Whether the cancel shortcut is taken now.
    pub fn armed(&self) -> bool {
        self.lock().armed
    }
}

/// A dictation shortcut's keys did `input`: the dictation hears what its
/// mode makes of it, and the cancel shortcut follows.
pub fn input<R: Runtime>(app: &AppHandle<R>, source: usize, input: Input) {
    let outcome = app.state::<Presses>().input(source, input, Instant::now());
    if let Some(event) = outcome.event.clone() {
        let _ = event.emit(app);
    }
    if outcome.armed == Some(true) && outcome.event.is_none() {
        let _ = ShortcutEvent::HandsFree.emit(app);
    }
    if outcome.armed.is_some() {
        crate::global::cancel_armed_changed(app);
    }
}

/// The cancel shortcut was pressed: a long dictation asks first
/// ([`crate::cancel_confirm`]).
pub fn cancel_pressed<R: Runtime>(app: &AppHandle<R>) {
    if crate::cancel_confirm::pressed(app) {
        cancel(app);
    }
}

pub fn cancel<R: Runtime>(app: &AppHandle<R>) {
    app.state::<Presses>().reset();
    let _ = ShortcutEvent::Cancelled.emit(app);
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
        presses.configure(modes.iter().copied());
        presses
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

    /// The cancel shortcut used to be taken from every app for any capture,
    /// held ones included.
    #[test]
    fn the_cancel_shortcut_is_taken_only_while_a_capture_records_hands_free() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let presses = with(&[ShortcutMode::Hold, ShortcutMode::HoldOrDoubleTap]);

        presses.input(0, PRESS, at(0));
        assert!(!presses.activate());
        presses.input(0, RELEASE, at(500));
        presses.deactivate();

        presses.input(1, PRESS, at(1_000));
        presses.input(1, RELEASE, at(1_100));
        presses.input(1, PRESS, at(1_200));
        assert!(!presses.activate());
        assert_eq!(presses.input(1, RELEASE, at(1_300)).armed, Some(true));
        assert_eq!(presses.input(1, PRESS, at(4_000)).armed, Some(false));
        presses.deactivate();

        let presses = with(&[ShortcutMode::Tap]);
        presses.input(0, PRESS, at(0));
        assert!(presses.activate());
        presses.deactivate();
        assert!(!presses.armed());
    }

    #[test]
    fn a_hands_free_capture_ended_elsewhere_lets_the_next_press_start_one() {
        let start = Instant::now();
        let presses = with(&[ShortcutMode::Tap]);
        assert_eq!(
            events(&presses, start, &[(0, 0, PRESS), (100, 0, RELEASE)]),
            ["start 0"]
        );
        presses.activate();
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
        presses.activate();
        assert!(pass(100, 0, RELEASE));
        assert!(pass(200, 0, PRESS));
        presses.deactivate();
        assert!(pass(300, 0, RELEASE));

        // A release that never came no longer blocks the next dictation.
        assert!(pass(400, 0, PRESS));
        presses.activate();
        presses.deactivate();
        assert!(pass(500, 1, PRESS));
    }
}
