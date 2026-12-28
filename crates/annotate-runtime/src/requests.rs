use crate::types::{Effect, Options, Phase, Refusal, Request, RequestState, Step, Steps};

/// How long a request nobody answered stays: the agent has long gone on.
pub const REQUEST_EXPIRES_MS: u64 = 30 * 60_000;

/// The request the next annotation answers. Asking never records: only the person starts, and
/// the annotation they make then is the answer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Requests(Option<Pending>);

#[derive(Debug, Clone, PartialEq, Eq)]
struct Pending {
    request: Request,
    /// The person started recording since it was asked.
    answering: bool,
    expires: Step,
}

impl Requests {
    pub(crate) fn pending(&self) -> Option<&Request> {
        self.0.as_ref().map(|pending| &pending.request)
    }

    pub(crate) fn ask(
        &mut self,
        request: Request,
        options: Options,
        phase: Phase,
        steps: &mut Steps,
        effects: &mut Vec<Effect>,
    ) {
        let refusal = if !options.available {
            Some(Refusal::Unavailable)
        } else if !options.enabled {
            Some(Refusal::TurnedOff)
        } else if options.privacy_mode {
            Some(Refusal::PrivacyMode)
        } else {
            (phase != Phase::Idle).then_some(Refusal::RecordingAnother)
        };
        if let Some(reason) = refusal {
            effects.push(Effect::Report {
                request: request.id,
                state: RequestState::Failed { reason },
            });
            return;
        }
        // The local API already told the earlier one it was replaced.
        if let Some(earlier) = self.0.take() {
            effects.push(Effect::HideRequest {
                request: earlier.request.id,
            });
        }
        let expires = steps.next();
        effects.push(Effect::Wait {
            step: expires,
            ms: REQUEST_EXPIRES_MS,
        });
        effects.push(Effect::ShowRequest(request.clone()));
        self.0 = Some(Pending {
            request,
            answering: false,
            expires,
        });
    }

    pub(crate) fn decline(&mut self, id: &str, effects: &mut Vec<Effect>) {
        self.end_if(
            |pending| pending.request.id == id && !pending.answering,
            RequestState::Declined,
            effects,
        );
    }

    pub(crate) fn waited(&mut self, step: Step, effects: &mut Vec<Effect>) {
        self.end_if(
            |pending| pending.expires == step && !pending.answering,
            RequestState::Expired,
            effects,
        );
    }

    pub(crate) fn phase(&mut self, phase: Phase, effects: &mut Vec<Effect>) {
        let Some(pending) = &mut self.0 else {
            return;
        };
        let request = pending.request.id.clone();
        match phase {
            Phase::Recording if !pending.answering => {
                pending.answering = true;
                effects.push(Effect::HideRequest {
                    request: request.clone(),
                });
                effects.push(Effect::Report {
                    request,
                    state: RequestState::Recording,
                });
            }
            Phase::Transcribing if pending.answering => effects.push(Effect::Report {
                request,
                state: RequestState::Preparing,
            }),
            // Ready answers before it is idle: this one was discarded.
            Phase::Idle => self.answer(RequestState::Declined, effects),
            _ => {}
        }
    }

    /// Ends the request the annotation under way answers.
    pub(crate) fn answer(&mut self, state: RequestState, effects: &mut Vec<Effect>) {
        self.end_if(|pending| pending.answering, state, effects);
    }

    pub(crate) fn close(&mut self, effects: &mut Vec<Effect>) {
        let reason = Refusal::ApiTurnedOff;
        self.end_if(|_| true, RequestState::Failed { reason }, effects);
    }

    fn end_if(
        &mut self,
        ends: impl FnOnce(&Pending) -> bool,
        state: RequestState,
        effects: &mut Vec<Effect>,
    ) {
        let Some(pending) = self.0.take_if(|pending| ends(pending)) else {
            return;
        };
        let request = pending.request.id;
        if !pending.answering {
            effects.push(Effect::HideRequest {
                request: request.clone(),
            });
        }
        effects.push(Effect::Report { request, state });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ON: Options = Options {
        available: true,
        enabled: true,
        privacy_mode: false,
        picks_first: false,
    };

    #[derive(Default)]
    struct Run {
        requests: Requests,
        steps: Steps,
        effects: Vec<Effect>,
    }

    impl Run {
        fn ask(&mut self, id: &str, options: Options, phase: Phase) {
            let request = Request {
                id: id.into(),
                message: "Show the bug".into(),
                from: None,
            };
            self.requests
                .ask(request, options, phase, &mut self.steps, &mut self.effects);
        }

        fn phase(&mut self, phase: Phase) {
            self.requests.phase(phase, &mut self.effects);
        }

        fn reported(&mut self) -> Vec<(String, RequestState)> {
            std::mem::take(&mut self.effects)
                .into_iter()
                .filter_map(|effect| match effect {
                    Effect::Report { request, state } => Some((request, state)),
                    _ => None,
                })
                .collect()
        }
    }

    #[test]
    fn is_answered_by_the_annotation_the_person_records_after_it_was_asked() {
        let mut run = Run::default();
        run.ask("a", ON, Phase::Idle);
        assert!(
            run.effects
                .iter()
                .any(|effect| matches!(effect, Effect::ShowRequest(_)))
        );
        assert_eq!(run.reported(), []);
        for phase in [
            Phase::Starting,
            Phase::Recording,
            Phase::Finishing,
            Phase::Transcribing,
        ] {
            run.phase(phase);
        }
        let done = RequestState::Done {
            annotation: "annotation-1".into(),
        };
        run.requests.answer(done.clone(), &mut run.effects);
        run.phase(Phase::Idle);
        assert_eq!(
            run.reported(),
            [
                ("a".to_owned(), RequestState::Recording),
                ("a".to_owned(), RequestState::Preparing),
                ("a".to_owned(), done),
            ]
        );
        assert_eq!(run.requests.pending(), None);
    }

    #[test]
    fn is_declined_by_its_button_or_a_discard_and_a_failed_start_leaves_it_asked() {
        let mut run = Run::default();
        run.ask("a", ON, Phase::Idle);
        run.phase(Phase::Starting);
        run.phase(Phase::Idle);
        run.requests.decline("other", &mut run.effects);
        assert_eq!(run.requests.pending().unwrap().id, "a");
        run.requests.decline("a", &mut run.effects);
        assert_eq!(run.reported(), [("a".into(), RequestState::Declined)]);

        run.ask("b", ON, Phase::Idle);
        run.phase(Phase::Recording);
        run.requests.decline("b", &mut run.effects);
        assert_eq!(run.reported(), [("b".into(), RequestState::Recording)]);
        run.phase(Phase::Idle);
        assert_eq!(run.reported(), [("b".into(), RequestState::Declined)]);
    }

    #[test]
    fn expires_gives_way_to_a_newer_one_and_fails_while_nothing_can_record() {
        let mut run = Run::default();
        run.ask("a", ON, Phase::Idle);
        run.ask("b", ON, Phase::Idle);
        assert!(run.effects.contains(&Effect::HideRequest {
            request: "a".into()
        }));
        for effect in std::mem::take(&mut run.effects) {
            if let Effect::Wait { step, ms } = effect {
                assert_eq!(ms, REQUEST_EXPIRES_MS);
                run.requests.waited(step, &mut run.effects);
            }
        }
        assert_eq!(run.reported(), [("b".into(), RequestState::Expired)]);

        let off = Options {
            enabled: false,
            ..ON
        };
        let private = Options {
            privacy_mode: true,
            ..ON
        };
        for (options, phase, reason) in [
            (ON, Phase::Recording, Refusal::RecordingAnother),
            (Options::default(), Phase::Idle, Refusal::Unavailable),
            (off, Phase::Idle, Refusal::TurnedOff),
            (private, Phase::Idle, Refusal::PrivacyMode),
        ] {
            run.ask("c", options, phase);
            assert_eq!(run.requests.pending(), None);
            assert_eq!(run.effects.len(), 1);
            assert_eq!(
                run.reported(),
                [("c".into(), RequestState::Failed { reason })]
            );
        }
    }
}
