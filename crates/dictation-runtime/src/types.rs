use anlg_dictation_core::StopPhrase;
use serde::{Deserialize, Serialize};

/// What a dictation shortcut is for: the dictation shortcuts themselves, or one of the extra
/// ones, which dictate as heard, always with AI cleanup, or into a new note.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum DictationKind {
    #[default]
    Dictation,
    Raw,
    Cleanup,
    Memo,
}

/// An app dictated into.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DictationTarget {
    pub name: String,
    pub id: Option<String>,
}

/// One request to dictate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Press {
    /// Names the capture and then the dictation it becomes; the executor makes it unique.
    pub id: String,
    /// When it was asked for, as the history stores it.
    pub created_at: String,
    pub kind: DictationKind,
    /// It records until the next press, so its stop phrase or a silence may end it.
    pub hands_free: bool,
    /// A shortcut asked for it, not the CLI or the wake word.
    pub by_shortcut: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum DictationControlCommand {
    Start,
    Stop,
    Toggle,
    Cancel,
}

/// A transcript and what made it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DictationTranscript {
    pub text: String,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub language: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DictationRecording {
    pub file_path: String,
    pub duration_ms: u32,
    /// The live preview's final transcript, when it has one.
    pub transcript: Option<DictationTranscript>,
    /// It holds nothing worth transcribing.
    pub silent: bool,
}

/// How a step that did not give its result ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum StepFailure {
    /// Nothing worth typing was heard, so the dictation ends quietly.
    NothingHeard,
    Error {
        message: String,
    },
}

/// What the person asked for, and how the effects went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum DictationEvent {
    /// The shortcut's mode has already decided this press starts a capture.
    Press {
        press: Press,
    },
    /// What the CLI, the tray and the wake word ask for; answered with [`Effect::Answer`].
    Control {
        command: DictationControlCommand,
        /// What a start, or a toggle that starts, begins.
        press: Press,
    },
    Release,
    /// A double tap locked the capture: it records hands-free from now on.
    HandsFree,
    /// The stop phrase was heard, or a long silence without one. Only a hands-free capture
    /// ends by it.
    EndHeard {
        capture: String,
        phrase: Option<StopPhrase>,
    },
    CancelCapture,
    /// The cancel shortcut: cancels the capture in progress, or without one the last accepted
    /// dictation whose text is not on its way in yet. Each press cancels one.
    CancelLast,
    /// Cancels `capture` if it is still in progress, never the dictation it became.
    Abandon {
        capture: String,
    },
    /// Cancels the capture in progress and every accepted dictation.
    CancelAll,
    /// Nothing may be inserted, such as while Settings records a shortcut.
    InsertionsPaused {
        paused: bool,
    },
    /// The microphone is open.
    Started {
        capture: String,
    },
    StartFailed {
        capture: String,
        message: String,
    },
    /// The app in front as `capture` was asked for, none when it can't be told.
    Targeted {
        capture: String,
        app: Option<DictationTarget>,
    },
    /// The recorder let go of a cancelled capture.
    CaptureCancelled {
        capture: String,
    },
    Recorded {
        job: String,
        recording: DictationRecording,
    },
    Transcribed {
        job: String,
        transcript: DictationTranscript,
        ms: Option<u32>,
    },
    Refined {
        job: String,
        text: String,
        /// It rewrites the selection the dictation started over.
        edit: bool,
        ms: Option<u32>,
    },
    Inserted {
        job: String,
        /// What was typed, when that differs from the text asked for.
        text: Option<String>,
    },
    /// The step under way for `job` failed: stopping, transcribing, refining or inserting.
    StepFailed {
        job: String,
        failure: StepFailure,
    },
    /// The dictation is in the history, which may have taken its recording.
    #[serde(rename_all = "camelCase")]
    Finished {
        job: String,
        claimed_audio: bool,
    },
    Discarded {
        job: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum DictationPhase {
    Idle,
    Starting,
    Recording,
    Transcribing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum DictationOutcome {
    Completed,
    Failed,
    Cancelled,
}

/// The step a failed dictation stopped at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum DictationStep {
    Start,
    Transcribe,
    Refine,
    Insert,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DictationFailure {
    pub step: DictationStep,
    /// The capture or dictation that failed.
    pub id: String,
    pub message: String,
}

/// All a front end needs to show what dictation is doing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DictationStatus {
    /// The capture's phase while one is in progress, else `transcribing` while dictations wait.
    pub phase: DictationPhase,
    /// The capture that is starting or recording.
    pub capture: Option<String>,
    /// A shortcut, not the CLI, asked for the last capture.
    pub by_shortcut: bool,
    /// Accepted dictations not yet finished, in order.
    pub jobs: Vec<String>,
    /// How the last capture or dictation to end went.
    pub outcome: DictationOutcome,
    /// Why the outcome is `failed`, when a step failed.
    pub failure: Option<DictationFailure>,
}

/// Why a finished dictation has no text in an app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum DictationJobError {
    Cancelled,
    Failed { message: String },
}

/// A dictation that ended, as the history keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FinishedDictation {
    pub id: String,
    pub created_at: String,
    pub duration_ms: u32,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub language: Option<String>,
    pub raw_text: String,
    pub final_text: String,
    pub inserted: bool,
    pub cancelled: bool,
    /// It was cancelled after it was recorded, with the cancel shortcut: its audio stays in the
    /// history, so it can still be transcribed.
    pub keep_audio: bool,
    pub audio_path: Option<String>,
    pub error: Option<DictationJobError>,
    pub raw: bool,
    pub transcribe_ms: Option<u32>,
    pub refine_ms: Option<u32>,
}

/// What the executor carries out, in order. Each effect that names a step answers with that
/// step's event; the others are done once carried out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum DictationEffect {
    /// Something changed; the same status may come twice in a row.
    Status { status: DictationStatus },
    /// Open the microphone: `started` or `startFailed`.
    Start { press: Press },
    /// The start under way is no longer wanted, and should fail as soon as it can.
    AbortStart { capture: String },
    /// Throw the recording away: `captureCancelled`.
    CancelRecording { capture: String },
    /// The capture is a dictation now. End its recording: `recorded` or `stepFailed`.
    Stop {
        job: String,
        /// What ended it by voice, to leave off its text.
        phrase: Option<StopPhrase>,
    },
    /// The capture ended without becoming a dictation.
    CaptureDropped { capture: String },
    /// Too many dictations wait, so the capture never started.
    TooManyPending,
    /// Show what `id` failed with.
    ReportError { id: String, message: String },
    /// Whether an accepted dictation can still be cancelled, so the cancel shortcut is taken for
    /// it; told whenever it changes.
    Processing { cancellable: bool },
    /// Stop the step under way, which still answers.
    AbortJob { job: String },
    /// `transcribed` or `stepFailed`.
    Transcribe {
        job: String,
        recording: DictationRecording,
    },
    /// Spoken commands, cleanup or a voice edit, or with `raw` only the phrase that ended it
    /// left out: `refined` or `stepFailed`.
    Refine {
        job: String,
        text: String,
        raw: bool,
    },
    /// `inserted` or `stepFailed`.
    Insert {
        job: String,
        text: String,
        edit: bool,
    },
    /// Keep it in the history: `finished`.
    Finish { dictation: FinishedDictation },
    /// Remove its recording: `discarded`.
    #[serde(rename_all = "camelCase")]
    Discard { job: String, file_path: String },
    /// Whether the command changed anything; `press` is the one it came with.
    Answer { press: String, changed: bool },
}

/// A capture or dictation whose executor went away, such as with a window that reloaded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct OrphanedDictation {
    pub id: String,
    pub created_at: String,
    /// Its recording; none while it still records.
    pub recording: Option<DictationRecording>,
    /// `app` was read; until then it may be one the person keeps out of the history.
    pub targeted: bool,
    pub app: Option<DictationTarget>,
}

/// What a new executor starts from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DictationAttached {
    /// Names this executor in everything it sends.
    pub executor: u32,
    /// What the last executor left under way, the capture in progress last.
    pub orphans: Vec<OrphanedDictation>,
    /// The recorder's name for the last executor, when its capture may still record.
    pub recording_owner: Option<String>,
}

/// What dictation is doing, for any window. A higher `revision` is newer, so a window that asks
/// for the snapshot while an event is on its way keeps the newer of the two.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DictationSnapshot {
    pub revision: u32,
    pub status: DictationStatus,
}
