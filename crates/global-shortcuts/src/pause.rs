use std::sync::atomic::{AtomicBool, Ordering};

use crate::{Event, Shortcuts};

/// Whether every Librelog shortcut is paused, from the tray until resumed.
/// Never saved: Librelog always starts with its shortcuts on. The app
/// releases every shortcut while paused, as while Settings records one, so
/// the keys reach other apps.
#[derive(Default)]
pub struct Pause(AtomicBool);

impl Shortcuts {
    pub fn paused(&self) -> bool {
        self.inner.pause.0.load(Ordering::SeqCst)
    }

    /// Says so ([`Event::Paused`]) when it changes.
    pub fn set_paused(&self, paused: bool) {
        if self.inner.pause.0.swap(paused, Ordering::SeqCst) != paused {
            tracing::info!(paused, "global shortcuts paused or resumed");
            self.emit(Event::Paused(paused));
        }
    }
}
