//! Once a dictation has recorded for [`LONG_RECORDING`], its cancel shortcut
//! asks first: the first press keeps recording and the HUD says a second
//! press discards it; a second press within [`CONFIRM_WINDOW`] cancels as a
//! cancel always has, and a later one asks again. Shorter dictations cancel
//! on the first press. Ported from Hex's `src/dictation/cancel_confirm.rs`
//! (MIT, © 2026 Christopher Langton), always on.
//!
//! Every cancel shortcut asks [`pressed`] before it cancels: Escape through
//! tauri-plugin-global-shortcut, the Wayland portal's cancel shortcut, and
//! Escape in the macOS event tap. Librelog's own cancels (the HUD, the tray,
//! a portal session that ended) never ask.

use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

use tauri::{AppHandle, Manager, Runtime};
use tauri_specta::Event;

use crate::ShortcutEvent;

/// How long a dictation records before its cancel shortcut asks first.
const LONG_RECORDING: Duration = Duration::from_secs(10);

/// How long a first press waits for the second that cancels.
const CONFIRM_WINDOW: Duration = Duration::from_secs(3);

/// On macOS one press of Escape reaches both the event tap and the Escape
/// hot key: what arrives this soon after a press that asked is that press.
const SAME_PRESS: Duration = Duration::from_millis(150);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Press {
    Cancel,
    /// The dictation goes on and the HUD asks for a second press.
    Ask,
    /// The press that just asked, heard again.
    Same,
}

#[derive(Debug, Default)]
struct Policy {
    /// When the current capture started, if one records.
    since: Option<Instant>,
    /// When a first press asked, if it still may be confirmed.
    asked_at: Option<Instant>,
}

impl Policy {
    fn started(&mut self, now: Instant) {
        *self = Self {
            since: Some(now),
            asked_at: None,
        };
    }

    fn ended(&mut self) {
        *self = Self::default();
    }

    fn press(&mut self, now: Instant) -> Press {
        if let Some(asked) = self.asked_at {
            let waited = now.saturating_duration_since(asked);
            if waited < SAME_PRESS {
                return Press::Same;
            }
            if waited <= CONFIRM_WINDOW {
                self.ended();
                return Press::Cancel;
            }
        }
        let long = self
            .since
            .is_some_and(|since| now.saturating_duration_since(since) >= LONG_RECORDING);
        if !long {
            // The other machine hearing this press cancels too.
            self.ended();
            return Press::Cancel;
        }
        self.asked_at = Some(now);
        Press::Ask
    }
}

#[derive(Default)]
pub struct CancelConfirm {
    policy: Mutex<Policy>,
    /// When a cancel was last heard, repeats included.
    cancelled_at: Mutex<Option<Instant>>,
}

impl CancelConfirm {
    /// A capture started (`true`) or ended, however it ended.
    pub fn set_active(&self, active: bool) {
        let mut policy = self.policy.lock().unwrap_or_else(|e| e.into_inner());
        if active {
            policy.started(Instant::now());
        } else {
            policy.ended();
        }
    }
}

/// The cancel shortcut was pressed: whether it cancels now. Otherwise the
/// dictation keeps recording, and a first press tells the HUD to ask for a
/// second ([`ShortcutEvent::CancelAsked`]).
pub fn pressed<R: Runtime>(app: &AppHandle<R>) -> bool {
    let press = app
        .state::<CancelConfirm>()
        .policy
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .press(Instant::now());
    if press == Press::Ask {
        tracing::info!("dictation cancel asked for a second press");
        let _ = ShortcutEvent::CancelAsked.emit(app);
    }
    press == Press::Cancel
}

/// Whether a cancel comes from the press the last one did: a second one would
/// cancel another dictation.
pub fn heard_again<R: Runtime>(app: &AppHandle<R>) -> bool {
    let confirm = app.state::<CancelConfirm>();
    let mut last = confirm
        .cancelled_at
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    last.replace(now)
        .is_some_and(|last| now.saturating_duration_since(last) < SAME_PRESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(start: Instant, seconds: f64) -> Instant {
        start + Duration::from_secs_f64(seconds)
    }

    #[test]
    fn a_short_dictation_cancels_on_the_first_press() {
        let start = Instant::now();
        let mut policy = Policy::default();
        assert_eq!(policy.press(start), Press::Cancel, "no capture known");
        policy.started(start);
        assert_eq!(policy.press(at(start, 9.5)), Press::Cancel);
    }

    /// One stray Escape threw a long dictation away.
    #[test]
    fn a_long_dictation_asks_and_cancels_on_a_second_press_within_the_window() {
        let start = Instant::now();
        let mut policy = Policy::default();
        policy.started(start);
        assert_eq!(policy.press(at(start, 30.0)), Press::Ask);
        assert_eq!(
            policy.press(at(start, 30.05)),
            Press::Same,
            "the same press heard by the other machine"
        );
        assert_eq!(policy.press(at(start, 32.0)), Press::Cancel);
        assert_eq!(
            policy.press(at(start, 32.05)),
            Press::Cancel,
            "the cancelling press heard again cancels too"
        );

        policy.started(at(start, 40.0));
        assert_eq!(policy.press(at(start, 55.0)), Press::Ask);
        assert_eq!(policy.press(at(start, 58.5)), Press::Ask, "too late");
        assert_eq!(policy.press(at(start, 59.0)), Press::Cancel);
    }

    #[test]
    fn a_new_capture_forgets_the_last_ones_question() {
        let start = Instant::now();
        let mut policy = Policy::default();
        policy.started(start);
        assert_eq!(policy.press(at(start, 30.0)), Press::Ask);
        policy.ended();
        policy.started(at(start, 31.0));
        assert_eq!(policy.press(at(start, 32.0)), Press::Cancel);
    }
}
