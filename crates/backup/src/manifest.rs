//! `manifest.json`: what the file holds.

use serde::{Deserialize, Serialize};

use crate::{Error, Result};

pub(crate) const FORMAT: &str = "librelog-backup";
/// Raised only when an older reader would restore the file wrongly. New
/// tables, columns and kinds of file don't raise it: a reader leaves out
/// what it doesn't know.
pub const FORMAT_VERSION: u32 = 1;
pub(crate) const MANIFEST: &str = "manifest.json";
pub(crate) const DATABASE: &str = "library.db";
pub(crate) const CAPTURES: &str = "captures.json";
pub(crate) const MAX_MANIFEST_BYTES: u64 = 256 * 1024 * 1024;

macro_rules! counts {
    ($($(#[$doc:meta])* $field:ident),* $(,)?) => {
        /// How many of each thing.
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
        #[serde(rename_all = "camelCase", default)]
        pub struct Counts {
            $($(#[$doc])* pub $field: u32,)*
        }

        impl Counts {
            pub fn is_empty(&self) -> bool {
                *self == Self::default()
            }

            /// Each count with its name in the JSON output.
            pub fn named(&self) -> Vec<(&'static str, u32)> {
                vec![$((stringify!($field), self.$field)),*]
            }
        }
    };
}

counts! {
    notes,
    transcripts,
    recordings,
    attachments,
    folders,
    contacts,
    tags,
    tasks,
    templates,
    note_types,
    chats,
    daily_notes,
    dictations,
    captures,
    annotations,
    /// Settings, and entries of lists such as the Dictionary, presets,
    /// modes, scripts and automations.
    settings,
}

/// Something the backup leaves out, and how many of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LeftOut {
    /// `sensitiveNotes`, `trashedNotes`, `capturesElsewhere`,
    /// `unreadableFiles`, or a newer build's word.
    pub what: String,
    pub count: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Kind {
    Recording,
    Attachment,
    Material,
    Capture,
    Annotation,
    Dictation,
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct FileEntry {
    /// The name in the ZIP.
    pub path: String,
    pub size: u64,
    pub sha256: String,
    pub kind: Kind,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub format: String,
    pub format_version: u32,
    pub created_at: String,
    pub app_version: String,
    pub platform: String,
    pub counts: Counts,
    #[serde(default)]
    pub left_out: Vec<LeftOut>,
    /// The ids that mean "this person's library" in the rows, which become
    /// the ids of the library restored to.
    #[serde(default)]
    pub(crate) own_ids: Vec<String>,
    pub(crate) database: FileEntry,
    #[serde(default)]
    pub(crate) captures: Option<FileEntry>,
    pub(crate) files: Vec<FileEntry>,
}

impl Manifest {
    pub(crate) fn parse(bytes: &[u8]) -> Result<Self> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Head {
            format: String,
            format_version: u32,
        }
        // The version is read before anything a newer one may have changed.
        let head: Head = serde_json::from_slice(bytes).map_err(|_| Error::NotABackup)?;
        if head.format != FORMAT {
            return Err(Error::NotABackup);
        }
        if head.format_version > FORMAT_VERSION {
            return Err(Error::NewerFormat {
                found: head.format_version,
                supported: FORMAT_VERSION,
            });
        }
        serde_json::from_slice(bytes).map_err(|error| Error::damaged(format!("manifest: {error}")))
    }

    /// The bytes of the files, without the database.
    pub fn file_bytes(&self) -> u64 {
        self.files
            .iter()
            .fold(0, |total, file| total.saturating_add(file.size))
    }

    pub fn total_bytes(&self) -> u64 {
        self.file_bytes().saturating_add(self.database.size)
    }
}
