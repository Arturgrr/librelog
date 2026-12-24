use super::*;
use crate::types::DictationControlCommand as Command;

fn press(id: &str) -> Press {
    Press {
        id: id.into(),
        created_at: format!("at-{id}"),
        kind: DictationKind::Dictation,
        hands_free: false,
        by_shortcut: true,
    }
}

fn said(text: &str) -> DictationTranscript {
    DictationTranscript {
        text: text.into(),
        provider: Some("deepgram".into()),
        model: Some("nova-3".into()),
        language: Some("ko,en".into()),
    }
}

fn recording(id: &str) -> DictationRecording {
    DictationRecording {
        file_path: format!("/tmp/{id}.wav"),
        duration_ms: 1_000,
        transcript: None,
        silent: false,
    }
}

fn error(message: &str) -> StepFailure {
    StepFailure::Error {
        message: message.into(),
    }
}

/// Runs the machine, naming each effect in a word or two so a test reads as what happened.
#[derive(Default)]
struct Run {
    state: State,
    finished: Vec<FinishedDictation>,
    /// What the executor last heard of `Effect::Processing`.
    cancellable: bool,
}

impl Run {
    fn on(&mut self, event: Event) -> Vec<String> {
        let (state, effects) = reduce(std::mem::take(&mut self.state), event);
        self.state = state;
        let mut effects = effects;
        effects.retain(|effect| match effect {
            Effect::Processing { cancellable } => {
                self.cancellable = *cancellable;
                false
            }
            _ => true,
        });
        effects
            .into_iter()
            .map(|effect| match effect {
                Effect::Status { status } => {
                    format!("{:?} {}", status.phase, status.jobs.len()).to_lowercase()
                }
                Effect::Start { press } => format!("start {}", press.id),
                Effect::AbortStart { capture } => format!("abort start {capture}"),
                Effect::CancelRecording { capture } => format!("cancel {capture}"),
                Effect::Stop { job, phrase } => match phrase.and_then(|phrase| phrase.phrase) {
                    Some(phrase) => format!("stop {job} on {phrase}"),
                    None => format!("stop {job}"),
                },
                Effect::CaptureDropped { capture } => format!("dropped {capture}"),
                Effect::TooManyPending => "too many".into(),
                Effect::ReportError { message, .. } => format!("error {message}"),
                Effect::AbortJob { job } => format!("abort {job}"),
                Effect::Transcribe { job, .. } => format!("transcribe {job}"),
                Effect::Refine { job, text, raw } => {
                    format!("{} {job}: {text}", if raw { "as heard" } else { "refine" })
                }
                Effect::Insert { job, text, edit } => {
                    format!("{} {job}: {text}", if edit { "edit" } else { "insert" })
                }
                Effect::Finish { dictation } => {
                    let id = dictation.id.clone();
                    self.finished.push(dictation);
                    format!("finish {id}")
                }
                Effect::Discard { file_path, .. } => format!("discard {file_path}"),
                Effect::Processing { .. } => unreachable!("kept apart"),
                Effect::Answer { changed, .. } => format!("answer {changed}"),
            })
            .collect()
    }

    fn press(&mut self, id: &str) -> Vec<String> {
        self.on(Event::Press { press: press(id) })
    }

    fn started(&mut self, id: &str) -> Vec<String> {
        self.on(Event::Started { capture: id.into() })
    }

    fn recorded(&mut self, id: &str) -> Vec<String> {
        self.on(Event::Recorded {
            job: id.into(),
            recording: recording(id),
        })
    }

    fn transcribed(&mut self, id: &str, text: &str) -> Vec<String> {
        self.on(Event::Transcribed {
            job: id.into(),
            transcript: said(text),
            ms: Some(20),
        })
    }

    fn refined(&mut self, id: &str, text: &str) -> Vec<String> {
        self.on(Event::Refined {
            job: id.into(),
            text: text.into(),
            edit: false,
            ms: Some(30),
        })
    }

    fn inserted(&mut self, id: &str) -> Vec<String> {
        self.on(Event::Inserted {
            job: id.into(),
            text: None,
        })
    }

    fn failed(&mut self, id: &str, failure: StepFailure) -> Vec<String> {
        self.on(Event::StepFailed {
            job: id.into(),
            failure,
        })
    }

    fn finished(&mut self, id: &str, claimed_audio: bool) -> Vec<String> {
        self.on(Event::Finished {
            job: id.into(),
            claimed_audio,
        })
    }

    fn discarded(&mut self, id: &str) -> Vec<String> {
        self.on(Event::Discarded { job: id.into() })
    }

    /// Records a dictation and leaves it to the queue, its recording written.
    fn dictate(&mut self, id: &str) -> Vec<String> {
        self.press(id);
        self.started(id);
        self.on(Event::Release);
        self.recorded(id)
    }

    /// From its transcript to the end, inserted.
    fn complete(&mut self, id: &str, text: &str) -> Vec<String> {
        let mut effects = self.transcribed(id, text);
        effects.extend(self.refined(id, text));
        effects.extend(self.inserted(id));
        effects.extend(self.finished(id, false));
        effects.extend(self.discarded(id));
        effects
    }

    fn outcome(&self) -> Outcome {
        self.state.status().outcome
    }
}

#[test]
fn a_dictation_goes_from_its_press_to_the_field_one_step_at_a_time() {
    let mut run = Run::default();
    assert_eq!(run.press("a"), ["starting 0", "start a"]);
    assert_eq!(run.started("a"), ["recording 0"]);
    assert_eq!(run.on(Event::Release), ["stop a", "transcribing 1"]);
    assert_eq!(run.recorded("a"), ["transcribe a"]);
    assert_eq!(
        run.transcribed("a", " hello there "),
        ["refine a: hello there"]
    );
    assert_eq!(run.refined("a", "Hello there."), ["insert a: Hello there."]);
    let typed = Event::Inserted {
        job: "a".into(),
        text: Some(" Hello there.".into()),
    };
    assert_eq!(run.on(typed), ["finish a"]);
    assert_eq!(run.finished("a", false), ["discard /tmp/a.wav"]);
    assert_eq!(run.discarded("a"), ["idle 0"]);
    assert_eq!(run.outcome(), Outcome::Completed);
    assert_eq!(
        run.finished,
        [FinishedDictation {
            id: "a".into(),
            created_at: "at-a".into(),
            duration_ms: 1_000,
            provider: Some("deepgram".into()),
            model: Some("nova-3".into()),
            language: Some("ko,en".into()),
            raw_text: "hello there".into(),
            final_text: " Hello there.".into(),
            inserted: true,
            cancelled: false,
            keep_audio: false,
            audio_path: Some("/tmp/a.wav".into()),
            error: None,
            raw: false,
            transcribe_ms: Some(20),
            refine_ms: Some(30),
        }]
    );
}

#[test]
fn a_shortcut_released_while_the_microphone_opens_stops_once_it_has_opened() {
    let mut run = Run::default();
    run.press("a");
    assert!(run.on(Event::Release).is_empty());
    assert_eq!(
        run.started("a"),
        ["recording 0", "stop a", "transcribing 1"]
    );
}

#[test]
fn a_second_press_before_the_microphone_opened_keeps_recording() {
    let mut run = Run::default();
    run.press("a");
    run.on(Event::Release);
    assert!(run.press("b").is_empty(), "no second capture starts");
    assert_eq!(run.started("a"), ["recording 0"]);
    assert_eq!(run.on(Event::Release), ["stop a", "transcribing 1"]);
}

#[test]
fn a_raw_dictation_is_typed_as_heard_and_ends_quietly_when_only_its_stop_phrase_was_said() {
    let mut run = Run::default();
    for (id, heard, then) in [
        ("a", "Hello ", vec!["insert a: Hello"]),
        ("b", " ", vec!["finish b"]),
    ] {
        run.on(Event::Press {
            press: Press {
                kind: DictationKind::Raw,
                ..press(id)
            },
        });
        run.started(id);
        run.on(Event::Release);
        run.recorded(id);
        assert_eq!(
            run.transcribed(id, "Hello, stop dictation"),
            [format!("as heard {id}: Hello, stop dictation")]
        );
        let heard = Event::Refined {
            job: id.into(),
            text: heard.into(),
            edit: false,
            ms: None,
        };
        assert_eq!(run.on(heard), then);
        run.inserted(id);
        run.finished(id, true);
    }
    assert!(run.finished[0].raw && run.finished[0].inserted);
    assert_eq!(run.finished[1].final_text, "Hello, stop dictation");
    assert_eq!(run.finished[1].error, None);
    assert_eq!(run.outcome(), Outcome::Cancelled);
}

#[test]
fn a_capture_cancelled_while_it_starts_is_let_go_once_the_microphone_answers() {
    let mut run = Run::default();
    run.press("a");
    assert_eq!(run.on(Event::CancelCapture), ["abort start a"]);
    assert!(run.on(Event::CancelCapture).is_empty(), "only once");
    assert!(run.on(Event::Release).is_empty());
    assert_eq!(run.started("a"), ["cancel a"]);
    assert_eq!(
        run.on(Event::CaptureCancelled {
            capture: "a".into()
        }),
        ["dropped a", "idle 0"]
    );
    assert_eq!(run.outcome(), Outcome::Cancelled);

    // The aborted start failed instead: it never owned the recorder, and is no error.
    run.press("b");
    run.on(Event::CancelCapture);
    assert_eq!(
        run.on(Event::StartFailed {
            capture: "b".into(),
            message: "aborted".into()
        }),
        ["dropped b", "idle 0"]
    );
    assert_eq!(run.outcome(), Outcome::Cancelled);
}

#[test]
fn a_refused_start_never_cancels_another_recorder() {
    let mut run = Run::default();
    run.press("a");
    assert_eq!(
        run.on(Event::StartFailed {
            capture: "a".into(),
            message: "Already recording".into()
        }),
        ["error Already recording", "dropped a", "idle 0"]
    );
    let status = run.state.status();
    assert_eq!(status.outcome, Outcome::Failed);
    assert_eq!(
        status.failure.map(|failure| failure.step),
        Some(Step::Start)
    );
}

#[test]
fn cancelling_everything_drops_every_dictation_and_removes_each_recording() {
    let mut run = Run::default();
    run.dictate("a");
    run.dictate("b");
    run.press("c");
    run.started("c");
    assert_eq!(run.on(Event::CancelAll), ["abort a", "abort b", "cancel c"]);
    assert_eq!(
        run.on(Event::CaptureCancelled {
            capture: "c".into()
        }),
        ["dropped c", "transcribing 2"]
    );
    // The transcript that was already on its way is not typed.
    assert_eq!(run.transcribed("a", "Do not insert this"), ["finish a"]);
    assert_eq!(run.finished("a", false), ["discard /tmp/a.wav"]);
    assert_eq!(run.discarded("a"), ["transcribing 1", "finish b"]);
    assert_eq!(run.finished("b", false), ["discard /tmp/b.wav"]);
    assert_eq!(run.discarded("b"), ["idle 0"]);
    assert!(
        run.finished
            .iter()
            .all(|job| job.cancelled && job.error == Some(DictationJobError::Cancelled))
    );
    assert_eq!(run.outcome(), Outcome::Cancelled);
}

#[test]
fn a_cancelled_step_that_fails_is_a_cancel_and_text_already_typed_stays_typed() {
    let mut run = Run::default();
    run.dictate("a");
    run.on(Event::CancelAll);
    assert_eq!(run.failed("a", error("aborted")), ["finish a"]);
    run.finished("a", true);

    run.dictate("b");
    run.transcribed("b", "Hello");
    run.refined("b", "Hello");
    run.on(Event::CancelAll);
    assert_eq!(run.inserted("b"), ["finish b"]);
    let typed = run.finished.last().unwrap();
    assert!(typed.inserted && typed.cancelled && typed.error.is_none());
    assert_eq!(run.outcome(), Outcome::Completed);
}

#[test]
fn each_step_that_fails_names_itself_and_the_queue_carries_on() {
    for (step, reach) in [
        (Step::Transcribe, 0),
        (Step::Transcribe, 1),
        (Step::Refine, 2),
        (Step::Insert, 3),
    ] {
        let mut run = Run::default();
        run.press("a");
        run.started("a");
        run.on(Event::Release);
        run.dictate("b");
        if reach > 0 {
            run.recorded("a");
        }
        if reach > 1 {
            run.transcribed("a", "Hello");
        }
        if reach > 2 {
            run.refined("a", "Hello.");
        }
        assert_eq!(run.failed("a", error("no")), ["error no", "finish a"]);
        let last = run.finished.last().unwrap();
        assert_eq!(
            last.final_text,
            ["", "", "Hello", "Hello."][reach],
            "what was heard stays recoverable"
        );
        // A stop that failed left no recording to discard.
        let mut ended = run.finished("a", false);
        if reach > 0 {
            assert_eq!(ended, ["discard /tmp/a.wav"]);
            ended = run.discarded("a");
        }
        assert_eq!(ended, ["transcribing 1", "transcribe b"]);
        let status = run.state.status();
        assert_eq!(status.failure.unwrap().step, step);
        run.complete("b", "Second.");
        assert_eq!(run.outcome(), Outcome::Completed);
        assert_eq!(run.state.status().failure, None);
    }
}

#[test]
fn a_recording_without_speech_never_reaches_a_model_and_ends_quietly() {
    let mut run = Run::default();
    run.press("a");
    run.started("a");
    run.on(Event::Release);
    let silent = Event::Recorded {
        job: "a".into(),
        recording: DictationRecording {
            silent: true,
            transcript: Some(said("Thank you.")),
            ..recording("a")
        },
    };
    assert_eq!(run.on(silent), ["finish a"]);
    run.finished("a", false);
    run.discarded("a");
    run.dictate("b");
    assert_eq!(run.transcribed("b", " \u{feff}\n"), ["finish b"]);
    assert_eq!(run.outcome(), Outcome::Cancelled);
    assert!(
        run.finished
            .iter()
            .all(|job| !job.cancelled && job.error.is_none() && job.final_text.is_empty())
    );
    // The model that heard nothing is still what transcribed it.
    assert_eq!(run.finished[1].model.as_deref(), Some("nova-3"));
}

#[test]
fn the_live_transcript_is_used_instead_of_transcribing_again() {
    let mut run = Run::default();
    run.press("a");
    run.started("a");
    run.on(Event::Release);
    let live = Event::Recorded {
        job: "a".into(),
        recording: DictationRecording {
            transcript: Some(said("Live words. ")),
            ..recording("a")
        },
    };
    assert_eq!(run.on(live), ["refine a: Live words."]);
    run.refined("a", "Live words.");
    run.inserted("a");
    assert_eq!(run.finished[0].transcribe_ms, None);
}

#[test]
fn a_recording_the_history_took_is_left_alone() {
    let mut run = Run::default();
    run.dictate("a");
    run.transcribed("a", "Hello");
    run.refined("a", "Hello");
    run.inserted("a");
    assert_eq!(run.finished("a", true), ["idle 0"]);
}

#[test]
fn a_new_dictation_starts_while_the_last_transcribes_and_both_go_in_as_they_were_made() {
    let mut run = Run::default();
    run.dictate("a");
    assert_eq!(run.press("b"), ["starting 1", "start b"]);
    run.started("b");
    run.transcribed("a", "First.");
    // The earlier text waits while the shortcut is held.
    assert!(run.refined("a", "First.").is_empty());
    assert_eq!(
        run.on(Event::Release),
        ["stop b", "transcribing 2", "insert a: First."]
    );
    assert!(run.recorded("b").is_empty(), "its turn has not come");
    run.inserted("a");
    run.finished("a", false);
    assert_eq!(run.discarded("a"), ["transcribing 1", "transcribe b"]);
    assert_eq!(
        run.complete("b", "Second."),
        [
            "refine b: Second.",
            "insert b: Second.",
            "finish b",
            "discard /tmp/b.wav",
            "idle 0"
        ]
    );
}

/// A finished text waited for the whole of the next dictation, though no key was held.
#[test]
fn a_ready_text_goes_in_while_the_next_dictation_records_hands_free() {
    let mut run = Run::default();
    run.dictate("a");
    run.on(Event::Press {
        press: Press {
            hands_free: true,
            ..press("b")
        },
    });
    run.transcribed("a", "First.");
    assert!(
        run.refined("a", "First.").is_empty(),
        "the start still reads the app in front"
    );
    assert_eq!(run.started("b"), ["recording 1", "insert a: First."]);
    run.inserted("a");
    run.finished("a", true);
    assert_eq!(run.state.status().phase, DictationPhase::Recording);

    // One locked by its double tap holds no key either.
    let mut run = Run::default();
    run.dictate("a");
    run.press("b");
    run.started("b");
    run.transcribed("a", "First.");
    assert!(run.refined("a", "First.").is_empty());
    assert_eq!(run.on(Event::HandsFree), ["insert a: First."]);
}

#[test]
fn cancelling_a_capture_never_touches_an_accepted_dictation() {
    let mut run = Run::default();
    run.dictate("a");
    run.press("b");
    run.started("b");
    run.transcribed("a", "Five minutes of thought.");
    run.refined("a", "Five minutes of thought.");
    assert_eq!(run.on(Event::CancelCapture), ["cancel b"]);
    assert_eq!(
        run.on(Event::CaptureCancelled {
            capture: "b".into()
        }),
        [
            "dropped b",
            "transcribing 1",
            "insert a: Five minutes of thought."
        ]
    );
    run.inserted("a");
    run.finished("a", true);
    assert_eq!(run.outcome(), Outcome::Completed);
}

/// Once the shortcut was released nothing stopped a dictation, however wrong.
#[test]
fn the_cancel_shortcut_drops_the_recording_first_then_the_dictations_newest_first() {
    let mut run = Run::default();
    let cancel = |run: &mut Run| run.on(Event::CancelLast);
    assert!(cancel(&mut run).is_empty());
    run.dictate("a");
    run.dictate("b");
    run.press("c");
    run.started("c");
    assert_eq!(cancel(&mut run), ["cancel c"]);
    run.on(Event::CaptureCancelled {
        capture: "c".into(),
    });
    // The one waiting its turn ends in it, and never reaches a model.
    assert_eq!(cancel(&mut run), ["abort b"]);
    assert!(run.cancellable);
    assert_eq!(cancel(&mut run), ["abort a"]);
    assert!(!run.cancellable, "Escape goes back to other apps");
    assert!(cancel(&mut run).is_empty());
    assert_eq!(
        run.failed("a", error("aborted")),
        ["finish a"],
        "a cancel is no error"
    );
    assert_eq!(run.finished("a", true), ["transcribing 1", "finish b"]);
    run.finished("b", true);
    assert_eq!(run.outcome(), Outcome::Cancelled);
    assert!(run.finished.iter().all(|job| {
        job.cancelled && job.keep_audio && !job.inserted && job.audio_path.is_some()
    }));
}

#[test]
fn the_cancel_shortcut_is_free_again_once_the_text_is_on_its_way_in() {
    let mut run = Run::default();
    run.press("a");
    run.started("a");
    assert!(!run.cancellable);
    run.on(Event::Release);
    assert!(run.cancellable);
    run.recorded("a");
    run.transcribed("a", "Hello");
    assert!(run.cancellable);
    // Cleaned up, but cancelled before its text went in.
    run.press("b");
    run.refined("a", "Hello");
    run.on(Event::CancelLast);
    assert!(run.cancellable, "that cancelled b, which was starting");
    run.on(Event::StartFailed {
        capture: "b".into(),
        message: "aborted".into(),
    });
    assert!(!run.cancellable);
    assert!(run.on(Event::CancelLast).is_empty());
    run.inserted("a");
    assert_eq!(run.finished("a", true), ["idle 0"]);
    assert_eq!(run.outcome(), Outcome::Completed);
}

#[test]
fn text_waits_while_insertions_are_paused_and_a_cancel_ends_the_wait() {
    let mut run = Run::default();
    let paused = |paused| Event::InsertionsPaused { paused };
    run.on(paused(true));
    run.dictate("a");
    run.transcribed("a", "Hello");
    assert!(run.refined("a", "Hello").is_empty());
    assert_eq!(run.on(paused(false)), ["insert a: Hello"]);
    run.inserted("a");
    run.finished("a", true);

    run.on(paused(true));
    run.dictate("b");
    run.transcribed("b", "Hello");
    run.refined("b", "Hello");
    assert_eq!(run.on(Event::CancelAll), ["abort b", "finish b"]);
}

/// A CLI waiting for the sixth one's text waited for good.
#[test]
fn a_sixth_waiting_dictation_is_refused_before_the_microphone_opens() {
    let mut run = Run::default();
    for id in ["a", "b", "c", "d", "e"] {
        run.dictate(id);
    }
    assert_eq!(run.press("f"), ["too many", "dropped f"]);
    assert_eq!(run.state.status().jobs, ["a", "b", "c", "d", "e"]);
    for id in ["a", "b", "c", "d", "e"] {
        run.complete(id, "Queued.");
    }
    assert_eq!(run.finished.iter().filter(|job| job.inserted).count(), 5);
}

#[test]
fn commands_answer_whether_they_changed_anything_from_the_state_as_it_is() {
    let mut run = Run::default();
    let mut control = |command, id: &str| {
        run.on(Event::Control {
            command,
            press: press(id),
        })
    };
    assert_eq!(control(Command::Stop, "x"), ["answer false"]);
    assert_eq!(control(Command::Cancel, "x"), ["answer false"]);
    assert_eq!(
        control(Command::Toggle, "a"),
        ["starting 0", "start a", "answer true"]
    );
    assert_eq!(control(Command::Start, "x"), ["answer false"]);
    // A toggle sent before the first one's microphone opened stops it all the same.
    assert_eq!(control(Command::Toggle, "x"), ["answer true"]);
    assert_eq!(
        control(Command::Cancel, "x"),
        ["abort start a", "answer true"]
    );
}

#[test]
fn a_heard_ending_stops_only_the_hands_free_capture_it_was_heard_in() {
    let heard = |capture: &str, phrase: Option<&str>| Event::EndHeard {
        capture: capture.into(),
        phrase: phrase.map(|phrase| StopPhrase {
            phrase: Some(phrase.into()),
            ..StopPhrase::default()
        }),
    };
    let mut run = Run::default();
    run.press("a");
    run.started("a");
    assert!(run.on(heard("a", Some("stop"))).is_empty(), "held");
    run.on(Event::HandsFree);
    assert!(
        run.on(heard("z", Some("stop"))).is_empty(),
        "an earlier one"
    );
    assert_eq!(
        run.on(heard("a", Some("stop"))),
        ["stop a on stop", "transcribing 1"]
    );
    // Locked while it was still starting, and ended by a silence.
    run.press("b");
    run.on(Event::HandsFree);
    run.started("b");
    assert_eq!(run.on(heard("b", None)), ["stop b", "transcribing 2"]);
}

#[test]
fn abandoning_a_request_cancels_its_capture_but_not_the_dictation_it_became() {
    let abandon = |capture: &str| Event::Abandon {
        capture: capture.into(),
    };
    let mut run = Run::default();
    run.press("a");
    run.started("a");
    assert!(run.on(abandon("z")).is_empty());
    assert_eq!(run.on(abandon("a")), ["cancel a"]);
    run.on(Event::CaptureCancelled {
        capture: "a".into(),
    });
    run.dictate("b");
    assert!(run.on(abandon("b")).is_empty());
}

#[test]
fn late_and_repeated_answers_change_nothing() {
    let mut run = Run::default();
    run.dictate("a");
    run.complete("a", "Hello");
    let before = run.state.clone();
    assert!(run.started("a").is_empty());
    assert!(run.recorded("a").is_empty());
    assert!(run.transcribed("a", "Hello").is_empty());
    assert!(run.inserted("a").is_empty());
    assert!(run.finished("a", false).is_empty());
    assert!(run.discarded("a").is_empty());
    assert_eq!(run.state, before);
}

/// The window that ran them reloaded: nothing would ever answer, and no dictation could start.
#[test]
fn a_new_executor_starts_afresh_and_gets_back_what_was_under_way() {
    let mut run = Run::default();
    run.dictate("a");
    run.on(Event::Targeted {
        capture: "a".into(),
        app: None,
    });
    run.press("b");
    run.started("b");
    let (state, orphans) = attach(run.state);
    assert_eq!(state, State::default());
    assert_eq!(
        orphans
            .iter()
            .map(|orphan| (
                orphan.id.as_str(),
                orphan.recording.is_some(),
                orphan.targeted
            ))
            .collect::<Vec<_>>(),
        [("a", true, true), ("b", false, false)]
    );
}
