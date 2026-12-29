//! The screen history: the replay (the last seconds of the screen, held in
//! memory and saved with a shortcut) and the screen memory (pictures of the
//! window in front every few seconds, searchable by the text in them). Both
//! are off until turned on, run only on this computer, and ask
//! [`watch`] about the window in front before they keep anything.

mod error;
mod lock;
mod memory;
mod replay;
mod watch;

use std::path::Path;
use std::sync::Arc;

pub use anlg_dictation_core::context::ContextExclusions;
pub use error::*;
pub use memory::{Memory, MemoryPhase, MemorySettings, MemoryStatus, Moment, Recap, Usage};
pub use replay::{Replay, ReplayPhase, ReplaySettings, ReplayStatus};
pub use watch::Hold;

/// Where both stand.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct HistoryStatus {
    pub replay: ReplayStatus,
    pub memory: MemoryStatus,
}

/// Both, which are configured from inside a Tokio runtime.
pub struct ScreenHistory {
    pub replay: Arc<Replay>,
    pub memory: Arc<Memory>,
}

impl ScreenHistory {
    /// `root` holds the `replays` and `screen-memory` folders. `changed` is
    /// called whenever one of them starts, stops, holds or fails.
    pub fn new(root: &Path, changed: impl Fn() + Clone + Send + Sync + 'static) -> Self {
        Self {
            replay: Arc::new(Replay::new(root.join("replays"), changed.clone())),
            memory: Arc::new(Memory::new(root.join("screen-memory"), changed)),
        }
    }

    pub fn status(&self) -> HistoryStatus {
        HistoryStatus {
            replay: self.replay.status(),
            memory: self.memory.status(),
        }
    }

    /// Stops both, for an app that is quitting: what the replay holds is gone.
    /// Blocks while the capture ends.
    pub fn stop(&self) {
        self.memory.stop();
        self.replay.stop();
    }
}

/// Whether pictures of the screen can be read here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReadsPictures {
    Ready,
    NeedsPermission,
    /// Why not, in English.
    No(String),
}

/// Blocks for a moment.
pub fn reads_pictures() -> ReadsPictures {
    match anlg_screen_ocr::available() {
        Err(error) => ReadsPictures::No(error.to_string()),
        Ok(()) if !anlg_screen_ocr::window::allowed() => ReadsPictures::NeedsPermission,
        Ok(()) => ReadsPictures::Ready,
    }
}

/// `dir`, only for this person to open.
pub fn private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// A new file only for this person to read.
fn create_private(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    create_private(path)?.write_all(bytes)
}
