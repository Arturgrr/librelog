use std::collections::VecDeque;

use anlg_dictation_core::StopPhrase;

use crate::types::{
    DictationControlCommand as Command, DictationEffect as Effect, DictationEvent as Event,
    DictationFailure, DictationJobError, DictationKind, DictationOutcome as Outcome,
    DictationPhase, DictationRecording, DictationStatus, DictationStep as Step, DictationTarget,
    DictationTranscript, FinishedDictation, OrphanedDictation, Press, StepFailure,
};

/// Dictations that may wait at once; a capture past this never starts.
pub const MAX_PENDING_JOBS: usize = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    capture: Option<Capture>,
    /// Accepted dictations in the order they were made; only the first is worked on.
    jobs: VecDeque<Job>,
    insertions_paused: bool,
    by_shortcut: bool,
    outcome: Outcome,
    failure: Option<DictationFailure>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            capture: None,
            jobs: VecDeque::new(),
            insertions_paused: false,
            by_shortcut: false,
            outcome: Outcome::Failed,
            failure: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Capture {
    press: Press,
    /// The microphone is open.
    opened: bool,
    released: bool,
    cancelled: bool,
    phrase: Option<StopPhrase>,
    /// The app dictated into, once read.
    target: Option<Option<DictationTarget>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Job {
    press: Press,
    target: Option<Option<DictationTarget>>,
    cancelled: bool,
    /// The cancel shortcut dropped it once recorded, so its audio is kept to retry.
    keep_audio: bool,
    stage: Stage,
    recording: Option<DictationRecording>,
    transcript: Option<DictationTranscript>,
    final_text: Option<String>,
    transcribe_ms: Option<u32>,
    refine_ms: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Stage {
    /// Its recording is still being written.
    Recording,
    /// Recorded, or not: it waits for the dictations before it.
    Queued(Option<StepFailure>),
    Transcribing,
    Refining,
    /// Its text waits for the capture in progress to end and insertions to resume.
    Holding {
        text: String,
        edit: bool,
    },
    Inserting,
    Finishing,
    Discarding,
}

/// What `event` does to `state`. An event about a capture or dictation that is no longer at
/// that step changes nothing, so a late or repeated answer is harmless.
pub fn reduce(mut state: State, event: Event) -> (State, Vec<Effect>) {
    let mut effects = Vec::new();
    let processing = state.cancellable().is_some();
    state.handle(event, &mut effects);
    let cancellable = state.cancellable().is_some();
    if cancellable != processing {
        effects.push(Effect::Processing { cancellable });
    }
    (state, effects)
}

/// A new executor takes over from one that is gone and can no longer answer: dictation starts
/// afresh, and what was under way is handed back, the capture in progress last.
pub fn attach(state: State) -> (State, Vec<OrphanedDictation>) {
    let jobs = state
        .jobs
        .into_iter()
        // Already in the history.
        .filter(|job| job.stage != Stage::Discarding)
        .map(|job| OrphanedDictation {
            id: job.press.id,
            created_at: job.press.created_at,
            recording: job.recording,
            targeted: job.target.is_some(),
            app: job.target.flatten(),
        });
    let capture = state.capture.map(|capture| OrphanedDictation {
        id: capture.press.id,
        created_at: capture.press.created_at,
        recording: None,
        targeted: capture.target.is_some(),
        app: capture.target.flatten(),
    });
    (State::default(), jobs.chain(capture).collect())
}

impl State {
    pub fn status(&self) -> DictationStatus {
        DictationStatus {
            phase: match &self.capture {
                Some(capture) if capture.opened => DictationPhase::Recording,
                Some(_) => DictationPhase::Starting,
                None if self.jobs.is_empty() => DictationPhase::Idle,
                None => DictationPhase::Transcribing,
            },
            capture: self
                .capture
                .as_ref()
                .map(|capture| capture.press.id.clone()),
            by_shortcut: self.by_shortcut,
            jobs: self.jobs.iter().map(|job| job.press.id.clone()).collect(),
            outcome: self.outcome,
            failure: self
                .failure
                .clone()
                .filter(|_| self.outcome == Outcome::Failed),
        }
    }

    fn emit(&self, effects: &mut Vec<Effect>) {
        effects.push(Effect::Status {
            status: self.status(),
        });
    }

    fn handle(&mut self, event: Event, effects: &mut Vec<Effect>) {
        match event {
            Event::Press { press } => self.press(press, effects),
            Event::Control { command, press } => {
                let id = press.id.clone();
                let changed = self.control(command, press, effects);
                effects.push(Effect::Answer { press: id, changed });
            }
            Event::Release => self.release(effects),
            Event::HandsFree => {
                if let Some(capture) = &mut self.capture {
                    capture.press.hands_free = true;
                    self.advance(effects);
                }
            }
            Event::EndHeard { capture, phrase } => {
                let Some(current) = self.capture_named(&capture) else {
                    return;
                };
                if !current.press.hands_free || current.cancelled {
                    return;
                }
                if phrase.is_some() {
                    current.phrase = phrase;
                }
                self.release(effects);
            }
            Event::CancelCapture => self.cancel_capture(effects),
            Event::CancelLast => {
                if self
                    .capture
                    .as_ref()
                    .is_some_and(|capture| !capture.cancelled)
                {
                    return self.cancel_capture(effects);
                }
                let Some(index) = self.cancellable() else {
                    return;
                };
                let job = &mut self.jobs[index];
                job.cancelled = true;
                job.keep_audio = true;
                effects.push(Effect::AbortJob {
                    job: job.press.id.clone(),
                });
                self.advance(effects);
            }
            Event::Abandon { capture } => {
                if self.capture_named(&capture).is_some() {
                    self.cancel_capture(effects);
                }
            }
            Event::CancelAll => {
                for job in &mut self.jobs {
                    if !job.cancelled {
                        job.cancelled = true;
                        effects.push(Effect::AbortJob {
                            job: job.press.id.clone(),
                        });
                    }
                }
                self.cancel_capture(effects);
                self.advance(effects);
            }
            Event::InsertionsPaused { paused } => {
                self.insertions_paused = paused;
                self.advance(effects);
            }
            Event::Started { capture } => self.started(&capture, effects),
            Event::StartFailed { capture, message } => {
                self.start_failed(&capture, message, effects)
            }
            Event::Targeted { capture, app } => {
                if let Some(current) = self.capture_named(&capture) {
                    current.target = Some(app);
                } else if let Some(job) = self.job_at(&capture, |_| true) {
                    job.target = Some(app);
                }
            }
            Event::CaptureCancelled { capture } => {
                if self
                    .capture_named(&capture)
                    .is_some_and(|capture| capture.cancelled)
                {
                    self.drop_capture(effects);
                }
            }
            Event::Recorded { job, recording } => {
                if let Some(job) = self.job_at(&job, |stage| *stage == Stage::Recording) {
                    job.recording = Some(recording);
                    job.stage = Stage::Queued(None);
                    self.advance(effects);
                }
            }
            Event::Transcribed {
                job,
                mut transcript,
                ms,
            } => {
                if let Some(job) = self.job_at(&job, |stage| *stage == Stage::Transcribing) {
                    transcript.text = trim(&transcript.text).to_owned();
                    job.transcript = Some(transcript);
                    job.transcribe_ms = ms;
                    self.heard(effects);
                }
            }
            Event::Refined {
                job,
                text,
                edit,
                ms,
            } => {
                if let Some(job) = self.job_at(&job, |stage| *stage == Stage::Refining) {
                    let text = if job.raw() {
                        let heard = trim(&text);
                        if heard.is_empty() {
                            return self.end(Err(StepFailure::NothingHeard), Step::Refine, effects);
                        }
                        heard.to_owned()
                    } else {
                        text
                    };
                    job.final_text = Some(text.clone());
                    job.refine_ms = ms;
                    job.stage = Stage::Holding { text, edit };
                    // Known to be cancelled already, it does not wait to end.
                    if job.cancelled {
                        return self.end(Err(StepFailure::NothingHeard), Step::Refine, effects);
                    }
                    self.advance(effects);
                }
            }
            Event::Inserted { job, text } => {
                if let Some(job) = self.job_at(&job, |stage| *stage == Stage::Inserting) {
                    if let Some(typed) = text.filter(|text| !text.is_empty()) {
                        job.final_text = Some(typed);
                    }
                    self.end(Ok(()), Step::Insert, effects);
                }
            }
            Event::StepFailed { job, failure } => self.step_failed(&job, failure, effects),
            Event::Finished { job, claimed_audio } => {
                if let Some(job) = self.job_at(&job, |stage| *stage == Stage::Finishing) {
                    match &job.recording {
                        Some(recording) if !claimed_audio => {
                            effects.push(Effect::Discard {
                                job: job.press.id.clone(),
                                file_path: recording.file_path.clone(),
                            });
                            job.stage = Stage::Discarding;
                        }
                        _ => self.remove_first(effects),
                    }
                }
            }
            Event::Discarded { job } => {
                if self
                    .job_at(&job, |stage| *stage == Stage::Discarding)
                    .is_some()
                {
                    self.remove_first(effects);
                }
            }
        }
    }

    /// The last dictation accepted whose text is not on its way in yet.
    fn cancellable(&self) -> Option<usize> {
        self.jobs.iter().rposition(|job| {
            !job.cancelled
                && !matches!(
                    job.stage,
                    Stage::Inserting | Stage::Finishing | Stage::Discarding
                )
        })
    }

    fn capture_named(&mut self, id: &str) -> Option<&mut Capture> {
        self.capture
            .as_mut()
            .filter(|capture| capture.press.id == id)
    }

    fn job_at(&mut self, id: &str, at: impl Fn(&Stage) -> bool) -> Option<&mut Job> {
        self.jobs
            .iter_mut()
            .find(|job| job.press.id == id && at(&job.stage))
    }

    fn press(&mut self, press: Press, effects: &mut Vec<Effect>) {
        if let Some(capture) = &mut self.capture {
            // A quick double tap asks for one capture that goes on.
            if !capture.opened {
                capture.released = false;
            }
            return;
        }
        if self.jobs.len() >= MAX_PENDING_JOBS {
            effects.push(Effect::TooManyPending);
            // What asked for it, such as the CLI, would otherwise wait for good.
            effects.push(Effect::CaptureDropped { capture: press.id });
            return;
        }
        self.by_shortcut = press.by_shortcut;
        self.capture = Some(Capture {
            press: press.clone(),
            opened: false,
            released: false,
            cancelled: false,
            phrase: None,
            target: None,
        });
        self.emit(effects);
        effects.push(Effect::Start { press });
    }

    fn control(&mut self, command: Command, press: Press, effects: &mut Vec<Effect>) -> bool {
        let capturing = self.capture.is_some();
        match command {
            Command::Start | Command::Toggle if !capturing => self.press(press, effects),
            Command::Stop | Command::Toggle if capturing => self.release(effects),
            Command::Cancel if capturing => self.cancel_capture(effects),
            _ => return false,
        }
        true
    }

    fn release(&mut self, effects: &mut Vec<Effect>) {
        let Some(capture) = &mut self.capture else {
            return;
        };
        if capture.cancelled {
            return;
        }
        if capture.opened {
            self.accept(effects);
        } else {
            capture.released = true;
        }
    }

    fn accept(&mut self, effects: &mut Vec<Effect>) {
        let Some(Capture {
            press,
            phrase,
            target,
            ..
        }) = self.capture.take()
        else {
            return;
        };
        effects.push(Effect::Stop {
            job: press.id.clone(),
            phrase,
        });
        self.jobs.push_back(Job {
            press,
            target,
            cancelled: false,
            keep_audio: false,
            stage: Stage::Recording,
            recording: None,
            transcript: None,
            final_text: None,
            transcribe_ms: None,
            refine_ms: None,
        });
        self.emit(effects);
        self.advance(effects);
    }

    fn cancel_capture(&mut self, effects: &mut Vec<Effect>) {
        let Some(capture) = self.capture.as_mut().filter(|capture| !capture.cancelled) else {
            return;
        };
        capture.cancelled = true;
        self.outcome = Outcome::Cancelled;
        let id = capture.press.id.clone();
        // A starting capture is let go once its microphone has opened.
        if capture.opened {
            effects.push(Effect::CancelRecording { capture: id });
        } else {
            effects.push(Effect::AbortStart { capture: id });
        }
    }

    fn started(&mut self, id: &str, effects: &mut Vec<Effect>) {
        let Some(capture) = self.capture_named(id).filter(|capture| !capture.opened) else {
            return;
        };
        if capture.cancelled {
            effects.push(Effect::CancelRecording {
                capture: id.to_owned(),
            });
            return;
        }
        capture.opened = true;
        let released = capture.released;
        self.emit(effects);
        if released {
            self.accept(effects);
        } else {
            self.advance(effects);
        }
    }

    fn start_failed(&mut self, id: &str, message: String, effects: &mut Vec<Effect>) {
        let Some(capture) = self.capture_named(id).filter(|capture| !capture.opened) else {
            return;
        };
        if !capture.cancelled {
            self.outcome = Outcome::Failed;
            self.failure = Some(DictationFailure {
                step: Step::Start,
                id: id.to_owned(),
                message: message.clone(),
            });
            effects.push(Effect::ReportError {
                id: id.to_owned(),
                message,
            });
        }
        self.drop_capture(effects);
    }

    fn drop_capture(&mut self, effects: &mut Vec<Effect>) {
        if let Some(capture) = self.capture.take() {
            effects.push(Effect::CaptureDropped {
                capture: capture.press.id,
            });
            self.emit(effects);
            self.advance(effects);
        }
    }

    fn step_failed(&mut self, id: &str, failure: StepFailure, effects: &mut Vec<Effect>) {
        let Some(job) = self.job_at(id, |stage| {
            matches!(
                stage,
                Stage::Recording | Stage::Transcribing | Stage::Refining | Stage::Inserting
            )
        }) else {
            return;
        };
        let step = match job.stage {
            Stage::Recording => {
                job.stage = Stage::Queued(Some(failure));
                return self.advance(effects);
            }
            Stage::Transcribing => Step::Transcribe,
            Stage::Inserting => Step::Insert,
            _ => Step::Refine,
        };
        self.end(Err(failure), step, effects);
    }

    /// Takes the first dictation as far as it goes without an answer from the executor.
    fn advance(&mut self, effects: &mut Vec<Effect>) {
        // Inserting while a shortcut is held would type through its keys or end it, and until the
        // microphone opens the start still reads the app in front. A capture that records with no
        // key held waits for nothing but a rewrite, which may open a window over what is dictated.
        let hands_free = self
            .capture
            .as_ref()
            .is_none_or(|capture| capture.opened && capture.press.hands_free);
        let capturing = self.capture.is_some();
        let Some(job) = self.jobs.front_mut() else {
            return;
        };
        match &job.stage {
            Stage::Queued(Some(failure)) => {
                let failure = failure.clone();
                self.end(Err(failure), Step::Transcribe, effects);
            }
            Stage::Queued(None) => {
                let Some(recording) = job.recording.clone().filter(|_| !job.cancelled) else {
                    return self.end(Err(StepFailure::NothingHeard), Step::Transcribe, effects);
                };
                if recording.silent {
                    // Models invent text for audio without speech, so it never reaches one.
                    self.heard(effects);
                } else if let Some(mut transcript) = recording.transcript.clone() {
                    transcript.text = trim(&transcript.text).to_owned();
                    job.transcript = Some(transcript);
                    self.heard(effects);
                } else {
                    job.stage = Stage::Transcribing;
                    effects.push(Effect::Transcribe {
                        job: job.press.id.clone(),
                        recording,
                    });
                }
            }
            Stage::Holding { edit, .. } if !hands_free || (capturing && *edit) => {}
            Stage::Holding { .. } if job.cancelled => {
                self.end(Err(StepFailure::NothingHeard), Step::Refine, effects)
            }
            Stage::Holding { text, edit } if !self.insertions_paused => {
                let (text, edit) = (text.clone(), *edit);
                job.stage = Stage::Inserting;
                effects.push(Effect::Insert {
                    job: job.press.id.clone(),
                    text,
                    edit,
                });
            }
            _ => {}
        }
    }

    /// The first dictation has its transcript, or nothing to make one of.
    fn heard(&mut self, effects: &mut Vec<Effect>) {
        let Some(job) = self.jobs.front_mut() else {
            return;
        };
        let text = job
            .transcript
            .as_ref()
            .map(|transcript| transcript.text.clone())
            .filter(|text| !text.is_empty() && !job.cancelled);
        let Some(text) = text else {
            return self.end(Err(StepFailure::NothingHeard), Step::Transcribe, effects);
        };
        job.stage = Stage::Refining;
        effects.push(Effect::Refine {
            job: job.press.id.clone(),
            text,
            raw: job.raw(),
        });
    }

    /// The first dictation is over, typed or not; the history hears of it, silent and cancelled
    /// ones included.
    fn end(&mut self, result: Result<(), StepFailure>, step: Step, effects: &mut Vec<Effect>) {
        let Some(job) = self.jobs.front_mut() else {
            return;
        };
        let inserted = result.is_ok();
        self.failure = None;
        // A cancelled dictation ends cancelled whatever its last step answered, unless its text
        // had already gone in.
        let error = match result {
            Ok(()) => None,
            Err(_) if job.cancelled => Some(DictationJobError::Cancelled),
            Err(StepFailure::NothingHeard) => None,
            Err(StepFailure::Error { message }) => {
                self.failure = Some(DictationFailure {
                    step,
                    id: job.press.id.clone(),
                    message: message.clone(),
                });
                effects.push(Effect::ReportError {
                    id: job.press.id.clone(),
                    message: message.clone(),
                });
                Some(DictationJobError::Failed { message })
            }
        };
        self.outcome = match &error {
            _ if inserted => Outcome::Completed,
            Some(DictationJobError::Failed { .. }) => Outcome::Failed,
            // Nothing heard is not a failure: it goes away as if cancelled.
            _ => Outcome::Cancelled,
        };
        job.stage = Stage::Finishing;
        let transcript = job.transcript.clone();
        let raw_text = transcript
            .as_ref()
            .map(|transcript| transcript.text.clone())
            .unwrap_or_default();
        effects.push(Effect::Finish {
            dictation: FinishedDictation {
                id: job.press.id.clone(),
                created_at: job.press.created_at.clone(),
                duration_ms: job
                    .recording
                    .as_ref()
                    .map_or(0, |recording| recording.duration_ms),
                provider: transcript
                    .as_ref()
                    .and_then(|transcript| transcript.provider.clone()),
                model: transcript
                    .as_ref()
                    .and_then(|transcript| transcript.model.clone()),
                language: transcript.and_then(|transcript| transcript.language),
                final_text: job.final_text.clone().unwrap_or_else(|| raw_text.clone()),
                raw_text,
                inserted,
                cancelled: job.cancelled,
                keep_audio: job.keep_audio,
                audio_path: job
                    .recording
                    .as_ref()
                    .map(|recording| recording.file_path.clone()),
                error,
                raw: job.raw(),
                transcribe_ms: job.transcribe_ms,
                refine_ms: job.refine_ms,
            },
        });
    }

    fn remove_first(&mut self, effects: &mut Vec<Effect>) {
        self.jobs.pop_front();
        self.emit(effects);
        self.advance(effects);
    }
}

impl Job {
    /// Typed as heard, without any processing.
    fn raw(&self) -> bool {
        self.press.kind == DictationKind::Raw
    }
}

/// As JavaScript's `trim`, which the text went through until now.
fn trim(text: &str) -> &str {
    text.trim_matches(|c: char| (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}')
}

#[cfg(test)]
mod tests;
