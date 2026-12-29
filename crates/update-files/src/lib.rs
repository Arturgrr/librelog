//! The files of an update of the app: the feed that says which one is out, the
//! download, the check of its signature, where downloads wait and putting one
//! in the place of the app that runs.

mod cache;
mod download;
mod feed;
mod install;

pub use cache::{cache_file, is_older, newest_cached, prune};
pub use download::{download_to_path, verify_signature};
pub use feed::{Release, latest, of_version};
pub use install::{replace_app, replace_file};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Http(#[from] reqwest::Error),
    #[error("update download failed with status {0}")]
    DownloadStatus(u16),
    #[error("invalid update download response")]
    InvalidDownloadResponse,
    #[error("update signature verification failed")]
    InvalidSignature,
    #[error("the list of versions can't be read: {0}")]
    InvalidFeed(#[from] serde_json::Error),
    #[error("the update does not hold the app")]
    NoApp,
    #[error("Librelog can't write in {0}, where it is installed")]
    NotWritable(String),
}
