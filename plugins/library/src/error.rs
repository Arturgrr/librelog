pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Another backup, restore or import is running. Wait for it to finish.")]
    Busy,
    #[error("The folder of Librelog's data is unknown.")]
    NoDataFolder,
    #[error("Choose what to import again.")]
    NoPreview,
    #[error(transparent)]
    Import(#[from] anlg_meeting_import::Error),
    #[error(transparent)]
    Library(#[from] anlg_agent_access::Error),
    #[error(transparent)]
    Backup(#[from] anlg_backup::Error),
}

impl From<Error> for String {
    fn from(error: Error) -> Self {
        error.to_string()
    }
}
