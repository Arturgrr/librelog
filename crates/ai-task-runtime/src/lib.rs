//! What happens to the summaries and titles the AI writes: which are being written, what comes
//! next for each, when a step is tried again or the fallback model takes over, and how long a
//! model may stay silent.
//!
//! [`reduce`] is a pure state machine: no I/O, clock, text for people or Tauri. It hears
//! [`AiTaskEvent`]s, what was asked for and how each step went, and answers with
//! [`AiTaskEffect`]s for its executor to carry out in order. Today that is the desktop app's main
//! window, which holds the models, calls them and keeps the text they write.
//!
//! The rules that are easy to break, each with a test beside [`reduce`]:
//! - A task is written once at a time: asked for again meanwhile, it goes on as it was.
//! - Every run asked for ends exactly once, whatever became of it.
//! - What a stopped or replaced run still answers changes nothing.
//! - Only a locked database makes a step start again, so a text is never written twice because
//!   saving it failed.

mod reduce;
mod runtime;
mod types;

pub use reduce::{MAX_TASKS, State, reduce};
pub use runtime::Runtime;
pub use types::*;
