pub mod actors;
mod events;
mod live_diarization;
mod live_transcript;
mod runtime;
mod transcription_health;

pub use events::*;
pub(crate) use live_diarization::{DiarizerThread, Labeled};
pub use live_diarization::{LiveDiarizer, LiveVoices, SharedLiveVoices, SpeakerEmbedder};
pub use live_transcript::*;
pub use runtime::*;
pub use transcription_health::{TranscriptionHealth, TranscriptionHealthEvent};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum State {
    Active,
    Inactive,
    Finalizing,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub state: State,
    pub active_session_id: Option<String>,
    pub finalizing_session_ids: Vec<String>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum TranscriptionMode {
    #[default]
    Live,
    Batch,
}

/// Participant lists are not an upper bound on the voices in a recording.
pub(crate) fn expected_speakers_per_channel(
    _participant_human_ids: &[String],
    _self_human_id: Option<&str>,
) -> Option<u32> {
    None
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "type")]
pub enum DegradedError {
    #[serde(rename = "authentication_failed")]
    AuthenticationFailed { provider: String },
    #[serde(rename = "upstream_unavailable")]
    UpstreamUnavailable { message: String },
    #[serde(rename = "connection_timeout")]
    ConnectionTimeout,
    #[serde(rename = "provider_configuration")]
    ProviderConfiguration { provider: String, message: String },
    #[serde(rename = "stream_error")]
    StreamError { message: String },
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "type")]
pub enum StartSessionError {
    #[serde(rename = "session_already_running")]
    SessionAlreadyRunning,
    #[serde(rename = "failed_to_resolve_sessions_dir")]
    FailedToResolveSessionsDir,
    #[serde(rename = "failed_to_start_session")]
    FailedToStartSession,
}
