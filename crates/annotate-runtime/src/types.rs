use std::fmt;

/// Names one effect, for its answer.
pub type Step = u32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Starting,
    Recording,
    /// Being stopped, or a video being read.
    Finishing,
    Transcribing,
}

/// Where the engine says its session is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnginePhase {
    Idle,
    Starting,
    Recording,
    Finishing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineStatus {
    pub phase: EnginePhase,
    /// The recording that waits to be finalized.
    pub stopped: Option<Stopped>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stopped {
    pub id: String,
    /// None when the microphone failed.
    pub audio_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finalized {
    pub id: String,
    pub summary: String,
    pub contact_sheet: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Word {
    pub start_ms: u32,
    pub end_ms: u32,
    pub text: String,
}

/// The narration's words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transcript {
    pub provider: Option<String>,
    pub model: Option<String>,
    pub text: String,
    pub words: Vec<Word>,
}

impl Transcript {
    /// None when nothing was said.
    pub fn new(
        provider: Option<String>,
        model: Option<String>,
        mut words: Vec<Word>,
    ) -> Option<Self> {
        words.sort_by_key(|word| word.start_ms);
        let joined: String = words.iter().map(|word| word.text.as_str()).collect();
        let text = joined.split_whitespace().collect::<Vec<_>>().join(" ");
        (!text.is_empty()).then_some(Self {
            provider,
            model,
            text,
            words,
        })
    }
}

/// A ready video, read as a stopped recording.
#[derive(Debug, Clone, PartialEq)]
pub struct Video {
    pub path: String,
    pub clicks: Vec<VideoClick>,
}

/// Where it was, from 0 to 1 from the picture's top-left corner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VideoClick {
    pub t_ms: u32,
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenAccess {
    Granted,
    Denied,
    NotDetermined,
    /// Granted, but only a relaunch lets this process record.
    NeedsRestart,
}

impl ScreenAccess {
    /// From the engine's word for it.
    pub fn of(word: &str) -> Self {
        match word {
            "granted" => Self::Granted,
            "not_determined" => Self::NotDetermined,
            "needs_restart" => Self::NeedsRestart,
            _ => Self::Denied,
        }
    }
}

/// Why a step did not give its result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// The person discarded it.
    Cancelled,
    NotRecording,
    /// The narration has no speech.
    NoSpeech,
    /// The local model transcribes another recording, such as a meeting's.
    TranscriptionBusy,
    Error(String),
}

const CANCELLED: &str = "The annotation was cancelled.";
const NOT_RECORDING: &str = "No annotation is recording.";
const NO_SPEECH: &str = "No speech was detected in the audio.";
const TRANSCRIPTION_BUSY: &str =
    "Local transcription is busy with another recording. Try again when it finishes.";

impl Failure {
    /// From what the engine or the transcription says.
    pub fn of(message: &str) -> Self {
        match message {
            CANCELLED => Self::Cancelled,
            NOT_RECORDING => Self::NotRecording,
            NO_SPEECH => Self::NoSpeech,
            _ if message.contains(TRANSCRIPTION_BUSY) => Self::TranscriptionBusy,
            _ => Self::Error(message.to_owned()),
        }
    }
}

/// As the engine and the transcription say it, in English.
impl fmt::Display for Failure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Cancelled => CANCELLED,
            Self::NotRecording => NOT_RECORDING,
            Self::NoSpeech => NO_SPEECH,
            Self::TranscriptionBusy => TRANSCRIPTION_BUSY,
            Self::Error(message) => message,
        })
    }
}

/// What the settings and the computer say. Until told, agents' requests are refused.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Options {
    /// Annotate can run in this build, on this computer.
    pub available: bool,
    pub enabled: bool,
    pub privacy_mode: bool,
    /// An area or a window is picked before it records.
    pub picks_first: bool,
}

/// An agent asking the person to record something for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub id: String,
    pub message: String,
    /// The agent's name for itself.
    pub from: Option<String>,
}

/// Where a request stands, for the agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RequestState {
    Recording,
    Preparing,
    Done { annotation: String },
    Declined,
    Expired,
    Failed { reason: Refusal },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    Unavailable,
    TurnedOff,
    PrivacyMode,
    RecordingAnother,
    ApiTurnedOff,
    Failed(Failure),
}

/// What the person is told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    ScreenRecordingDenied,
    NeedsRestart,
    /// The screen records without narration.
    MicrophoneDenied,
    /// The narration's microphone stopped or did not open; the screen still records.
    NarrationLost,
    NarrationBack,
    TranscriptionFailed(Failure),
    /// The narration waits for another recording's local transcription.
    TranscriptionWaiting,
    NothingToPaste,
    /// A video can't be read while an annotation is under way.
    Busy,
    /// Pasting waited for the annotation being prepared and gave up.
    StillPreparing,
    PrivacyMode,
    Failed(Failure),
}

/// What the person asked for, what the recording did, and how the effects went.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Sent first, and whenever one changes.
    Options(Options),
    /// The shortcut, or a request's button.
    Start,
    Stop,
    /// An agent or a device key: stops what records, else starts.
    Toggle,
    /// The shortcut held, or let go; Escape is `false` too.
    Ink(bool),
    Pen,
    ImportVideo(Video),
    PasteLast,
    /// Finds out where the engine is, such as once its events are heard.
    Recover,

    /// The capsule, the time limit or a failed stream ended the recording.
    Ended(Stopped),
    /// The capsule discarded it.
    Discarded,
    Narration {
        heard: bool,
    },
    /// Ending the recording failed.
    Failed(Failure),

    Asked(Request),
    /// The request's own button or notification was dismissed.
    Declined {
        request: String,
    },
    /// Nobody hears agents any more.
    ApiTurnedOff,

    ScreenRecording {
        step: Step,
        access: ScreenAccess,
    },
    Microphone {
        step: Step,
        allowed: bool,
    },
    Started {
        step: Step,
        /// The narration's microphone opened.
        narration: bool,
    },
    Stopped {
        step: Step,
        stopped: Stopped,
    },
    Transcribed {
        step: Step,
        /// None when nothing was heard.
        transcript: Option<Transcript>,
    },
    Finalized {
        step: Step,
        finalized: Finalized,
    },
    Copied {
        step: Step,
    },
    Status {
        step: Step,
        status: EngineStatus,
    },
    Latest {
        step: Step,
        finalized: Option<Finalized>,
    },
    Inserted {
        step: Step,
    },
    Waited {
        step: Step,
    },
    /// Any step can end here instead.
    StepFailed {
        step: Step,
        failure: Failure,
    },
}

/// What the executor carries out, in order. One with a `step` is answered with the event named,
/// or with [`Event::StepFailed`]; the others are done once carried out.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    Phase(Phase),
    /// [`Event::ScreenRecording`]; granted where there is nothing to allow.
    ProbeScreenRecording {
        step: Step,
    },
    /// Shows the system's prompt, then probes again: [`Event::ScreenRecording`].
    RequestScreenRecording {
        step: Step,
    },
    /// [`Event::Microphone`].
    CheckMicrophone {
        step: Step,
    },
    /// Without `narrate` the microphone stays closed: [`Event::Started`].
    Start {
        step: Step,
        narrate: bool,
    },
    /// Discards what the engine does, such as a selector that is up.
    Cancel,
    /// [`Event::Stopped`].
    Stop {
        step: Step,
    },
    /// [`Event::Stopped`].
    ImportVideo {
        step: Step,
        video: Video,
    },
    /// [`Event::Transcribed`].
    Transcribe {
        step: Step,
        audio_path: String,
    },
    /// [`Event::Finalized`].
    Finalize {
        step: Step,
        id: String,
        transcript: Option<Transcript>,
    },
    /// Leaves it on the clipboard: [`Event::Copied`].
    Copy {
        step: Step,
        text: String,
    },
    /// [`Event::Status`].
    Status {
        step: Step,
    },
    /// The newest annotation: [`Event::Latest`].
    Latest {
        step: Step,
    },
    /// Types into the app in front: [`Event::Inserted`].
    Insert {
        step: Step,
        text: String,
    },
    /// [`Event::Waited`], after `ms`.
    Wait {
        step: Step,
        ms: u64,
    },
    /// Tells the shortcut whether something records.
    SetRecording(bool),
    /// Loads the local model that transcribes and keeps it, without waiting for it.
    HoldModel,
    ReleaseModel,
    SetInk(bool),
    TogglePen,
    /// Its summary is on the clipboard.
    Ready {
        finalized: Finalized,
        /// An agent asked for it and gets it, so no place to paste it is suggested.
        asked: bool,
    },
    /// It went into the app in front, which still is.
    Pasted(Finalized),
    ShowRequest(Request),
    HideRequest {
        request: String,
    },
    Report {
        request: String,
        state: RequestState,
    },
    Notify(Notice),
}

/// Numbers the steps.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Steps(Step);

impl Steps {
    pub(crate) fn next(&mut self) -> Step {
        self.0 = self.0.wrapping_add(1);
        self.0
    }
}
