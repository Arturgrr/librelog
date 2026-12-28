use serde::{Deserialize, Serialize};

/// The model a task is written with, as far as the core needs to know it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AiTaskModel {
    pub provider: String,
    pub id: String,
    /// It may say nothing for minutes: it runs on this device, or sends its whole reply at once.
    pub slow_start: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum AiTaskStatus {
    Idle,
    Generating,
    Success,
    Error,
}

/// The steps of a run, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum AiTaskStep {
    ReadSettings,
    /// Reads the notes and transcript, and fits them to the model.
    Prepare,
    Generate,
    /// Stores the text and starts what follows from it.
    Save,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum AiTaskFailure {
    DatabaseLocked,
    /// The step stopped itself, without the person having asked for it.
    Aborted,
    Other,
}

/// `run` is a number the executor gives each run it asks for, never used before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum AiTaskEvent {
    Start {
        task: String,
        run: u32,
        model: AiTaskModel,
        fallback: Option<AiTaskModel>,
    },
    /// The person stopped it; what was written so far stays on screen.
    Cancel {
        task: String,
    },
    /// Its result no longer counts, so it goes back to how it was before the first run.
    Reset {
        task: String,
    },
    StepDone {
        run: u32,
        step: AiTaskStep,
    },
    StepFailed {
        run: u32,
        step: AiTaskStep,
        failure: AiTaskFailure,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum AiTaskEffect {
    /// What `task` is doing changed. The error of a failed one is what `run` failed with last.
    #[serde(rename_all = "camelCase")]
    Show {
        task: String,
        run: u32,
        status: AiTaskStatus,
        clear_text: bool,
    },
    /// `task` is forgotten to make room for newer ones.
    Forget { task: String },
    /// Carry `step` out once `after_ms` have passed, and answer how it went.
    #[serde(rename_all = "camelCase")]
    Step {
        run: u32,
        step: AiTaskStep,
        after_ms: u32,
    },
    /// Call the model. It failed when it stays silent for longer than `start_timeout_ms` before
    /// its first word, or `idle_timeout_ms` after it.
    #[serde(rename_all = "camelCase")]
    Generate {
        run: u32,
        start_timeout_ms: u32,
        idle_timeout_ms: u32,
    },
    /// From here on `run` writes with its fallback model.
    FallBack { run: u32 },
    /// Nothing more comes for `run`: stop what it was doing and let go of it.
    End { run: u32, completed: bool },
}
