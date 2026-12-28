use crate::{
    narration::Narration,
    paste::shell_escape_path,
    requests::Requests,
    types::{
        Effect, EnginePhase, EngineStatus, Event, Failure, Finalized, Notice, Options, Phase,
        Refusal, Request, RequestState, ScreenAccess, Step, Steps, Stopped, Transcript, Video,
    },
};

/// Hex pauses this long between the image's path and the text.
pub const PASTE_GAP_MS: u64 = 160;
/// How long pasting waits for an annotation still being prepared: past this the person has
/// likely moved on, and a late paste would land wherever the focus went.
pub const PASTE_WAIT_MS: u64 = 30_000;
/// Each try already waits about 30 s at the local model's server: a few minutes in all.
pub const BUSY_RETRY_MS: u64 = 15_000;
const BUSY_RETRIES: u32 = 6;

/// Whether to listen to its shortcuts and events: turning it off never throws a recording away,
/// and its shortcuts stay to finish it.
pub fn runs(enabled: bool, phase: Phase) -> bool {
    enabled || phase != Phase::Idle
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct State {
    options: Options,
    stage: Stage,
    /// The answer the stage waits for.
    step: Step,
    /// A stop pressed while the recording was still starting.
    stop_when_started: bool,
    holds_model: bool,
    /// From a stop until the annotation is ready or given up, for a paste to wait on.
    preparing: bool,
    paste: Option<(Step, Paste)>,
    requests: Requests,
    narration: Narration,
    steps: Steps,
}

#[derive(Debug, Clone, Default, PartialEq)]
enum Stage {
    #[default]
    Idle,
    AskingScreen {
        asked: bool,
    },
    AskingMicrophone,
    Opening {
        narrate: bool,
        discarded: bool,
    },
    Recording,
    Stopping,
    Importing,
    /// Or waiting to try again.
    Transcribing {
        stopped: Stopped,
        busy: u32,
    },
    Finalizing {
        stopped: Stopped,
        transcript: Option<Transcript>,
        retried: bool,
    },
    /// Finalizing failed: whether the engine kept the recording for another try.
    Checking {
        stopped: Stopped,
        transcript: Option<Transcript>,
        failure: Failure,
    },
    Copying(Finalized),
    /// The engine was asked where it stands.
    Lost(Phase),
}

#[derive(Debug, Clone, PartialEq)]
enum Paste {
    /// Whether the engine finishes one this does not know of.
    Asking,
    Preparing,
    Latest,
    Path(Finalized),
    Gap(Finalized),
    Summary(Finalized),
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
        match &self.stage {
            Stage::Idle => Phase::Idle,
            Stage::AskingScreen { .. } | Stage::AskingMicrophone | Stage::Opening { .. } => {
                Phase::Starting
            }
            Stage::Recording => Phase::Recording,
            Stage::Stopping | Stage::Importing => Phase::Finishing,
            Stage::Transcribing { .. }
            | Stage::Finalizing { .. }
            | Stage::Checking { .. }
            | Stage::Copying(_) => Phase::Transcribing,
            Stage::Lost(phase) => *phase,
        }
    }

    /// The request the next annotation answers.
    pub fn request(&self) -> Option<&Request> {
        self.requests.pending()
    }

    fn handle(&mut self, event: Event, effects: &mut Vec<Effect>) {
        match event {
            Event::Options(options) => self.options = options,
            Event::Start => self.start(effects),
            Event::Stop => self.stop(effects),
            Event::Toggle if self.phase() == Phase::Recording => self.stop(effects),
            Event::Toggle => self.start(effects),
            Event::Ink(on) if self.phase() == Phase::Recording => effects.push(Effect::SetInk(on)),
            Event::Pen if self.phase() == Phase::Recording => effects.push(Effect::TogglePen),
            Event::Ink(_) | Event::Pen => {}
            Event::ImportVideo(video) => self.import(video, effects),
            Event::PasteLast => self.paste_last(effects),
            Event::Recover => self.recover(effects),

            Event::Ended(stopped) => {
                if self.finishing() != Some(&stopped.id) {
                    self.finish(stopped, effects);
                }
            }
            Event::Discarded => match &mut self.stage {
                // One before this recording: only its own answer says how it goes.
                Stage::AskingScreen { .. } | Stage::AskingMicrophone | Stage::Copying(_) => {}
                Stage::Opening { discarded, .. } => *discarded = true,
                _ => self.go_idle(effects),
            },
            Event::Narration { heard } => {
                if matches!(self.phase(), Phase::Starting | Phase::Recording) {
                    self.narration.heard(heard, &mut self.steps, effects);
                }
            }
            Event::Failed(failure) => {
                self.failed(failure, effects);
                self.recover(effects);
            }

            Event::Asked(request) => {
                let phase = self.phase();
                self.requests
                    .ask(request, self.options, phase, &mut self.steps, effects);
            }
            Event::Declined { request } => self.requests.decline(&request, effects),
            Event::ApiTurnedOff => self.requests.close(effects),

            Event::ScreenRecording { step, access } => {
                if let Stage::AskingScreen { asked } = self.stage
                    && step == self.step
                {
                    self.screen_recording(access, asked, effects);
                }
            }
            Event::Microphone { step, allowed } => {
                if self.stage == Stage::AskingMicrophone && step == self.step {
                    self.microphone(allowed, effects);
                }
            }
            Event::Started { step, narration } => {
                if let Stage::Opening { narrate, discarded } = self.stage
                    && step == self.step
                {
                    if narrate && !narration {
                        self.narration.heard(false, &mut self.steps, effects);
                    }
                    if discarded {
                        self.lost(Phase::Starting, effects);
                    } else {
                        self.recording(effects);
                    }
                }
            }
            Event::Stopped { step, stopped } => {
                if matches!(self.stage, Stage::Stopping | Stage::Importing) && step == self.step {
                    self.finish(stopped, effects);
                }
            }
            Event::Transcribed { step, transcript } => {
                if let Stage::Transcribing { stopped, .. } = &self.stage
                    && step == self.step
                {
                    self.finalize(stopped.clone(), transcript, false, effects);
                }
            }
            Event::Finalized { step, finalized } => {
                if matches!(self.stage, Stage::Finalizing { .. }) && step == self.step {
                    let text = finalized.summary.clone();
                    let step = self.enter(Stage::Copying(finalized), effects);
                    effects.push(Effect::Copy { step, text });
                }
            }
            Event::Copied { step } => {
                if step == self.step {
                    self.copied(effects);
                }
            }
            Event::Status { step, status } => self.status(step, status, effects),
            Event::Latest { step, finalized } => {
                if self.paste == Some((step, Paste::Latest)) {
                    self.paste = None;
                    match finalized {
                        Some(finalized) => self.insert(finalized, effects),
                        None => effects.push(Effect::Notify(Notice::NothingToPaste)),
                    }
                }
            }
            Event::Inserted { step } => self.inserted(step, effects),
            Event::Waited { step } => self.waited(step, effects),
            Event::StepFailed { step, failure } => self.step_failed(step, failure, effects),
        }
    }

    /// Moves on, and names the step the new stage waits for.
    fn enter(&mut self, stage: Stage, effects: &mut Vec<Effect>) -> Step {
        let before = self.phase();
        self.stage = stage;
        self.step = self.steps.next();
        let phase = self.phase();
        if phase != before {
            self.requests.phase(phase, effects);
            if phase != Phase::Recording {
                self.narration = Narration::default();
            }
            effects.push(Effect::Phase(phase));
        }
        self.step
    }

    fn go_idle(&mut self, effects: &mut Vec<Effect>) {
        if std::mem::take(&mut self.holds_model) {
            effects.push(Effect::ReleaseModel);
        }
        self.prepared(None, effects);
        self.stop_when_started = false;
        self.enter(Stage::Idle, effects);
        effects.push(Effect::SetRecording(false));
    }

    fn hold_model(&mut self, effects: &mut Vec<Effect>) {
        if !std::mem::replace(&mut self.holds_model, true) {
            effects.push(Effect::HoldModel);
        }
    }

    fn failed(&mut self, failure: Failure, effects: &mut Vec<Effect>) {
        let reason = Refusal::Failed(failure.clone());
        self.requests
            .answer(RequestState::Failed { reason }, effects);
        effects.push(Effect::Notify(Notice::Failed(failure)));
    }

    fn start(&mut self, effects: &mut Vec<Effect>) {
        let phase = self.phase();
        if phase != Phase::Idle {
            // The shortcut took this press for a start; it is not one. While the selector is up
            // it takes the selector down.
            if phase == Phase::Starting && self.options.picks_first {
                effects.push(Effect::Cancel);
            }
            effects.push(Effect::SetRecording(phase == Phase::Recording));
            return;
        }
        let step = self.enter(Stage::AskingScreen { asked: false }, effects);
        effects.push(Effect::ProbeScreenRecording { step });
    }

    fn screen_recording(&mut self, access: ScreenAccess, asked: bool, effects: &mut Vec<Effect>) {
        let denied = match access {
            ScreenAccess::Granted => {
                let step = self.enter(Stage::AskingMicrophone, effects);
                effects.push(Effect::CheckMicrophone { step });
                return;
            }
            ScreenAccess::NotDetermined if !asked => {
                let step = self.enter(Stage::AskingScreen { asked: true }, effects);
                effects.push(Effect::RequestScreenRecording { step });
                return;
            }
            ScreenAccess::NeedsRestart => Notice::NeedsRestart,
            ScreenAccess::Denied | ScreenAccess::NotDetermined => Notice::ScreenRecordingDenied,
        };
        effects.push(Effect::Notify(denied));
        self.go_idle(effects);
    }

    /// Without the microphone the screen and the ink are still worth having.
    fn microphone(&mut self, narrate: bool, effects: &mut Vec<Effect>) {
        if self.options.privacy_mode {
            effects.push(Effect::Notify(Notice::PrivacyMode));
            return self.go_idle(effects);
        }
        if !narrate {
            effects.push(Effect::Notify(Notice::MicrophoneDenied));
        }
        // Loads while it records, so the narration is transcribed at once.
        self.hold_model(effects);
        let opening = Stage::Opening {
            narrate,
            discarded: false,
        };
        let step = self.enter(opening, effects);
        effects.push(Effect::Start { step, narrate });
    }

    fn recording(&mut self, effects: &mut Vec<Effect>) {
        self.enter(Stage::Recording, effects);
        effects.push(Effect::SetRecording(true));
        if std::mem::take(&mut self.stop_when_started) {
            self.stop(effects);
        }
    }

    fn stop(&mut self, effects: &mut Vec<Effect>) {
        match self.phase() {
            Phase::Starting => self.stop_when_started = true,
            Phase::Recording => {
                self.preparing = true;
                let step = self.enter(Stage::Stopping, effects);
                effects.push(Effect::Stop { step });
            }
            _ => {}
        }
    }

    fn import(&mut self, video: Video, effects: &mut Vec<Effect>) {
        if self.phase() != Phase::Idle {
            effects.push(Effect::Notify(Notice::Busy));
        } else if self.options.privacy_mode {
            effects.push(Effect::Notify(Notice::PrivacyMode));
        } else {
            self.preparing = true;
            self.hold_model(effects);
            let step = self.enter(Stage::Importing, effects);
            effects.push(Effect::ImportVideo { step, video });
        }
    }

    /// The recording being made into an annotation.
    fn finishing(&self) -> Option<&String> {
        match &self.stage {
            Stage::Transcribing { stopped, .. }
            | Stage::Finalizing { stopped, .. }
            | Stage::Checking { stopped, .. } => Some(&stopped.id),
            Stage::Copying(finalized) => Some(&finalized.id),
            _ => None,
        }
    }

    fn finish(&mut self, stopped: Stopped, effects: &mut Vec<Effect>) {
        self.preparing = true;
        self.stop_when_started = false;
        self.hold_model(effects);
        let audio_path = stopped.audio_path.clone();
        let transcribing = Stage::Transcribing {
            stopped: stopped.clone(),
            busy: 0,
        };
        let step = self.enter(transcribing, effects);
        effects.push(Effect::SetRecording(false));
        match audio_path {
            Some(audio_path) => effects.push(Effect::Transcribe { step, audio_path }),
            None => self.finalize(stopped, None, false, effects),
        }
    }

    fn finalize(
        &mut self,
        stopped: Stopped,
        transcript: Option<Transcript>,
        retried: bool,
        effects: &mut Vec<Effect>,
    ) {
        let id = stopped.id.clone();
        let finalizing = Stage::Finalizing {
            stopped,
            transcript: transcript.clone(),
            retried,
        };
        let step = self.enter(finalizing, effects);
        effects.push(Effect::Finalize {
            step,
            id,
            transcript,
        });
    }

    fn copied(&mut self, effects: &mut Vec<Effect>) {
        let Stage::Copying(finalized) = &self.stage else {
            return;
        };
        let finalized = finalized.clone();
        self.prepared(Some(&finalized), effects);
        let asked = self.requests.pending().is_some();
        let done = RequestState::Done {
            annotation: finalized.id.clone(),
        };
        self.requests.answer(done, effects);
        effects.push(Effect::Ready { finalized, asked });
        self.go_idle(effects);
    }

    /// Goes where the engine says the recording is. A stage that waits for an answer is left to
    /// it: that one tells.
    fn recover(&mut self, effects: &mut Vec<Effect>) {
        let phase = self.phase();
        if matches!(self.stage, Stage::Idle | Stage::Recording | Stage::Lost(_)) {
            self.lost(phase, effects);
        }
    }

    fn lost(&mut self, phase: Phase, effects: &mut Vec<Effect>) {
        let step = self.enter(Stage::Lost(phase), effects);
        effects.push(Effect::Status { step });
    }

    fn status(&mut self, step: Step, status: EngineStatus, effects: &mut Vec<Effect>) {
        if self.paste == Some((step, Paste::Asking)) {
            return self.paste_after(status, effects);
        }
        if step != self.step {
            return;
        }
        match &self.stage {
            Stage::Lost(_) => match (status.phase, status.stopped) {
                (EnginePhase::Recording, _) => {
                    self.hold_model(effects);
                    self.prepared(None, effects);
                    self.recording(effects);
                }
                (EnginePhase::Finishing, Some(stopped)) => self.finish(stopped, effects),
                (EnginePhase::Idle, _) => self.go_idle(effects),
                // Its event comes.
                (EnginePhase::Starting | EnginePhase::Finishing, _) => {}
            },
            Stage::Checking {
                stopped,
                transcript,
                failure,
            } => {
                let kept = status.phase == EnginePhase::Finishing
                    && status.stopped.is_some_and(|kept| kept.id == stopped.id);
                if kept {
                    self.finalize(stopped.clone(), transcript.clone(), true, effects);
                } else {
                    self.failed(failure.clone(), effects);
                    self.go_idle(effects);
                }
            }
            _ => {}
        }
    }

    fn paste_last(&mut self, effects: &mut Vec<Effect>) {
        if self.paste.is_some() {
            return;
        }
        if self.preparing {
            return self.paste_waits(effects);
        }
        let step = self.steps.next();
        self.paste = Some((step, Paste::Asking));
        effects.push(Effect::Status { step });
    }

    fn paste_waits(&mut self, effects: &mut Vec<Effect>) {
        self.preparing = true;
        let step = self.steps.next();
        self.paste = Some((step, Paste::Preparing));
        effects.push(Effect::Wait {
            step,
            ms: PASTE_WAIT_MS,
        });
    }

    fn paste_after(&mut self, status: EngineStatus, effects: &mut Vec<Effect>) {
        if self.preparing {
            self.paste_waits(effects);
        } else if status.phase == EnginePhase::Finishing {
            self.paste_waits(effects);
            // Stopped without this knowing: prepared now, rather than pasting the one before.
            if let Some(stopped) = status.stopped.filter(|_| self.phase() == Phase::Idle) {
                self.finish(stopped, effects);
            }
        } else {
            let step = self.steps.next();
            self.paste = Some((step, Paste::Latest));
            effects.push(Effect::Latest { step });
        }
    }

    /// The annotation being prepared is ready, or failed or was discarded, which was told.
    fn prepared(&mut self, finalized: Option<&Finalized>, effects: &mut Vec<Effect>) {
        self.preparing = false;
        if matches!(self.paste, Some((_, Paste::Preparing))) {
            self.paste = None;
            if let Some(finalized) = finalized {
                self.insert(finalized.clone(), effects);
            }
        }
    }

    fn insert(&mut self, finalized: Finalized, effects: &mut Vec<Effect>) {
        let step = self.steps.next();
        let text = shell_escape_path(&finalized.contact_sheet);
        self.paste = Some((step, Paste::Path(finalized)));
        effects.push(Effect::Insert { step, text });
    }

    fn inserted(&mut self, step: Step, effects: &mut Vec<Effect>) {
        match self.paste.take_if(|(waits, _)| *waits == step) {
            Some((_, Paste::Path(finalized))) => {
                let step = self.steps.next();
                self.paste = Some((step, Paste::Gap(finalized)));
                effects.push(Effect::Wait {
                    step,
                    ms: PASTE_GAP_MS,
                });
            }
            Some((_, Paste::Summary(finalized))) => effects.push(Effect::Pasted(finalized)),
            _ => {}
        }
    }

    fn waited(&mut self, step: Step, effects: &mut Vec<Effect>) {
        self.requests.waited(step, effects);
        self.narration.waited(step, effects);
        if let Stage::Transcribing { stopped, .. } = &self.stage
            && step == self.step
            && let Some(audio_path) = stopped.audio_path.clone()
        {
            self.step = self.steps.next();
            effects.push(Effect::Transcribe {
                step: self.step,
                audio_path,
            });
        }
        match self.paste.take_if(|(waits, _)| *waits == step) {
            Some((_, Paste::Preparing)) => effects.push(Effect::Notify(Notice::StillPreparing)),
            Some((_, Paste::Gap(finalized))) => {
                let step = self.steps.next();
                let text = finalized.summary.clone();
                self.paste = Some((step, Paste::Summary(finalized)));
                effects.push(Effect::Insert { step, text });
            }
            _ => {}
        }
    }

    fn step_failed(&mut self, step: Step, failure: Failure, effects: &mut Vec<Effect>) {
        if self.paste.take_if(|(waits, _)| *waits == step).is_some() {
            effects.push(Effect::Notify(Notice::Failed(failure)));
            return;
        }
        if step != self.step {
            return;
        }
        match &mut self.stage {
            Stage::Idle | Stage::Recording => {}
            // The capsule's stop or discard may have got there first: the engine knows where it
            // stands, and something else may be recording.
            Stage::AskingScreen { .. }
            | Stage::AskingMicrophone
            | Stage::Opening { .. }
            | Stage::Stopping
            | Stage::Importing => {
                if !matches!(failure, Failure::Cancelled | Failure::NotRecording) {
                    self.failed(failure, effects);
                }
                self.lost(self.phase(), effects);
            }
            Stage::Transcribing { stopped, busy } => {
                if failure == Failure::TranscriptionBusy && *busy < BUSY_RETRIES {
                    if *busy == 0 {
                        effects.push(Effect::Notify(Notice::TranscriptionWaiting));
                    }
                    *busy += 1;
                    self.step = self.steps.next();
                    effects.push(Effect::Wait {
                        step: self.step,
                        ms: BUSY_RETRY_MS,
                    });
                    return;
                }
                let stopped = stopped.clone();
                // It is still worth having: frames and ink, without words.
                if failure != Failure::NoSpeech {
                    effects.push(Effect::Notify(Notice::TranscriptionFailed(failure)));
                }
                self.finalize(stopped, None, false, effects);
            }
            Stage::Finalizing { .. } if failure == Failure::Cancelled => self.go_idle(effects),
            Stage::Finalizing {
                stopped,
                transcript,
                retried: false,
            } => {
                let checking = Stage::Checking {
                    stopped: stopped.clone(),
                    transcript: transcript.take(),
                    failure,
                };
                let step = self.enter(checking, effects);
                effects.push(Effect::Status { step });
            }
            Stage::Finalizing { .. } => {
                self.failed(failure, effects);
                self.go_idle(effects);
            }
            Stage::Checking { failure, .. } => {
                let failure = failure.clone();
                self.failed(failure, effects);
                self.go_idle(effects);
            }
            Stage::Copying(_) => self.copied(effects),
            Stage::Lost(_) => self.go_idle(effects),
        }
    }
}

#[cfg(test)]
mod tests;
