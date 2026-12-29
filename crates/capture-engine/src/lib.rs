//! Capture without an app around it: screenshots, screen recordings (MP4) and
//! GIFs, the cards they leave in the screen's corner, and the option to turn
//! macOS's own screenshot shortcuts off. It owns names and destinations, the
//! index of recent captures, thumbnails, GIF conversion, copying, cards and
//! the native event poll; the app maps shortcuts and settings to
//! [`Session`]'s methods. The native layer is `anlg_annotate_macos::capture`
//! on macOS and [`linux`] (portals, GStreamer and the app's windows) on Linux;
//! nothing captures on Windows.

mod edit;
mod error;
mod event;
mod export;
mod host;
mod library;
#[cfg(target_os = "linux")]
mod linux;
mod native;
mod process;
mod session;
mod system;
#[cfg(test)]
mod tests;
mod types;

use std::time::Duration;

pub use edit::*;
pub use error::*;
pub use event::*;
pub use host::*;
#[cfg(target_os = "linux")]
pub use linux::{Overlays, recorder};
pub use session::Session;
pub use types::*;

/// The longest a recording may ask to run: a long meeting.
pub const MAX_LONG_RECORDING_S: u32 = 6 * 60 * 60;

/// Stops every GStreamer pipeline Capture started (on Linux), for an app
/// that is exiting: each is asked to finish, which finalizes a recording's
/// file, and killed when it has not after `within`. Blocks for at most
/// about `within`; nothing to do elsewhere.
pub fn stop_pipelines(within: Duration) {
    #[cfg(target_os = "linux")]
    linux::stop_pipelines(within);
    #[cfg(not(target_os = "linux"))]
    let _ = within;
}
