pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("The backup was stopped.")]
    Cancelled,
    #[error("This is not a Librelog backup.")]
    NotABackup,
    #[error("The backup is incomplete or damaged: {0}")]
    Damaged(String),
    #[error(
        "This backup was made by a newer version of Librelog (format {found}; this version reads up to {supported}). Update Librelog to restore it."
    )]
    NewerFormat { found: u32, supported: u32 },
    #[error("There is not enough free space: {} needed, {} free.", size(*.needed), size(*.available))]
    NoSpace { needed: u64, available: u64 },
    #[error("Another restore is running. Wait for it to finish.")]
    Busy,
    #[error("The folder that holds the notes is unknown.")]
    NoLibraryFolder,
    #[error("{path}: {source}")]
    Io {
        path: String,
        source: std::io::Error,
    },
    #[error("The database could not be used: {0}")]
    Database(#[from] sqlx::Error),
}

impl Error {
    pub(crate) fn io(path: &std::path::Path) -> impl FnOnce(std::io::Error) -> Self {
        let path = path.display().to_string();
        move |source| Self::Io { path, source }
    }

    pub(crate) fn damaged(what: impl Into<String>) -> Self {
        Self::Damaged(what.into())
    }

    /// Whether the whole run has to end, and not just the item at hand.
    pub(crate) fn is_fatal(&self) -> bool {
        match self {
            Self::Cancelled | Self::NoSpace { .. } => true,
            Self::Io { source, .. } => source.kind() == std::io::ErrorKind::StorageFull,
            _ => false,
        }
    }
}

fn size(bytes: u64) -> String {
    const MB: f64 = 1_000_000.0;
    let mb = bytes as f64 / MB;
    if mb >= 1_000.0 {
        format!("{:.1} GB", mb / 1_000.0)
    } else {
        format!("{} MB", mb.ceil())
    }
}
