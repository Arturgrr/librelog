use serde::{Deserialize, Serialize};

/// What sets an automation off, beside a schedule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum AutomationTrigger {
    NoteEnhanced,
    MeetingCompleted,
    SpeakersNamed,
    /// The note got a tag.
    Tagged,
}

impl AutomationTrigger {
    /// Workflows it sets off run once for each note, for good.
    pub(crate) fn once_per_note(self) -> bool {
        matches!(self, Self::SpeakersNamed | Self::Tagged)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ScheduleFrequency {
    Daily,
    Weekly,
}

/// Every day, or one day a week, at a local time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowSchedule {
    pub frequency: ScheduleFrequency,
    /// 0 is Sunday; read only when weekly.
    pub weekday: u32,
    /// "HH:MM", 24-hour, local time.
    pub time: String,
}

/// An enabled workflow that what is running now may be for, as its settings say.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AutomationPlan {
    pub id: String,
    /// It runs only for some types of note, or for a tag.
    pub conditional: bool,
    pub schedule: WorkflowSchedule,
    /// The steps that may run for its trigger, in order.
    pub steps: Vec<AutomationStep>,
    pub last_run_at: Option<String>,
    /// It already ran for the note in question.
    pub processed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AutomationStep {
    pub id: String,
    /// It writes the note outside the app, which a sensitive one never leaves. The steps after
    /// a failed export don't run.
    pub exports: bool,
}

/// One of the updates that run on their own while they are turned on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AutomaticUpdate {
    pub enabled: bool,
    /// Empty when it never ran.
    pub updated_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum AutomationRunStatus {
    Success,
    Error,
}

/// How a workflow's last run went, as its settings store it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct AutomationRunRecord {
    pub at: String,
    pub status: AutomationRunStatus,
    pub detail: String,
}

/// What happened, and how the effects went; `run` names the run an answer is for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum AutomationEvent {
    Triggered {
        trigger: AutomationTrigger,
        session: String,
    },
    /// Time to look for scheduled runs.
    Tick,
    /// An AI model is selected, or none.
    ModelReady {
        ready: bool,
    },
    StarterExported {
        run: u32,
    },
    WorkflowsRead {
        run: u32,
        workflows: Vec<AutomationPlan>,
    },
    NoteChecked {
        run: u32,
        matches: bool,
    },
    RanChecked {
        run: u32,
        ran: bool,
    },
    SensitiveChecked {
        run: u32,
        sensitive: bool,
    },
    /// `detail` says what the step did, in the person's language.
    StepRan {
        run: u32,
        detail: String,
    },
    MarkedProcessed {
        run: u32,
    },
    RunSaved {
        run: u32,
    },
    ScheduleRead {
        run: u32,
        workflows: Vec<AutomationPlan>,
        profile: AutomaticUpdate,
        knowledge: AutomaticUpdate,
    },
    Updated {
        run: u32,
    },
    Failed {
        run: u32,
        message: String,
    },
}

/// What the executor carries out. Each answers with the event named, or `failed`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum AutomationEffect {
    /// The Markdown export starter, when it is on: `starterExported`.
    ExportStarter { run: u32, session: String },
    /// The enabled workflows `trigger` sets off that have a step to run: `workflowsRead`.
    ReadWorkflows {
        run: u32,
        trigger: AutomationTrigger,
        session: String,
    },
    /// Whether the note has the type and the tag `workflow` runs for: `noteChecked`.
    CheckNote {
        run: u32,
        session: String,
        workflow: String,
    },
    /// Whether `workflow` ever ran for this note: `ranChecked`.
    CheckRan {
        run: u32,
        session: String,
        workflow: String,
    },
    /// `sensitiveChecked`.
    CheckSensitive { run: u32, session: String },
    /// `stepRan`.
    RunStep {
        run: u32,
        session: String,
        workflow: String,
        step: String,
    },
    /// The workflow has run for this note, for good with `forever`: `markedProcessed`.
    MarkProcessed {
        run: u32,
        session: String,
        workflow: String,
        forever: bool,
    },
    /// `runSaved`.
    SaveRun {
        run: u32,
        workflow: String,
        record: AutomationRunRecord,
    },
    /// The scheduled workflows that are ready, and the automatic updates: `scheduleRead`.
    ReadSchedule { run: u32 },
    /// Write a digest of the meetings before `at`: `stepRan`.
    RunDigest {
        run: u32,
        workflow: String,
        step: String,
        at: String,
    },
    /// `updated`.
    UpdateProfile { run: u32, at: String },
    /// `updated`.
    UpdateKnowledge { run: u32, at: String },
}
