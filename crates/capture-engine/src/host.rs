use std::path::{Path, PathBuf};

use crate::event::CaptureEvent;
#[cfg(target_os = "linux")]
use crate::{linux::recorder::Monitor, types::CaptureCards};

/// Where the app's files and the user's folders are.
#[derive(Clone, Debug)]
pub struct Folders {
    /// Holds the captures index, the library and the thumbnails. The stable
    /// and Nightly apps share one.
    pub root: PathBuf,
    /// The user's Downloads, where captures go when no folder is chosen.
    pub downloads: Option<PathBuf>,
    /// The user's Pictures, where GNOME leaves a copy of each screenshot that
    /// is removed (Linux).
    pub pictures: Option<PathBuf>,
}

/// The computer's monitors, and the one the area selector is on.
#[cfg(target_os = "linux")]
#[derive(Clone, Debug, Default)]
pub struct Screens {
    pub all: Vec<Monitor>,
    pub current: Option<Monitor>,
}

/// What the app that captures does for it. A call may come on any thread, the
/// main one included when the app calls [`crate::Session`] from there; only
/// those about to capture (`settle_cards`, `open_selector`) always come on a
/// worker, and may wait for the main thread.
///
/// macOS draws its own selector, bar and cards; on Linux the app does, and its
/// windows talk back through [`crate::Overlays`].
pub trait Host: Send + Sync + 'static {
    fn emit(&self, event: CaptureEvent);

    /// Shows the file in the system's file manager.
    fn reveal(&self, path: &Path) -> Result<(), String>;

    /// Shows the card window with these cards, or hides it when there are
    /// none.
    #[cfg(target_os = "linux")]
    fn show_cards(&self, cards: &CaptureCards);

    /// Returns once the card window is off the screen (bounded), for a
    /// screenshot that must not show it.
    #[cfg(target_os = "linux")]
    fn settle_cards(&self);

    /// Opens the area selector over a whole screen, with the keyboard. It
    /// shows [`crate::Overlays::area_frame`] and answers with
    /// [`crate::Overlays::choose_area`]. Returns once it is open, or why not
    /// (bounded).
    #[cfg(target_os = "linux")]
    fn open_selector(&self) -> Result<(), String>;

    /// Whether the selector is still up: closed without an answer, the
    /// capture is cancelled.
    #[cfg(target_os = "linux")]
    fn selector_open(&self) -> bool;

    #[cfg(target_os = "linux")]
    fn close_selector(&self);

    /// The selector asked for its picture: give it the keyboard, and say
    /// where it is.
    #[cfg(target_os = "linux")]
    fn selector_screens(&self) -> Screens;
}
