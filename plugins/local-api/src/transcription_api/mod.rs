//! The local transcription API: an OpenAI-compatible HTTP server on
//! 127.0.0.1 that transcribes other apps' audio with the on-device model
//! Librelog is set up with. This module owns the network side (the guards,
//! the multipart upload, the queue and the response formats); the desktop
//! app transcribes and processes each job the way dictation does, through
//! [`bridge::Bridge`].

pub(crate) mod bridge;
pub(crate) mod commands;
mod format;
mod http;
mod request;
mod server;
pub(crate) mod token;

use serde::{Deserialize, Serialize};

pub(crate) use server::TranscriptionApi;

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
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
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
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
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
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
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
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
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

/// Settings another process (the CLI) changed in the database: the app reads
/// them again.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptionApiSettingsChanged {
    pub keys: Vec<String>,
}
