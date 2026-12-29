//! What other programs ask of dictation through the local API.

use std::collections::HashMap;

use anlg_dictation_runtime::{
    DictationControlCommand as Command, DictationEvent as Event, DictationJobError, DictationKind,
    DictationPhase, FinishedDictation,
};
use anlg_global_shortcuts::ShortcutMode;
use anlg_local_api::transcription_api::{
    DictationControlAction as Action, DictationControlOutcome as Outcome, DictationControlState,
};
use futures::channel::oneshot;
use gpui::Context;

use super::{Dictation, job::Elsewhere, new_press};

/// What a command is answered with.
pub enum Reply {
    Now(Outcome),
    /// Once the dictation that it began has its text.
    Later {
        dictation: String,
        text: oneshot::Receiver<Outcome>,
    },
}

/// The programs that wait for the text of a dictation.
#[derive(Default)]
pub(super) struct Prints(HashMap<String, oneshot::Sender<Outcome>>);

impl Prints {
    fn answer(&mut self, id: &str, outcome: Outcome) {
        if let Some(waiting) = self.0.remove(id) {
            let _ = waiting.send(outcome);
        }
    }

    pub fn dropped(&mut self, id: &str) {
        let message = "The dictation ended before anything was recorded.";
        self.answer(id, failed("cancelled", message));
    }

    pub fn finished(&mut self, done: &FinishedDictation, state: DictationControlState) {
        let outcome = if done.inserted {
            Outcome::Printed {
                state,
                text: done.final_text.clone(),
                raw_text: done.raw_text.clone(),
            }
        } else if done.cancelled {
            failed("cancelled", "The dictation was cancelled.")
        } else {
            match &done.error {
                Some(DictationJobError::Failed { message }) => failed("failed", message),
                Some(DictationJobError::Cancelled) => {
                    failed("cancelled", "The dictation was cancelled.")
                }
                None => failed("no_speech", "No speech was heard."),
            }
        };
        self.answer(&done.id, outcome);
    }
}

pub fn failed(code: &str, message: &str) -> Outcome {
    Outcome::Failed {
        code: code.into(),
        message: message.into(),
    }
}

impl Dictation {
    pub fn control_state(&self) -> DictationControlState {
        let status = &self.status;
        let phase = match status.phase {
            DictationPhase::Idle => "idle",
            DictationPhase::Starting => "starting",
            DictationPhase::Recording => "recording",
            DictationPhase::Transcribing => "transcribing",
        };
        let failure = status.failure.as_ref();
        DictationControlState {
            enabled: self.choices.as_ref().is_some_and(|choices| choices.on),
            ready: matches!(self.ready, Some(Ok(()))),
            phase: phase.into(),
            capturing: status.capture.is_some(),
            pending: status.jobs.len() as u32,
            error: match &self.ready {
                Some(Err(problem)) => Some(problem.clone()),
                _ => failure.map(|failure| failure.message.clone()),
            },
        }
    }

    /// Does what another program asks, as the shortcut would.
    pub fn control(
        &mut self,
        action: Action,
        prints: bool,
        microphone: Option<String>,
        cx: &mut Context<Self>,
    ) -> Reply {
        let command = match action {
            Action::Status => {
                return Reply::Now(Outcome::Done {
                    state: self.control_state(),
                    changed: false,
                });
            }
            Action::Start => Command::Start,
            Action::Stop => Command::Stop,
            Action::Toggle => Command::Toggle,
            Action::Cancel => Command::Cancel,
        };
        let Some(choices) = self.choices.clone().filter(|choices| choices.on) else {
            let message = "Dictation is off. Turn it on in Librelog's Settings.";
            return Reply::Now(failed("dictation_off", message));
        };
        let prints = prints && command == Command::Start;
        let press = new_press(DictationKind::Dictation, true, false);
        let id = press.id.clone();
        if matches!(command, Command::Start | Command::Toggle) {
            let elsewhere = Elsewhere { prints, microphone };
            self.begin(press.clone(), ShortcutMode::Tap, elsewhere, choices);
        }
        let waiting = prints.then(|| {
            let (sender, text) = oneshot::channel();
            self.prints.0.insert(id.clone(), sender);
            text
        });
        self.changed = false;
        self.send(Event::Control { command, press }, cx);
        self.forget_unless_begun(&id);
        let changed = self.changed;
        match waiting {
            Some(text) if changed => Reply::Later {
                dictation: id,
                text,
            },
            Some(_) => {
                self.prints.0.remove(&id);
                Reply::Now(failed("busy", "A dictation is already recording."))
            }
            None => Reply::Now(Outcome::Done {
                state: self.control_state(),
                changed,
            }),
        }
    }

    /// Nobody waits any more for the text of a dictation.
    pub fn abandon(&mut self, dictation: String, cx: &mut Context<Self>) {
        self.prints.0.remove(&dictation);
        self.send(Event::Abandon { capture: dictation }, cx);
    }
}
