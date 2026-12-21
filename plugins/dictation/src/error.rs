use serde::{Serialize, ser::Serializer};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("not supported on this platform")]
    Unsupported,
    #[error("voice recording is already active")]
    AlreadyRecording,
    #[error("voice recording is not active")]
    NotRecording,
    #[error("microphone capture failed: {0}")]
    Capture(String),
    /// Windows refused the microphone because another app took it in
    /// exclusive mode; names the apps using it when they can be told.
    #[error("the microphone is held in exclusive mode by another app{}", named(.0))]
    MicrophoneExclusive(Vec<String>),
    #[error("voice recording failed: {0}")]
    Recording(String),
    #[error("voice recording task failed: {0}")]
    Task(String),
    #[error("unknown voice recording")]
    UnknownRecording,
    #[error("dictation indicator failed: {0}")]
    Hud(String),
    #[error(transparent)]
    Tauri(#[from] tauri::Error),
}

fn named(apps: &[String]) -> String {
    if apps.is_empty() {
        String::new()
    } else {
        format!(": {}", apps.join(", "))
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
