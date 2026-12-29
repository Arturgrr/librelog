//! Dictation without its windows: recording from the microphone, putting text in other apps, and
//! the recordings the history keeps. Its async functions need a multi-threaded tokio runtime; a
//! [`recorder::Recorder`] takes the one it records on.

pub mod audio_reset;
pub mod environment;
mod error;
#[cfg(target_os = "linux")]
pub mod focused_output;
pub mod front_place;
pub mod history;
pub mod hud;
pub mod insertion;
pub mod keyboard_layout;
#[cfg(target_os = "linux")]
pub mod kwin;
pub mod language;
pub mod level;
pub mod lid;
pub mod microphone;
pub mod modes;
pub mod pieces;
pub mod preview;
pub mod recorder;
pub mod return_to_app;
pub mod screen_lock;
pub mod speech;
mod tail;
pub mod target_app;
pub mod voice_command;
pub mod voice_turn;
pub mod wake;
mod warm;

pub use error::Error;
