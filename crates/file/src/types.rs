#[derive(thiserror::Error, Debug)]
pub enum Error {
    #[error(transparent)]
    ReqwestError(#[from] reqwest::Error),
    #[error("Error while reading file: {0}")]
    FileIOError(#[from] std::io::Error),
    /// The server, or a proxy or firewall on the way, answered with an
    /// error status.
    #[error("Download failed with status {status}: {url}")]
    HttpStatus { status: u16, url: String },
    #[error("Download cancelled")]
    Cancelled,
    #[error("Other error: {0}")]
    OtherError(String),
}
