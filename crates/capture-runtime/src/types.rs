use std::fmt;

use anlg_capture_core::Kind;

use crate::request::{Recording, Screenshot, Settings};

/// Names one effect, for its answer.
pub type Step = u32;

/// Also where the engine says it stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Idle,
    /// A selector, or a recording's countdown, is up.
    Selecting,
    Recording,
    Finishing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Area,
    Window,
    Fullscreen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Output {
    Mp4,
    Gif,
}

/// What a shortcut is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Screenshot(Mode),
    Record(Output),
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

/// The switches of the selector's bar as the person left them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BarOptions {
    pub microphone: bool,
    pub system_audio: bool,
    pub camera: bool,
    pub countdown_s: u32,
}

/// How a recording's selector ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opened {
    /// It records; without a bar there are no options.
    Recording(Option<BarOptions>),
    Cancelled,
    /// The bar chose a screenshot.
    Switched,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Captured {
    pub id: String,
    pub kind: Kind,
    pub path: String,
    /// It is in the library, not in a folder of the person's.
    pub in_library: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// A selector or a recording is already up.
    Busy,
    NotRecording,
    Error(String),
}

const BUSY: &str = "A capture is already running.";
const NOT_RECORDING: &str = "No recording is running.";

impl Failure {
    /// From what the engine says.
    pub fn of(message: &str) -> Self {
        match message {
            BUSY => Self::Busy,
            NOT_RECORDING => Self::NotRecording,
            _ => Self::Error(message.to_owned()),
        }
    }
}

/// As the engine says it, in English.
impl fmt::Display for Failure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Busy => BUSY,
            Self::NotRecording => NOT_RECORDING,
            Self::Error(message) => message,
        })
    }
}

/// What the person is told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    ScreenRecordingDenied,
    NeedsRestart,
    MicrophoneDenied,
    /// It is on the clipboard, and in the library only.
    CopiedToClipboard,
    /// `copied`: also on the clipboard.
    ScreenshotSaved {
        path: String,
        copied: bool,
    },
    /// A movie or a GIF.
    RecordingSaved {
        path: String,
        copied: bool,
    },
    Failed(Failure),
}

/// What the person asked for, what the engine did, and how the effects went.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Sent first, and whenever one changes.
    Settings(Settings),
    Shortcut(Action),
    /// Finds out where the engine is, such as once its events are heard.
    Recover,

    /// A capture is where it goes. `in_front`: a window of Librelog is.
    Captured {
        captured: Captured,
        in_front: bool,
    },
    RecordingStarted,
    /// It ended by itself or through its capsule, whose discard leaves nothing to finish.
    RecordingEnded {
        discarded: bool,
    },
    /// Something after the capture failed, or [`Effect::CancelRecording`] did.
    Failed(Failure),
    CardEdit {
        id: String,
    },
    CardOpen {
        id: String,
    },
    /// [`Effect::OpenEditor`] or [`Effect::OpenCapture`] failed.
    OpenFailed(Failure),

    ScreenRecording {
        step: Step,
        access: ScreenAccess,
    },
    Microphone {
        step: Step,
        allowed: bool,
    },
    /// It was taken or cancelled, or the bar chose to record `switched` instead.
    Screenshot {
        step: Step,
        switched: Option<Output>,
    },
    Opened {
        step: Step,
        opened: Opened,
    },
    Stopped {
        step: Step,
    },
    Status {
        step: Step,
        phase: Phase,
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
    /// [`Event::ScreenRecording`]; granted on Linux, whose desktop asks on every capture.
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
    /// [`Event::Screenshot`].
    Screenshot {
        step: Step,
        request: Screenshot,
    },
    /// [`Event::Opened`].
    Record {
        step: Step,
        request: Recording,
    },
    /// [`Event::Stopped`], once it is finished.
    Stop {
        step: Step,
    },
    /// Takes the recording's selector or countdown down.
    CancelRecording,
    /// [`Event::Status`].
    Status {
        step: Step,
    },
    /// Keeps the bar's switches in the settings.
    SaveOptions(BarOptions),
    OpenEditor {
        id: String,
    },
    /// Opens the capture's file, when it is still listed.
    OpenCapture {
        id: String,
    },
    Notify(Notice),
}
