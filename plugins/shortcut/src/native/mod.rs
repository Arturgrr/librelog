//! The chord backends outside macOS: Windows' low-level keyboard and mouse
//! hooks, and X11's raw input with a passive grab on each bound mouse
//! button. Both feed [`crate::chord::Chords`] on a thread of their own and
//! stop when [`Hooks`] drops.

use tauri::{AppHandle, Runtime};

use crate::chord::Chord;

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub use self::windows::Hooks;

#[cfg(target_os = "linux")]
mod x11;
#[cfg(target_os = "linux")]
pub use self::x11::Hooks;

/// Hears each chord's input by its source, on the backend's thread.
type Sink = Box<dyn FnMut(usize, crate::press::Input) + Send>;

fn sink<R: Runtime>(app: AppHandle<R>) -> Sink {
    Box::new(move |source, input| crate::press::input(&app, source, input))
}

impl Hooks {
    pub fn start<R: Runtime>(
        app: AppHandle<R>,
        chords: Vec<(usize, Chord)>,
    ) -> Result<Self, String> {
        Self::run(chords, sink(app))
    }
}
