use serde::{Serialize, ser::Serializer};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("failed to start event tap: {0}")]
    TapStart(String),
    #[error("not supported on this platform")]
    Unsupported,
    /// The native shortcut backend could not start; said as is.
    #[error("{0}")]
    Native(String),
}

impl Serialize for Error {
    fn serialize<S>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(self.to_string().as_ref())
    }
}
