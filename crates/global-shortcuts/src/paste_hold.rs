//! Paste last's tap and hold, after Hex's Paste Last picker
//! (`docs/features/dictation.md`, MIT, © 2026 Christopher Langton): a tap
//! pastes the newest dictation as it comes up, and holding the keys opens a
//! picker of the history instead.

use std::sync::Mutex;
use std::time::Duration;

use crate::{Event, Shortcuts};

/// How long the keys stay down before a press is a hold.
const HOLD: Duration = Duration::from_millis(300);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Edge {
    None,
    Paste,
    Pick,
}

/// One press at a time, numbered so a hold's timer knows whether its press
/// is still the one down.
#[derive(Debug, Default)]
struct Gesture {
    presses: u64,
    down: Option<u64>,
    picked: bool,
}

impl Gesture {
    /// A press; the number its hold timer waits on, or none for a repeat
    /// of the press already down.
    fn pressed(&mut self) -> Option<u64> {
        if self.down.is_some() {
            return None;
        }
        self.presses += 1;
        self.down = Some(self.presses);
        self.picked = false;
        Some(self.presses)
    }

    fn released(&mut self) -> Edge {
        if self.down.take().is_none() || self.picked {
            return Edge::None;
        }
        Edge::Paste
    }

    /// Press `press`'s hold time passed.
    fn held(&mut self, press: u64) -> Edge {
        if self.down != Some(press) || self.picked {
            return Edge::None;
        }
        self.picked = true;
        Edge::Pick
    }
}

static GESTURE: Mutex<Gesture> = Mutex::new(Gesture {
    presses: 0,
    down: None,
    picked: false,
});

fn gesture() -> std::sync::MutexGuard<'static, Gesture> {
    GESTURE.lock().unwrap_or_else(|e| e.into_inner())
}

fn emit(shortcuts: &Shortcuts, edge: Edge) {
    let pick = match edge {
        Edge::None => return,
        Edge::Paste => false,
        Edge::Pick => true,
    };
    shortcuts.emit(Event::PasteLast { pick });
}

/// The paste-last shortcut went down or came up.
pub(crate) fn edge(shortcuts: &Shortcuts, down: bool) {
    if !down {
        let edge = gesture().released();
        emit(shortcuts, edge);
        return;
    }
    let Some(press) = gesture().pressed() else {
        return;
    };
    let owner = shortcuts.clone();
    shortcuts.spawn(async move {
        tokio::time::sleep(HOLD).await;
        let edge = gesture().held(press);
        emit(&owner, edge);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Paste last pasted on every press; a hold now opens the picker and
    /// pastes nothing, and a tap still pastes once.
    #[test]
    fn a_tap_pastes_and_a_hold_picks_once() {
        let mut gesture = Gesture::default();
        let tap = gesture.pressed().unwrap();
        assert_eq!(gesture.released(), Edge::Paste);
        assert_eq!(gesture.held(tap), Edge::None);

        let hold = gesture.pressed().unwrap();
        assert_eq!(gesture.pressed(), None, "a key repeat is the same press");
        assert_eq!(gesture.held(hold), Edge::Pick);
        assert_eq!(gesture.held(hold), Edge::None);
        assert_eq!(gesture.released(), Edge::None);
        assert_eq!(gesture.released(), Edge::None);
    }
}
