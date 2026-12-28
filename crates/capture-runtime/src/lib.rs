//! What Capture is doing, and what happens next: one screenshot or recording at a time, asked
//! for by the shortcuts and built from the settings.
//!
//! [`reduce`] is a pure state machine: no I/O, clock, text for people or engine. It hears
//! [`Event`]s and answers with [`Effect`]s for its executor to carry out in order. An effect
//! with a `step` is answered once, with the same `step`; the answer to a step nobody waits for
//! any more changes nothing.
//!
//! The rules that are easy to break, each with a test beside [`reduce`]:
//! - A record shortcut pressed again stops the recording, whatever it makes, and takes its own
//!   selector or countdown down.
//! - Every failure ends where the engine says it stands, and a press it was too busy for is
//!   not told.

mod library;
mod reduce;
mod request;
mod types;

pub use anlg_capture_core::{ImageFormat, Kind};
pub use library::{LibraryItem, merge_captures};
pub use reduce::{Runtime, State, reduce, runs};
pub use request::{COUNTDOWNS, Quality, Recording, Screenshot, Settings, quality};
pub use types::*;
