//! What Show (Annotate in the code) is doing, and what happens next: one recording at a time is
//! transcribed, finalized and pasted, or answers what an agent asked to be shown.
//!
//! [`reduce`] is a pure state machine: no I/O, clock, text for people or engine. It hears
//! [`Event`]s, what the person asked for, what the recording did and how each step went, and
//! answers with [`Effect`]s for its executor to carry out in order. An effect with a `step` is
//! answered once, with the same `step`; the answer to a step nobody waits for any more changes
//! nothing, so a late one is harmless and a wait never has to be called off.
//!
//! The rules that are easy to break, each with a test beside [`reduce`]:
//! - Every failure ends at idle, or where the engine says the recording is.
//! - A stop pressed while the recording starts stops it as soon as it has started.
//! - An annotation is finalized without words when they can't be had, and once more, with the
//!   same words, when finalizing fails.
//! - Pasting the last one waits for the one being prepared, and never pastes the one before.

mod destinations;
mod narration;
mod paste;
mod reduce;
mod requests;
mod system;
mod types;
mod wheel;

pub use destinations::{LastDestinations, Place, PlaceTarget};
pub use narration::{NARRATION_SETTLES_MS, narration_microphone};
pub use paste::shell_escape_path;
pub use reduce::{BUSY_RETRY_MS, PASTE_GAP_MS, PASTE_WAIT_MS, Runtime, State, reduce, runs};
pub use requests::REQUEST_EXPIRES_MS;
pub use system::*;
pub use types::*;
pub use wheel::{LINES_PER_CLICK, PIXELS_PER_CLICK, ScrollUnit, wheel_clicks};
