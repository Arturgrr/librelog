//! What dictation is doing, and what happens next: one capture at a time feeds a queue of
//! accepted dictations, each transcribed, refined and inserted in the order it was made.
//!
//! [`reduce`] is a pure state machine: no I/O, clock, randomness, text for people or Tauri. It
//! hears [`Event`]s, what the person asked for and how each step went, and answers with
//! [`Effect`]s for its executor to carry out in order. Today that is the desktop app's webview,
//! which opens the microphone through the dictation plugin and calls the AI model; a native
//! front end would carry out the same effects.
//!
//! The rules that are easy to break, each with a test beside [`reduce`]:
//! - Neither starting nor cancelling a capture touches the dictations already accepted.
//! - A capture released while its microphone opens stops as soon as it has opened, unless it is
//!   pressed again first (a quick double tap).
//! - A capture cancelled while its microphone opens is let go only once it has opened, and one
//!   whose start was refused never owned the recorder, so nothing is cancelled for it.
//! - Text never goes in while a capture is held or insertions are paused.
//! - A step already under way is waited for after a cancel, and what it answers is dropped.

mod reduce;
mod runtime;
mod types;

pub use reduce::{MAX_PENDING_JOBS, State, attach, reduce};
pub use runtime::Runtime;
pub use types::*;
