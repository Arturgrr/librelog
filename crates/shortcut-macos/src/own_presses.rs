//! How many times Librelog's own shortcuts were pressed. The system hands those presses to
//! Librelog instead of the focused app, but an [`crate::EventTap`] sees them as it sees any other:
//! whoever watches one for what a person types needs to leave them out.

use std::sync::atomic::{AtomicU64, Ordering};

static PRESSES: AtomicU64 = AtomicU64::new(0);

/// Counts one press of a shortcut the focused app never saw.
pub fn note() {
    PRESSES.fetch_add(1, Ordering::SeqCst);
}

pub fn count() -> u64 {
    PRESSES.load(Ordering::SeqCst)
}
