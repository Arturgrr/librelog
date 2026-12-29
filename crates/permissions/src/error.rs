pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Audio(#[from] anlg_audio::Error),
    #[error("audio provider not configured")]
    NoAudioProvider,
    #[error("permission assistant: {0}")]
    Assistant(String),
}
