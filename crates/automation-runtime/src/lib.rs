//! When automations run and in what order: those a meeting or note sets off, one after the
//! other; scheduled digests at their time; and the agent profile's and the knowledge base's
//! automatic updates.
//!
//! [`reduce`] is a pure state machine: no I/O, clock, text for people or Tauri. It hears
//! [`AutomationEvent`]s with the time they happened and answers with [`AutomationEffect`]s, which
//! an executor carries out and answers. [`Runtime`] keeps the effects no executor has taken yet,
//! so a run survives the window that was carrying it out.

mod reduce;
mod runtime;
mod schedule;
mod types;

pub use reduce::{State, reduce};
pub use runtime::Runtime;
pub use schedule::{is_schedule_due, latest_scheduled_time};
pub use types::*;
