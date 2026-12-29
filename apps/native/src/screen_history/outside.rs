use std::path::{Path, PathBuf};

use anlg_screen_history::{
    HistoryStatus, MemorySettings, Moment, ReadsPictures, Recap, ReplaySettings, Usage,
};
use futures::future::BoxFuture;
use gpui::App;

use super::{HistoryKeys, recap::Day};

pub type Answer<T> = BoxFuture<'static, Result<T, String>>;

/// What the replay and the screen memory ask of the rest of the computer. What
/// fails says why in English.
pub trait Outside: Send + Sync {
    fn status(&self) -> HistoryStatus;
    /// These take effect in the order of the calls, before each one returns.
    fn configure_replay(&self, settings: ReplaySettings);
    fn configure_memory(&self, settings: MemorySettings);
    fn pause_memory(&self, paused: bool);

    fn save_replay(&self) -> Answer<PathBuf>;
    /// The folder of the replays, made when it is missing.
    fn replays(&self) -> Answer<PathBuf>;

    /// The moments with every word, the newest first, or all without words.
    fn search(&self, words: String) -> Answer<Vec<Moment>>;
    /// A JPEG, or nothing when it is gone.
    fn picture(&self, id: i64) -> Answer<Option<Vec<u8>>>;
    /// The moments of a day in order, with its recap.
    fn day(&self, day: Day) -> Answer<(Vec<Moment>, Option<Recap>)>;
    fn keep_recap(&self, recap: Recap) -> Answer<()>;
    fn usage(&self) -> Answer<Usage>;
    fn delete(&self, id: i64) -> Answer<()>;
    fn delete_all(&self) -> Answer<()>;

    fn reads_pictures(&self) -> Answer<ReadsPictures>;
    /// Asks the person to let the app see the screen.
    fn ask_for_screen(&self) -> Answer<()>;

    /// Ends both, before the app does.
    fn stop(&self) -> BoxFuture<'static, ()>;
    fn hold(&self, keys: HistoryKeys);
    /// Shows a file in the system's file manager.
    fn reveal(&self, path: &Path, cx: &App);
    /// Opens a folder.
    fn open(&self, path: &Path, cx: &App);
}
