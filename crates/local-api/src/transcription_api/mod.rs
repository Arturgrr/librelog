//! The local transcription API: an OpenAI-compatible HTTP server on
//! 127.0.0.1 that transcribes other apps' audio with the on-device model
//! Librelog is set up with. This module owns the network side (the guards,
//! the multipart upload, the queue and the response formats); the desktop
//! app transcribes and processes each job the way dictation does, through
//! [`bridge::Bridge`].

pub mod bridge;
pub mod clips;
mod format;
mod http;
mod request;
mod server;
pub mod token;

use serde::{Deserialize, Serialize};

pub use server::TranscriptionApi;

/// The version of the request and response contract, reported by
/// `GET /v1/health`.
pub const API_VERSION: u32 = 1;

/// How the desktop app starts the server; it reads these from its settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptionApiConfig {
    pub port: u16,
    pub max_upload_mb: u32,
    /// Web origins allowed to call the API from a browser; empty refuses
    /// every request that carries an `Origin` header.
    pub allowed_origins: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptionApiStatus {
    pub running: bool,
    pub url: Option<String>,
    /// Why the server could not start, such as a port another app uses.
    pub error: Option<String>,
}

/// What a job's text goes through after transcription, chosen per request
/// with `librelog_processing`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum TranscriptionApiProcessing {
    /// The words as the model heard them.
    #[default]
    None,
    /// Dictation's rules: spoken commands, replacements, Dictionary
    /// spellings and the dictation style, with no AI model.
    Rules,
    /// The rules and the dictation's AI cleanup, with its model, instructions
    /// and deadline.
    Cleanup,
}

/// A transcription the desktop app is asked to run.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[cfg_attr(feature = "tauri-event", derive(tauri_specta::Event))]
#[serde(rename_all = "camelCase")]
pub struct TranscriptionApiJob {
    pub id: String,
    pub file_path: String,
    /// The language the caller asked for; `None` uses the app's languages.
    pub language: Option<String>,
    pub processing: TranscriptionApiProcessing,
    /// Text to process instead of a file to transcribe; `file_path` is empty.
    #[serde(default)]
    pub text: Option<String>,
}

/// The caller went away or the job ran out of time: the app stops it.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[cfg_attr(feature = "tauri-event", derive(tauri_specta::Event))]
#[serde(rename_all = "camelCase")]
pub struct TranscriptionApiJobCancelled {
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptionApiWord {
    pub text: String,
    pub start_ms: f64,
    pub end_ms: f64,
}

/// What the desktop app answers a job with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum TranscriptionApiJobOutcome {
    #[serde(rename_all = "camelCase")]
    Done {
        /// The text after the requested processing.
        text: String,
        /// The words as heard, joined.
        raw_text: String,
        words: Vec<TranscriptionApiWord>,
        language: Option<String>,
        model: String,
        /// How processing ended (`raw`, `cleaned` and the like), and why the
        /// raw text was kept when it was; `None` without processing.
        processing_outcome: Option<String>,
        processing_reason: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Failed { code: String, message: String },
}

/// The model the API transcribes with, which the desktop app reports as the
/// person changes it; `None` while no on-device model is selected.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptionApiModel {
    pub id: String,
    pub provider: String,
    pub ready: bool,
}

/// What `librelog dictation` asks the running app's dictation to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum DictationControlAction {
    Status,
    Start,
    Stop,
    Toggle,
    Cancel,
}

/// A dictation command the desktop app is asked to carry out, as the
/// dictation shortcut would.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[cfg_attr(feature = "tauri-event", derive(tauri_specta::Event))]
#[serde(rename_all = "camelCase")]
pub struct DictationControlRequest {
    pub id: String,
    pub action: DictationControlAction,
    /// The dictation it starts answers with its text instead of typing it.
    pub print: bool,
    /// The microphone a start records from for that dictation only, by name.
    #[serde(default)]
    pub microphone: Option<String>,
}

/// The caller of a printing dictation went away: the app stops waiting to
/// answer it and cancels the recording if it is still in progress.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[cfg_attr(feature = "tauri-event", derive(tauri_specta::Event))]
#[serde(rename_all = "camelCase")]
pub struct DictationControlAbandoned {
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DictationControlState {
    /// Dictation is turned on in Settings.
    pub enabled: bool,
    /// Its shortcuts are registered and it can start.
    pub ready: bool,
    /// `idle`, `starting`, `recording` or `transcribing`.
    pub phase: String,
    pub capturing: bool,
    /// Recorded dictations still being transcribed or typed.
    pub pending: u32,
    pub error: Option<String>,
}

/// What the desktop app answers a dictation command with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum DictationControlOutcome {
    /// `changed` is false when the command left dictation as it was, such as
    /// a stop while nothing records.
    #[serde(rename_all = "camelCase")]
    Done {
        state: DictationControlState,
        changed: bool,
    },
    /// A printing dictation finished: its text, processed as it would have
    /// been typed, and the words as heard.
    #[serde(rename_all = "camelCase")]
    Printed {
        state: DictationControlState,
        text: String,
        raw_text: String,
    },
    #[serde(rename_all = "camelCase")]
    Failed { code: String, message: String },
}

/// What agents, scripts and device keys ask the running app to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum AppControlAction {
    MeetingStart,
    MeetingStop,
    MeetingToggle,
    MeetingPause,
    MeetingResume,
    MeetingTogglePause,
    MeetingToggleMute,
    /// Leaves the person's own microphone out of the recording.
    MeetingMute,
    MeetingUnmute,
    /// Brings the main window forward.
    Show,
    /// Opens a new note.
    NewNote,
    /// Starts or ends an annotation, as its shortcut does.
    Annotate,
}

/// Something the desktop app is asked to do, as its own button would.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[cfg_attr(feature = "tauri-event", derive(tauri_specta::Event))]
#[serde(rename_all = "camelCase")]
pub struct AppControlRequest {
    pub id: String,
    pub action: AppControlAction,
    /// The note a started recording goes to; a new one when `None`.
    #[serde(default)]
    pub session_id: Option<String>,
    /// Who asks, such as an agent's name, for the app to tell the person.
    #[serde(default)]
    pub from: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum AppControlOutcome {
    /// `changed` is false when there was nothing to do, such as a stop while
    /// nothing records.
    #[serde(rename_all = "camelCase")]
    Done {
        changed: bool,
        session_id: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Failed { code: String, message: String },
}

/// Settings another process (the CLI) changed in the database: the app reads
/// them again.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[cfg_attr(feature = "tauri-event", derive(tauri_specta::Event))]
#[serde(rename_all = "camelCase")]
pub struct TranscriptionApiSettingsChanged {
    pub keys: Vec<String>,
}

/// An agent asks the person to show something with Annotate. Nothing records
/// until the person starts it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[cfg_attr(feature = "tauri-event", derive(tauri_specta::Event))]
#[serde(rename_all = "camelCase")]
pub struct AnnotationRequest {
    pub id: String,
    /// What the agent wants to be shown, in its words.
    pub message: String,
    /// The agent's name for itself, unverified.
    pub from: Option<String>,
}

/// Where a request stands; the desktop app reports it with
/// `set_annotation_request` as it changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum AnnotationRequestState {
    /// The person was asked and hasn't started.
    Asked,
    Recording,
    /// Stopped: being transcribed and written.
    Preparing,
    Done {
        annotation_id: String,
    },
    Declined,
    /// Nobody answered for a long while.
    Expired,
    /// A newer request took its place.
    Replaced,
    Failed {
        message: String,
    },
}

impl AnnotationRequestState {
    pub fn over(&self) -> bool {
        !matches!(self, Self::Asked | Self::Recording | Self::Preparing)
    }
}

/// What the meeting recorder is doing, as `GET /v1/meeting/status` reports
/// it. The desktop app sends it with `set_meeting_status` as it changes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct MeetingStatus {
    pub phase: MeetingPhase,
    /// The session being recorded, or the last one while it is finalized.
    pub session_id: Option<String>,
    /// When the recording started, as RFC 3339.
    pub started_at: Option<String>,
    /// Seconds recorded so far, leaving out paused time.
    pub seconds: u32,
    pub paused: bool,
    pub muted: bool,
    /// Input levels from 0 to 1, refreshed a few times a second.
    pub levels: MeetingLevels,
    /// The full transcription that runs over the recording once it stops,
    /// for the last meeting recorded.
    pub final_transcription: Option<MeetingTranscriptionProgress>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum MeetingPhase {
    #[default]
    Inactive,
    Starting,
    Recording,
    Finalizing,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct MeetingLevels {
    pub mic: f64,
    pub speaker: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct MeetingTranscriptionProgress {
    pub session_id: String,
    pub state: MeetingTranscriptionState,
    /// From 0 to 1.
    pub progress: f64,
    /// What it is doing, such as `transcribing` or `refining_speakers`.
    pub step: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum MeetingTranscriptionState {
    /// Waiting for the recording to finish being saved.
    Pending,
    Running,
    Done,
    Failed,
}
