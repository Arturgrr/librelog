#[cfg(feature = "gguf")]
pub mod internal;
pub mod supervisor;

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, specta::Type,
)]
pub enum ServerType {
    #[serde(rename = "internal")]
    Internal,
    /// Beside it, a model of its own that only dictation transcribes with.
    #[serde(rename = "dictation")]
    Dictation,
    /// Beside it, a model of its own that only Annotate transcribes with.
    #[serde(rename = "annotate")]
    Annotate,
}

impl ServerType {
    pub const ALL: [Self; 3] = [Self::Internal, Self::Dictation, Self::Annotate];

    pub fn actor_name(self) -> &'static str {
        match self {
            Self::Internal => "internal_stt",
            Self::Dictation => "dictation_stt",
            Self::Annotate => "annotate_stt",
        }
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, specta::Type,
)]
#[serde(rename_all = "lowercase")]
pub enum ServerStatus {
    Unreachable,
    Loading,
    Ready,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct ServerInfo {
    pub url: Option<String>,
    pub status: ServerStatus,
    pub model: Option<crate::LocalModel>,
    pub custom_model_path: Option<String>,
}
