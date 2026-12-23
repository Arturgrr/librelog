use serde::{Serialize, ser::Serializer};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("The replay is off. Turn it on in Settings first.")]
    ReplayOff,
    #[error("The replay is still starting, or it stopped.")]
    ReplayNotReady,
    #[error("There is nothing to save yet.")]
    NothingHeld,
    #[error("Could not save the replay: {0}")]
    Replay(String),
    #[error("The screen memory could not be read: {0}")]
    Memory(String),
    #[error("{0}")]
    Io(#[from] std::io::Error),
}

impl From<sqlx::Error> for Error {
    fn from(error: sqlx::Error) -> Self {
        Self::Memory(error.to_string())
    }
}

impl Serialize for Error {
    fn serialize<S>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(self.to_string().as_ref())
    }
}
