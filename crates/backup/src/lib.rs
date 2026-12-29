//! One file holding what Librelog keeps: the notes with their transcripts,
//! recordings and attachments, folders, contacts, tasks, templates, chats,
//! dictations, captures, screen annotations and settings.
//!
//! The file is a ZIP: `library.db`, an SQLite database with the rows,
//! `captures.json`, the files themselves, and `manifest.json` last, with the
//! size and SHA-256 of everything else. API keys, tokens and anything that
//! runs programs or sends data out are never written, nor taken from a file.
//!
//! Restoring adds what is missing and touches nothing that is there. A note
//! goes in whole, its files first and its rows in one transaction, so a
//! restore that was cut short is finished by running it again.

#![forbid(unsafe_code)]

mod archive;
mod create;
mod error;
mod files;
mod manifest;
mod restore;
mod settings;
mod snapshot;
mod tables;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

pub use create::{CreateOptions, Created, create};
pub use error::{Error, Result};
pub use manifest::{Counts, FORMAT_VERSION, LeftOut, Manifest};
pub use restore::{Failure, Plan, RestoreOptions, Restored, inspect, plan, restore, verify};

/// The extension of a backup file.
pub const EXTENSION: &str = "librelog-backup";

/// The tables a running app shows, to refresh after another process
/// restored into them.
pub const SHOWN_TABLES: [&str; 24] = [
    "sessions",
    "session_documents",
    "transcripts",
    "transcript_highlights",
    "session_participants",
    "session_attachments",
    "session_tags",
    "session_extra_folders",
    "action_items",
    "folders",
    "folder_attachments",
    "note_types",
    "organizations",
    "humans",
    "tags",
    "item_tags",
    "item_folders",
    "templates",
    "daily_notes",
    "chat_groups",
    "chat_messages",
    "dictation_history",
    "app_settings",
    "synced_preferences",
];

/// Where the app keeps its files.
#[derive(Clone, Debug)]
pub struct Roots {
    /// Folders holding `sessions/`: files are restored to the first one and
    /// read from all of them. Stable and Nightly share the notes but not
    /// this folder.
    pub vaults: Vec<PathBuf>,
    pub captures: PathBuf,
    pub annotations: PathBuf,
    /// The recordings of kept dictations.
    pub dictations: PathBuf,
}

impl Roots {
    /// The folders beside a database at `<base>/app.db`.
    pub fn beside(base: &Path) -> Self {
        Self {
            vaults: vec![base.to_path_buf()],
            captures: base.join("captures"),
            annotations: base.join("annotations"),
            dictations: base.join("dictation-history"),
        }
    }

    pub(crate) fn vault(&self) -> Result<&Path> {
        self.vaults
            .first()
            .map(PathBuf::as_path)
            .ok_or(Error::NoLibraryFolder)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    /// Reading the database.
    Reading,
    /// Copying notes and files.
    Copying,
    /// Writing the end of the file to disk.
    Finishing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub phase: Phase,
    pub done_bytes: u64,
    pub total_bytes: u64,
}

/// Hears how far a backup or a restore is, and can stop it.
#[derive(Clone)]
pub struct Control {
    cancelled: Arc<AtomicBool>,
    report: Arc<dyn Fn(Progress) + Send + Sync>,
}

impl Default for Control {
    fn default() -> Self {
        Self::new(|_| {})
    }
}

impl Control {
    pub fn new(report: impl Fn(Progress) + Send + Sync + 'static) -> Self {
        Self {
            cancelled: Arc::default(),
            report: Arc::new(report),
        }
    }

    /// One of the steps of a longer job, from `from` to `to` of its thousandths.
    /// It stops with the job.
    pub fn part(&self, from: u64, to: u64) -> Self {
        let whole = self.report.clone();
        Self {
            cancelled: self.cancelled.clone(),
            report: Arc::new(move |step| {
                let total = u128::from(step.total_bytes.max(1));
                let done = u128::from(step.done_bytes).min(total);
                let moved = u128::from(to.saturating_sub(from)) * done / total;
                whole(Progress {
                    phase: step.phase,
                    done_bytes: from + u64::try_from(moved).unwrap_or_default(),
                    total_bytes: 1000,
                });
            }),
        }
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    pub(crate) fn check(&self) -> Result<()> {
        if self.is_cancelled() {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }

    pub(crate) fn tell(&self, phase: Phase, done_bytes: u64, total_bytes: u64) {
        (self.report)(Progress {
            phase,
            done_bytes,
            total_bytes,
        });
    }
}

/// Free space on the volume that holds `path`, or the nearest existing
/// directory above it.
pub fn available_space(path: &Path) -> Option<u64> {
    let existing = path.ancestors().find(|dir| dir.exists())?;
    let canonical = existing.canonicalize().ok()?;
    sysinfo::Disks::new_with_refreshed_list()
        .list()
        .iter()
        .filter(|disk| {
            disk.mount_point()
                .canonicalize()
                .is_ok_and(|mount| canonical.starts_with(mount))
        })
        .max_by_key(|disk| disk.mount_point().components().count())
        .map(|disk| disk.available_space())
}

/// Fails when `needed` bytes are known not to fit where `path` is.
pub fn require_space(path: &Path, needed: u64) -> Result<()> {
    match available_space(path) {
        Some(available) if available < needed => Err(Error::NoSpace { needed, available }),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_tells_where_the_whole_job_is_and_stops_with_it() {
        let heard = Arc::new(std::sync::Mutex::new(Vec::new()));
        let whole = Control::new({
            let heard = heard.clone();
            move |step| heard.lock().unwrap().push(step.done_bytes)
        });
        let second = whole.part(500, 900);
        second.tell(Phase::Reading, 0, 0);
        second.tell(Phase::Copying, 1, 2);
        second.tell(Phase::Finishing, 3, 2);
        assert_eq!(*heard.lock().unwrap(), [500, 700, 900]);
        whole.cancel();
        assert!(second.check().is_err());
    }
}
