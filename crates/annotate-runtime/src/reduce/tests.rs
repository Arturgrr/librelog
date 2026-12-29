use std::collections::VecDeque;

use super::*;
use crate::types::{EnginePhase, Word};

type Answers<T> = VecDeque<Result<T, Failure>>;

fn stopped() -> Stopped {
    Stopped {
        id: "annotation-1".into(),
        audio_path: Some("/data/annotation-1/audio.wav".into()),
    }
}

fn finalized() -> Finalized {
    Finalized {
        id: "annotation-1".into(),
        summary: "# Annotation\n\n1. Look here.".into(),
        contact_sheet: "/data/annotation-1/contact-sheet.png".into(),
    }
}

fn words() -> Option<Transcript> {
    let word = Word {
        start_ms: 100,
        end_ms: 400,
        text: " Look here.".into(),
    };
    Transcript::new(Some("deepgram".into()), None, vec![word])
}

fn at(phase: EnginePhase, stopped: Option<Stopped>) -> EngineStatus {
    EngineStatus { phase, stopped }
}

fn disk_full() -> Failure {
    Failure::Error("disk full".into())
}

fn request() -> Request {
    Request {
        id: "ask".into(),
        message: "Show the bug".into(),
        from: None,
    }
}

/// Carries the effects out at once, each as its queue says or else as it goes when all is well,
/// except those named in `held`, which stay in `waiting`.
struct Run {
    runtime: Runtime,
    access: VecDeque<ScreenAccess>,
    microphone: bool,
    starts: Answers<bool>,
    stops: Answers<Stopped>,
    transcripts: Answers<Option<Transcript>>,
    finalizes: Answers<Finalized>,
    status: EngineStatus,
    latest: Option<Finalized>,
    held: Vec<&'static str>,
    waiting: Vec<Effect>,
    done: Vec<Effect>,
}

impl Default for Run {
    fn default() -> Self {
        let mut run = Self {
            runtime: Runtime::default(),
            access: VecDeque::new(),
            microphone: true,
            starts: VecDeque::new(),
            stops: VecDeque::new(),
            transcripts: VecDeque::new(),
            finalizes: VecDeque::new(),
            status: at(EnginePhase::Idle, None),
            latest: Some(finalized()),
            held: Vec::new(),
            waiting: Vec::new(),
            done: Vec::new(),
        };
        run.options(|_| {});
        run
    }
}

fn name(effect: &Effect) -> &'static str {
    match effect {
        Effect::Start { .. } => "start",
        Effect::Stop { .. } => "stop",
        Effect::Transcribe { .. } => "transcribe",
        Effect::Finalize { .. } => "finalize",
        Effect::Status { .. } => "status",
        Effect::Latest { .. } => "latest",
        Effect::Insert { .. } => "insert",
        Effect::Wait {
            ms: PASTE_WAIT_MS, ..
        } => "paste wait",
        Effect::Wait { .. } => "wait",
        Effect::HoldModel => "hold",
        Effect::ReleaseModel => "release",
        Effect::Cancel => "cancel",
        Effect::RequestScreenRecording { .. } => "request screen",
        Effect::ImportVideo { .. } => "import",
        _ => "other",
    }
}

impl Run {
    fn options(&mut self, change: impl FnOnce(&mut Options)) {
        let mut options = Options {
            available: true,
            enabled: true,
            privacy_mode: false,
            picks_first: false,
        };
        change(&mut options);
        self.on(Event::Options(options));
    }

    fn on(&mut self, event: Event) {
        let mut events = VecDeque::from([event]);
        while let Some(event) = events.pop_front() {
            for effect in self.runtime.dispatch(event) {
                self.done.push(effect.clone());
                if self.held.contains(&name(&effect)) {
                    self.waiting.push(effect);
                } else {
                    events.extend(self.answer(effect));
                }
            }
        }
    }

    /// Carries out what was held.
    fn let_go(&mut self, held: &'static str) {
        self.held.retain(|name| *name != held);
        let (now, later) = std::mem::take(&mut self.waiting)
            .into_iter()
            .partition(|effect| name(effect) == held);
        self.waiting = later;
        for effect in now {
            if let Some(event) = self.answer(effect) {
                self.on(event);
            }
        }
    }

    fn answer(&mut self, effect: Effect) -> Option<Event> {
        let (step, answer) = match effect {
            Effect::ProbeScreenRecording { step } | Effect::RequestScreenRecording { step } => {
                let access = self.access.pop_front().unwrap_or(ScreenAccess::Granted);
                (step, Ok(Event::ScreenRecording { step, access }))
            }
            Effect::CheckMicrophone { step } => {
                let allowed = self.microphone;
                (step, Ok(Event::Microphone { step, allowed }))
            }
            Effect::Start { step, narrate } => {
                let started = self.starts.pop_front().unwrap_or(Ok(narrate));
                (
                    step,
                    started.map(|narration| Event::Started { step, narration }),
                )
            }
            Effect::Stop { step } | Effect::ImportVideo { step, .. } => {
                let answer = self.stops.pop_front().unwrap_or(Ok(stopped()));
                (step, answer.map(|stopped| Event::Stopped { step, stopped }))
            }
            Effect::Transcribe { step, .. } => {
                let heard = self.transcripts.pop_front().unwrap_or(Ok(words()));
                (
                    step,
                    heard.map(|transcript| Event::Transcribed { step, transcript }),
                )
            }
            Effect::Finalize { step, .. } => {
                let answer = self.finalizes.pop_front().unwrap_or(Ok(finalized()));
                (
                    step,
                    answer.map(|finalized| Event::Finalized { step, finalized }),
                )
            }
            Effect::Copy { step, .. } => (step, Ok(Event::Copied { step })),
            Effect::Status { step } => {
                let status = self.status.clone();
                (step, Ok(Event::Status { step, status }))
            }
            Effect::Latest { step } => {
                let finalized = self.latest.clone();
                (step, Ok(Event::Latest { step, finalized }))
            }
            Effect::Insert { step, .. } => (step, Ok(Event::Inserted { step })),
            Effect::Wait { step, .. } => (step, Ok(Event::Waited { step })),
            _ => return None,
        };
        Some(answer.unwrap_or_else(|failure| Event::StepFailed { step, failure }))
    }

    fn phase(&self) -> Phase {
        self.runtime.state().phase()
    }

    fn count(&self, named: &str) -> usize {
        self.done
            .iter()
            .filter(|effect| name(effect) == named)
            .count()
    }

    fn notices(&self) -> Vec<Notice> {
        self.done
            .iter()
            .filter_map(|effect| match effect {
                Effect::Notify(notice) => Some(notice.clone()),
                _ => None,
            })
            .collect()
    }

    fn inserted(&self) -> Vec<String> {
        self.done
            .iter()
            .filter_map(|effect| match effect {
                Effect::Insert { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    /// With what words each finalize was asked.
    fn finalized(&self) -> Vec<Option<Transcript>> {
        self.done
            .iter()
            .filter_map(|effect| match effect {
                Effect::Finalize { transcript, .. } => Some(transcript.clone()),
                _ => None,
            })
            .collect()
    }

    fn model(&self) -> Vec<&'static str> {
        let names = self.done.iter().map(name);
        names
            .filter(|name| matches!(*name, "hold" | "release"))
            .collect()
    }

    fn is_ready(&self) -> bool {
        self.done
            .iter()
            .any(|effect| matches!(effect, Effect::Ready { .. }))
    }

    fn reports(&self) -> Vec<RequestState> {
        self.done
            .iter()
            .filter_map(|effect| match effect {
                Effect::Report { state, .. } => Some(state.clone()),
                _ => None,
            })
            .collect()
    }
}

fn pieces() -> [String; 2] {
    [
        shell_escape_path(&finalized().contact_sheet),
        finalized().summary,
    ]
}

#[test]
fn records_transcribes_finalizes_and_leaves_the_summary_on_the_clipboard() {
    let mut run = Run::default();
    run.on(Event::Start);
    assert_eq!(run.phase(), Phase::Recording);
    assert_eq!(run.done.last(), Some(&Effect::SetRecording(true)));

    run.on(Event::Stop);
    assert_eq!(run.finalized(), [words()]);
    assert!(run.done.iter().any(|effect| matches!(
        effect,
        Effect::Copy { text, .. } if *text == finalized().summary
    )));
    assert!(run.done.contains(&Effect::Ready {
        finalized: finalized(),
        asked: false,
    }));
    assert_eq!(run.phase(), Phase::Idle);
    assert_eq!(run.done.last(), Some(&Effect::SetRecording(false)));
}

#[test]
fn makes_an_annotation_of_a_ready_video_and_not_while_another_is_under_way() {
    let mut run = Run::default();
    let video = Video {
        path: "/videos/bug.mp4".into(),
        clicks: Vec::new(),
    };
    run.on(Event::ImportVideo(video.clone()));
    assert_eq!(run.finalized().len(), 1);
    assert!(run.is_ready());
    assert_eq!(run.phase(), Phase::Idle);

    let not_a_video = Failure::Error("Not a video".into());
    run.stops.push_back(Err(not_a_video.clone()));
    run.on(Event::ImportVideo(video.clone()));
    assert_eq!(run.notices(), [Notice::Failed(not_a_video)]);
    assert_eq!(run.phase(), Phase::Idle);
    assert_eq!(run.model(), ["hold", "release", "hold", "release"]);

    run.on(Event::Start);
    run.on(Event::ImportVideo(video));
    assert_eq!(run.notices().last(), Some(&Notice::Busy));
    assert_eq!(run.count("import"), 2);
}

#[test]
fn holds_the_local_model_from_the_start_until_the_annotation_is_finalized() {
    let mut run = Run {
        held: vec!["transcribe"],
        ..Run::default()
    };
    run.on(Event::Start);
    run.on(Event::Stop);
    assert_eq!(run.model(), ["hold"]);
    run.let_go("transcribe");
    assert_eq!(run.model(), ["hold", "release"]);

    run.on(Event::Start);
    run.on(Event::Discarded);
    assert_eq!(run.model(), ["hold", "release", "hold", "release"]);
    assert_eq!(run.phase(), Phase::Idle);
}

#[test]
fn asks_for_screen_recording_once_and_stops_at_a_denial_or_a_needed_relaunch() {
    use ScreenAccess::*;
    for (access, asks, notice) in [
        (
            vec![NotDetermined, Denied],
            1,
            Notice::ScreenRecordingDenied,
        ),
        (
            vec![NotDetermined, NotDetermined],
            1,
            Notice::ScreenRecordingDenied,
        ),
        (vec![NeedsRestart], 0, Notice::NeedsRestart),
    ] {
        let mut run = Run {
            access: access.into(),
            ..Run::default()
        };
        run.on(Event::Start);
        assert_eq!(run.count("request screen"), asks);
        assert_eq!(run.notices(), [notice]);
        assert_eq!(run.count("start"), 0);
        assert_eq!(run.phase(), Phase::Idle);
    }
}

#[test]
fn records_the_screen_without_narration_when_the_microphone_is_denied_or_fails() {
    let mut denied = Run {
        microphone: false,
        ..Run::default()
    };
    denied.on(Event::Start);
    assert!(
        denied
            .done
            .iter()
            .any(|effect| matches!(effect, Effect::Start { narrate: false, .. }))
    );
    assert_eq!(denied.notices(), [Notice::MicrophoneDenied]);
    assert_eq!(denied.phase(), Phase::Recording);

    let mut failed = Run {
        starts: [Ok(false)].into(),
        ..Run::default()
    };
    failed.on(Event::Start);
    assert_eq!(failed.notices(), [Notice::NarrationLost]);
    // It opens again while the screen records.
    failed.on(Event::Narration { heard: true });
    assert_eq!(
        failed.notices(),
        [Notice::NarrationLost, Notice::NarrationBack]
    );
    assert_eq!(failed.phase(), Phase::Recording);
}

#[test]
fn finalizes_without_words_when_transcription_fails_or_nothing_was_said() {
    let no_provider = Failure::Error("no provider".into());
    for (failure, notices) in [
        (
            no_provider.clone(),
            vec![Notice::TranscriptionFailed(no_provider)],
        ),
        (Failure::NoSpeech, vec![]),
    ] {
        let mut run = Run {
            transcripts: [Err(failure)].into(),
            ..Run::default()
        };
        run.on(Event::Start);
        run.on(Event::Stop);
        assert_eq!(run.notices(), notices);
        assert_eq!(run.finalized(), [None]);
        assert!(run.is_ready());
        assert_eq!(run.phase(), Phase::Idle);
    }
}

#[test]
fn finalizes_a_recording_the_capsule_or_the_cap_stopped_once() {
    // The shortcut's stop lost the race to the capsule's, whose event comes before or after it.
    let mut after = Run {
        stops: [Err(Failure::NotRecording)].into(),
        ..Run::default()
    };
    after.on(Event::Start);
    after.on(Event::Stop);
    after.on(Event::Ended(stopped()));
    assert_eq!(after.count("finalize"), 1);

    let mut before = Run {
        stops: [Err(Failure::NotRecording)].into(),
        held: vec!["stop", "transcribe"],
        ..Run::default()
    };
    before.on(Event::Start);
    before.on(Event::Stop);
    before.on(Event::Ended(stopped()));
    before.let_go("stop");
    before.on(Event::Ended(stopped()));
    assert_eq!(before.phase(), Phase::Transcribing);
    before.let_go("transcribe");
    assert_eq!(before.count("finalize"), 1);
    for run in [after, before] {
        assert_eq!(run.notices(), []);
        assert_eq!(run.phase(), Phase::Idle);
    }
}

#[test]
fn returns_to_idle_when_finalizing_fails() {
    let mut run = Run {
        finalizes: [Err(disk_full())].into(),
        ..Run::default()
    };
    run.on(Event::Start);
    run.on(Event::Stop);
    assert_eq!(run.notices(), [Notice::Failed(disk_full())]);
    assert_eq!(run.phase(), Phase::Idle);
}

#[test]
fn retries_a_failed_finalize_once_with_the_same_words() {
    let kept = at(EnginePhase::Finishing, Some(stopped()));
    let mut run = Run {
        finalizes: [Err(disk_full())].into(),
        status: kept.clone(),
        ..Run::default()
    };
    run.on(Event::Start);
    run.on(Event::Stop);
    assert_eq!(run.finalized(), [words(), words()]);
    assert_eq!(run.count("transcribe"), 1);
    assert_eq!(run.notices(), []);
    assert!(run.is_ready());

    let mut twice = Run {
        finalizes: [Err(disk_full()), Err(disk_full())].into(),
        status: kept,
        ..Run::default()
    };
    twice.on(Event::Start);
    twice.on(Event::Stop);
    assert_eq!(twice.count("finalize"), 2);
    assert_eq!(twice.notices(), [Notice::Failed(disk_full())]);
    assert_eq!(twice.phase(), Phase::Idle);
}

#[test]
fn pastes_the_contact_sheets_path_pauses_then_the_summary() {
    let mut run = Run::default();
    run.on(Event::PasteLast);
    let pasted: Vec<_> = run
        .done
        .iter()
        .filter(|effect| matches!(name(effect), "insert" | "wait"))
        .collect();
    assert!(matches!(
        pasted[..],
        [
            Effect::Insert { .. },
            Effect::Wait {
                ms: PASTE_GAP_MS,
                ..
            },
            Effect::Insert { .. },
        ]
    ));
    assert_eq!(run.inserted(), pieces());
    assert_eq!(run.done.last(), Some(&Effect::Pasted(finalized())));

    run.latest = None;
    run.on(Event::PasteLast);
    assert_eq!(run.notices(), [Notice::NothingToPaste]);
}

#[test]
fn pastes_the_annotation_being_prepared_once_it_is_ready_never_the_one_before() {
    let mut run = Run {
        held: vec!["transcribe", "paste wait"],
        ..Run::default()
    };
    run.on(Event::Start);
    run.on(Event::Stop);
    run.on(Event::PasteLast);
    assert_eq!(run.count("insert"), 0);
    run.let_go("transcribe");
    assert_eq!(run.count("latest"), 0);
    assert_eq!(run.inserted(), pieces());
    // The wait that nobody waits for any more.
    run.let_go("paste wait");
    assert_eq!(run.notices(), []);
}

#[test]
fn a_paste_waits_for_one_stopped_while_it_asked() {
    let mut run = Run {
        held: vec!["status", "transcribe", "paste wait"],
        ..Run::default()
    };
    run.on(Event::Start);
    run.on(Event::PasteLast);
    run.on(Event::Stop);
    run.let_go("status");
    run.let_go("transcribe");
    assert_eq!(run.count("latest"), 0);
    assert_eq!(run.inserted(), pieces());
}

#[test]
fn a_paste_ends_quietly_when_the_annotation_it_waits_for_is_discarded() {
    let mut run = Run {
        held: vec!["transcribe", "paste wait"],
        ..Run::default()
    };
    run.on(Event::Start);
    run.on(Event::Stop);
    run.on(Event::PasteLast);
    run.on(Event::Discarded);
    run.let_go("transcribe");
    run.let_go("paste wait");
    assert_eq!((run.count("insert"), run.count("finalize")), (0, 0));
    assert_eq!(run.notices(), []);
    assert_eq!(run.phase(), Phase::Idle);
}

#[test]
fn prepares_and_pastes_an_annotation_stopped_without_this_knowing() {
    let mut run = Run {
        status: at(EnginePhase::Finishing, Some(stopped())),
        held: vec!["paste wait"],
        ..Run::default()
    };
    run.on(Event::PasteLast);
    assert_eq!(run.count("transcribe"), 1);
    assert_eq!(run.count("finalize"), 1);
    assert_eq!(run.count("latest"), 0);
    assert_eq!(run.inserted(), pieces());
}

#[test]
fn says_the_annotation_is_still_being_prepared_when_it_takes_too_long() {
    // The capsule's stop: the engine finishes it before its event arrives.
    let mut run = Run {
        status: at(EnginePhase::Finishing, None),
        ..Run::default()
    };
    run.on(Event::Start);
    run.on(Event::PasteLast);
    assert_eq!(run.count("paste wait"), 1);
    assert_eq!(run.notices(), [Notice::StillPreparing]);
    assert_eq!((run.count("latest"), run.count("insert")), (0, 0));
}

#[test]
fn stops_a_recording_whose_stop_was_pressed_while_it_was_starting() {
    let mut run = Run {
        held: vec!["start"],
        ..Run::default()
    };
    run.on(Event::Start);
    run.on(Event::Stop);
    assert_eq!(run.count("stop"), 0);
    run.let_go("start");
    assert_eq!((run.count("stop"), run.count("finalize")), (1, 1));
    assert_eq!(run.phase(), Phase::Idle);
}

#[test]
fn takes_the_selector_down_when_the_shortcut_is_pressed_again_while_picking() {
    let mut run = Run {
        starts: [Err(Failure::Cancelled)].into(),
        held: vec!["start"],
        ..Run::default()
    };
    run.options(|options| options.picks_first = true);
    run.on(Event::Start);
    run.on(Event::Start);
    assert_eq!(run.count("cancel"), 1);
    run.let_go("start");
    assert_eq!(run.notices(), []);
    assert_eq!(run.model(), ["hold", "release"]);
    assert_eq!(run.phase(), Phase::Idle);
}

#[test]
fn goes_back_to_idle_quietly_when_the_stop_finds_nothing_recording() {
    for failure in [Failure::NotRecording, Failure::Cancelled] {
        let mut run = Run {
            stops: [Err(failure)].into(),
            ..Run::default()
        };
        run.on(Event::Start);
        run.on(Event::Stop);
        assert_eq!(run.notices(), []);
        assert_eq!(run.phase(), Phase::Idle);
    }
}

#[test]
fn waits_for_a_local_transcription_that_is_busy_and_gives_up_in_the_end() {
    let busy = || Err(Failure::TranscriptionBusy);
    let mut run = Run {
        transcripts: [busy(), busy()].into(),
        ..Run::default()
    };
    run.on(Event::Start);
    run.on(Event::Stop);
    assert!(run.done.iter().any(|effect| matches!(
        effect,
        Effect::Wait {
            ms: BUSY_RETRY_MS,
            ..
        }
    )));
    assert_eq!(run.notices(), [Notice::TranscriptionWaiting]);
    assert_eq!(run.finalized(), [words()]);

    let mut never = Run {
        transcripts: std::iter::repeat_with(busy).take(20).collect(),
        ..Run::default()
    };
    never.on(Event::Start);
    never.on(Event::Stop);
    assert_eq!(never.count("transcribe"), 7);
    assert_eq!(
        never.notices(),
        [
            Notice::TranscriptionWaiting,
            Notice::TranscriptionFailed(Failure::TranscriptionBusy),
        ]
    );
    assert_eq!(never.finalized(), [None]);
    assert_eq!(never.phase(), Phase::Idle);
}

#[test]
fn takes_up_what_the_engine_was_doing() {
    let mut recording = Run {
        status: at(EnginePhase::Recording, None),
        ..Run::default()
    };
    recording.on(Event::Recover);
    assert_eq!(recording.phase(), Phase::Recording);

    let mut finishing = Run {
        status: at(EnginePhase::Finishing, Some(stopped())),
        ..Run::default()
    };
    finishing.on(Event::Recover);
    assert!(finishing.is_ready());

    // A press while the engine is asked is not undone by its answer.
    let mut pressed = Run {
        held: vec!["status"],
        ..Run::default()
    };
    pressed.on(Event::Recover);
    pressed.on(Event::Start);
    pressed.let_go("status");
    assert_eq!(pressed.phase(), Phase::Recording);
}

#[test]
fn a_recording_discarded_before_its_start_is_answered_does_not_stay_recording() {
    let mut run = Run {
        held: vec!["start"],
        ..Run::default()
    };
    run.on(Event::Start);
    run.on(Event::Discarded);
    run.let_go("start");
    assert_eq!(run.phase(), Phase::Idle);
    assert_eq!(run.model(), ["hold", "release"]);
}

#[test]
fn a_failure_to_end_the_recording_is_told_and_leaves_it_idle() {
    let mut run = Run::default();
    run.on(Event::Start);
    run.on(Event::Failed(disk_full()));
    assert_eq!(run.notices(), [Notice::Failed(disk_full())]);
    assert_eq!(run.phase(), Phase::Idle);
}

#[test]
fn draws_only_while_it_records() {
    let mut run = Run::default();
    run.on(Event::Ink(true));
    run.on(Event::Pen);
    run.on(Event::Start);
    let before = run.done.len();
    run.on(Event::Ink(true));
    run.on(Event::Ink(false));
    run.on(Event::Pen);
    assert_eq!(
        run.done[before..],
        [
            Effect::SetInk(true),
            Effect::SetInk(false),
            Effect::TogglePen
        ]
    );
    assert!(!run.done[..before].contains(&Effect::TogglePen));
}

#[test]
fn nothing_records_in_privacy_mode() {
    let mut run = Run::default();
    run.options(|options| options.privacy_mode = true);
    run.on(Event::Start);
    run.on(Event::ImportVideo(Video {
        path: "/videos/bug.mp4".into(),
        clicks: Vec::new(),
    }));
    assert_eq!(run.notices(), [Notice::PrivacyMode, Notice::PrivacyMode]);
    assert_eq!((run.count("start"), run.count("import")), (0, 0));
    assert_eq!(run.phase(), Phase::Idle);
}

#[test]
fn the_annotation_made_after_an_agent_asked_answers_it() {
    let mut run = Run::default();
    run.held.push("wait");
    run.on(Event::Asked(request()));
    run.on(Event::Toggle);
    run.on(Event::Toggle);
    assert_eq!(
        run.reports(),
        [
            RequestState::Recording,
            RequestState::Preparing,
            RequestState::Done {
                annotation: "annotation-1".into()
            },
        ]
    );
    assert!(run.done.contains(&Effect::Ready {
        finalized: finalized(),
        asked: true,
    }));

    let mut failed = Run {
        finalizes: [Err(disk_full())].into(),
        held: vec!["wait"],
        ..Run::default()
    };
    failed.on(Event::Asked(request()));
    failed.on(Event::Start);
    failed.on(Event::Stop);
    let reason = Refusal::Failed(disk_full());
    assert_eq!(
        failed.reports().last(),
        Some(&RequestState::Failed { reason })
    );
    assert_eq!(failed.runtime.state().request(), None);
}

#[test]
fn keeps_running_after_it_is_turned_off_until_it_is_idle() {
    assert!(runs(true, Phase::Idle));
    assert!(runs(false, Phase::Recording));
    assert!(runs(false, Phase::Transcribing));
    assert!(!runs(false, Phase::Idle));
}
