use anlg_capture_core::Kind;

use crate::{
    request::Settings,
    types::{
        Action, Captured, Effect, Event, Failure, Mode, Notice, Opened, Output, Phase,
        ScreenAccess, Step,
    },
};

/// Whether to listen to its shortcuts and events: turning it off never strands a recording
/// without the shortcut that stops it.
pub fn runs(enabled: bool, phase: Phase) -> bool {
    enabled || phase != Phase::Idle
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct State {
    settings: Settings,
    stage: Stage,
    /// The answer the stage waits for.
    step: Step,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Stage {
    #[default]
    Idle,
    AskingScreen {
        action: Action,
        asked: bool,
    },
    AskingMicrophone(Output),
    Screenshot,
    /// A recording's selector or countdown is up, until it records.
    Opening {
        records: bool,
    },
    Recording,
    Stopping,
    /// The recording ended by itself and is being finished.
    Finishing,
    /// The engine was asked where it stands.
    Lost(Phase),
}

/// What `event` does to `state`.
pub fn reduce(mut state: State, event: Event) -> (State, Vec<Effect>) {
    let mut effects = Vec::new();
    state.handle(event, &mut effects);
    (state, effects)
}

/// The one state of the app.
#[derive(Debug, Default)]
pub struct Runtime(State);

impl Runtime {
    pub fn dispatch(&mut self, event: Event) -> Vec<Effect> {
        let (state, effects) = reduce(std::mem::take(&mut self.0), event);
        self.0 = state;
        effects
    }

    pub fn state(&self) -> &State {
        &self.0
    }
}

impl State {
    pub fn phase(&self) -> Phase {
        match self.stage {
            Stage::Idle => Phase::Idle,
            Stage::AskingScreen { .. }
            | Stage::AskingMicrophone(_)
            | Stage::Screenshot
            | Stage::Opening { records: false } => Phase::Selecting,
            Stage::Opening { records: true } | Stage::Recording => Phase::Recording,
            Stage::Stopping | Stage::Finishing => Phase::Finishing,
            Stage::Lost(phase) => phase,
        }
    }

    fn handle(&mut self, event: Event, effects: &mut Vec<Effect>) {
        match event {
            Event::Settings(settings) => self.settings = settings,
            Event::Shortcut(action) => self.shortcut(action, effects),
            Event::Recover => self.recover(effects),

            Event::Captured { captured, in_front } => {
                // A command that is under way tells itself that it is done.
                if self.settled() {
                    self.enter(Stage::Idle, effects);
                }
                self.captured(captured, in_front, effects);
            }
            Event::RecordingStarted => {
                if let Stage::Opening { records } = &mut self.stage {
                    if !std::mem::replace(records, true) {
                        effects.push(Effect::Phase(Phase::Recording));
                    }
                } else if self.settled() {
                    self.enter(Stage::Recording, effects);
                }
            }
            Event::RecordingEnded { discarded } => {
                let records = self.settled() || self.stage == Stage::Opening { records: true };
                if discarded && (records || self.stage == Stage::Stopping) {
                    self.enter(Stage::Idle, effects);
                } else if records {
                    self.enter(Stage::Finishing, effects);
                }
            }
            Event::Failed(failure) => {
                self.failed(failure, effects);
                self.recover(effects);
            }
            Event::CardEdit { id } => effects.push(Effect::OpenEditor { id }),
            Event::CardOpen { id } => effects.push(Effect::OpenCapture { id }),
            Event::OpenFailed(failure) => effects.push(Effect::Notify(Notice::Failed(failure))),

            Event::ScreenRecording { step, access } => {
                if let Stage::AskingScreen { action, asked } = self.stage
                    && step == self.step
                {
                    self.screen_recording(access, action, asked, effects);
                }
            }
            Event::Microphone { step, allowed } => {
                if let Stage::AskingMicrophone(output) = self.stage
                    && step == self.step
                {
                    // The bar shows it off, and asks for the permission when it is turned on.
                    if allowed || self.settings.bar {
                        self.open(output, allowed, effects);
                    } else {
                        effects.push(Effect::Notify(Notice::MicrophoneDenied));
                        self.enter(Stage::Idle, effects);
                    }
                }
            }
            Event::Screenshot { step, switched } => {
                if self.stage == Stage::Screenshot && step == self.step {
                    match switched {
                        Some(output) => self.ask(Action::Record(output), effects),
                        None => {
                            self.enter(Stage::Idle, effects);
                        }
                    }
                }
            }
            Event::Opened { step, opened } => {
                if let Opened::Recording(Some(options)) = opened {
                    effects.push(Effect::SaveOptions(options));
                }
                if matches!(self.stage, Stage::Opening { .. }) && step == self.step {
                    match opened {
                        Opened::Recording(_) => {
                            self.enter(Stage::Recording, effects);
                        }
                        Opened::Cancelled => {
                            self.enter(Stage::Idle, effects);
                        }
                        Opened::Switched => self.ask(Action::Screenshot(Mode::Area), effects),
                    }
                }
            }
            Event::Stopped { step } => {
                if self.stage == Stage::Stopping && step == self.step {
                    self.enter(Stage::Idle, effects);
                }
            }
            Event::Status { step, phase } => {
                if matches!(self.stage, Stage::Lost(_)) && step == self.step {
                    let stage = match phase {
                        Phase::Idle => Stage::Idle,
                        Phase::Recording => Stage::Recording,
                        Phase::Finishing => Stage::Finishing,
                        Phase::Selecting => Stage::Lost(phase),
                    };
                    self.enter(stage, effects);
                }
            }
            Event::StepFailed { step, failure } => {
                if step != self.step || self.stage == Stage::Idle {
                    return;
                }
                if matches!(self.stage, Stage::Lost(_)) {
                    self.enter(Stage::Idle, effects);
                    return;
                }
                self.failed(failure, effects);
                self.lost(effects);
            }
        }
    }

    /// Moves on, and names the step the new stage waits for.
    fn enter(&mut self, stage: Stage, effects: &mut Vec<Effect>) -> Step {
        let before = self.phase();
        self.stage = stage;
        self.step = self.step.wrapping_add(1);
        let phase = self.phase();
        if phase != before {
            effects.push(Effect::Phase(phase));
        }
        self.step
    }

    /// No command is under way that will tell how it went.
    fn settled(&self) -> bool {
        matches!(
            self.stage,
            Stage::Idle | Stage::Recording | Stage::Finishing | Stage::Lost(_)
        )
    }

    fn failed(&self, failure: Failure, effects: &mut Vec<Effect>) {
        if !matches!(failure, Failure::Busy | Failure::NotRecording) {
            effects.push(Effect::Notify(Notice::Failed(failure)));
        }
    }

    fn recover(&mut self, effects: &mut Vec<Effect>) {
        if self.settled() {
            self.lost(effects);
        }
    }

    fn lost(&mut self, effects: &mut Vec<Effect>) {
        let step = self.enter(Stage::Lost(self.phase()), effects);
        effects.push(Effect::Status { step });
    }

    fn shortcut(&mut self, action: Action, effects: &mut Vec<Effect>) {
        match (action, self.phase()) {
            (_, Phase::Idle) => self.ask(action, effects),
            (Action::Record(_), Phase::Recording) => {
                let step = self.enter(Stage::Stopping, effects);
                effects.push(Effect::Stop { step });
            }
            // Pressed again over its own selector or countdown: never mind.
            (Action::Record(_), Phase::Selecting)
                if matches!(self.stage, Stage::Opening { .. }) =>
            {
                effects.push(Effect::CancelRecording);
            }
            _ => {}
        }
    }

    fn ask(&mut self, action: Action, effects: &mut Vec<Effect>) {
        let asking = Stage::AskingScreen {
            action,
            asked: false,
        };
        let step = self.enter(asking, effects);
        effects.push(Effect::ProbeScreenRecording { step });
    }

    fn screen_recording(
        &mut self,
        access: ScreenAccess,
        action: Action,
        asked: bool,
        effects: &mut Vec<Effect>,
    ) {
        let denied = match access {
            ScreenAccess::Granted => return self.allowed(action, effects),
            ScreenAccess::NotDetermined if !asked => {
                let asking = Stage::AskingScreen {
                    action,
                    asked: true,
                };
                let step = self.enter(asking, effects);
                effects.push(Effect::RequestScreenRecording { step });
                return;
            }
            ScreenAccess::NeedsRestart => Notice::NeedsRestart,
            ScreenAccess::Denied | ScreenAccess::NotDetermined => Notice::ScreenRecordingDenied,
        };
        effects.push(Effect::Notify(denied));
        self.enter(Stage::Idle, effects);
    }

    fn allowed(&mut self, action: Action, effects: &mut Vec<Effect>) {
        match action {
            Action::Screenshot(mode) => {
                let request = self.settings.screenshot(mode);
                let step = self.enter(Stage::Screenshot, effects);
                effects.push(Effect::Screenshot { step, request });
            }
            Action::Record(output) if self.settings.microphone => {
                let step = self.enter(Stage::AskingMicrophone(output), effects);
                effects.push(Effect::CheckMicrophone { step });
            }
            Action::Record(output) => self.open(output, false, effects),
        }
    }

    fn open(&mut self, output: Output, microphone: bool, effects: &mut Vec<Effect>) {
        let request = self.settings.recording(output, microphone);
        let step = self.enter(Stage::Opening { records: false }, effects);
        effects.push(Effect::Record { step, request });
    }

    fn captured(&self, captured: Captured, in_front: bool, effects: &mut Vec<Effect>) {
        let Captured {
            id,
            kind,
            path,
            in_library,
        } = captured;
        if self.settings.open_editor && kind == Kind::Screenshot {
            effects.push(Effect::OpenEditor { id });
            return;
        }
        // A card shows it, or nobody looks at Librelog.
        if self.settings.show_card || !in_front {
            return;
        }
        let copied = self.settings.copy;
        effects.push(Effect::Notify(if copied && in_library {
            Notice::CopiedToClipboard
        } else if kind == Kind::Screenshot {
            Notice::ScreenshotSaved { path, copied }
        } else {
            Notice::RecordingSaved { path, copied }
        }));
    }
}

#[cfg(test)]
mod tests;
