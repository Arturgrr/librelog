//! Random dictations through [`reduce`], checked against what must always hold, and written to
//! `vectors.jsonl`, which the desktop app's tests replay through their stand-in for this crate.
//!
//! After a deliberate change of behavior, rewrite them with
//! `UPDATE_VECTORS=1 cargo test -p dictation-runtime --test vectors`.

use anlg_dictation_core::StopPhrase;
use dictation_runtime::{
    DictationControlCommand as Command, DictationEffect as Effect, DictationEvent as Event,
    DictationKind as Kind, DictationPhase as Phase, DictationRecording, DictationTranscript,
    MAX_PENDING_JOBS, Press, State, StepFailure, reduce,
};

struct Random(u64);

impl Random {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) % limit
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len() as u64) as usize]
    }
}

fn transcript(random: &mut Random) -> DictationTranscript {
    DictationTranscript {
        text: random.pick(&["Hi", " Hi ", "Oi.", "", " "]).into(),
        provider: Some("p".into()),
        model: None,
        language: None,
    }
}

fn failure(random: &mut Random) -> StepFailure {
    match random.below(3) {
        0 => StepFailure::NothingHeard,
        _ => StepFailure::Error {
            message: "no".into(),
        },
    }
}

fn press(random: &mut Random, made: &mut u32) -> Press {
    *made += 1;
    Press {
        id: made.to_string(),
        created_at: String::new(),
        kind: random.pick(&[Kind::Dictation, Kind::Dictation, Kind::Raw, Kind::Memo]),
        hands_free: random.below(2) == 0,
        by_shortcut: random.below(3) > 0,
    }
}

/// How an executor answers `effect`; none for one that has no answer.
fn answer(random: &mut Random, effect: Effect) -> Option<Event> {
    let fails = random.below(6) == 0;
    Some(match effect {
        Effect::Start { press } if fails => Event::StartFailed {
            capture: press.id,
            message: "no".into(),
        },
        Effect::Start { press } => Event::Started { capture: press.id },
        Effect::CancelRecording { capture } => Event::CaptureCancelled { capture },
        Effect::Stop { job, .. }
        | Effect::Transcribe { job, .. }
        | Effect::Refine { job, .. }
        | Effect::Insert { job, .. }
            if fails =>
        {
            Event::StepFailed {
                job,
                failure: failure(random),
            }
        }
        Effect::Stop { job, .. } => Event::Recorded {
            recording: DictationRecording {
                file_path: format!("/{job}"),
                duration_ms: 9,
                transcript: (random.below(3) == 0).then(|| transcript(random)),
                silent: random.below(8) == 0,
            },
            job,
        },
        Effect::Transcribe { job, .. } => Event::Transcribed {
            job,
            transcript: transcript(random),
            ms: Some(1),
        },
        Effect::Refine { job, text, .. } => Event::Refined {
            job,
            text: random.pick(&[text.as_str(), "Better", " "]).into(),
            edit: random.below(4) == 0,
            ms: Some(2),
        },
        Effect::Insert { job, .. } => Event::Inserted {
            job,
            text: random.pick(&[None, Some("Typed")]).map(Into::into),
        },
        Effect::Finish { dictation } => Event::Finished {
            job: dictation.id,
            claimed_audio: random.below(2) == 0,
        },
        Effect::Discard { job, .. } => Event::Discarded { job },
        _ => return None,
    })
}

fn asked(random: &mut Random, made: &mut u32) -> Event {
    let latest = made.to_string();
    match random.below(22) {
        0..=5 => Event::Press {
            press: press(random, made),
        },
        6..=8 => Event::Control {
            command: random.pick(&[
                Command::Start,
                Command::Stop,
                Command::Toggle,
                Command::Cancel,
            ]),
            press: press(random, made),
        },
        9..=12 => Event::Release,
        13 => Event::HandsFree,
        14 => Event::EndHeard {
            capture: latest,
            phrase: (random.below(2) == 0).then(StopPhrase::default),
        },
        15 => Event::CancelCapture,
        20 | 21 => Event::CancelLast,
        16 => Event::Abandon { capture: latest },
        17 => Event::CancelAll,
        18 => Event::InsertionsPaused { paused: true },
        _ => Event::InsertionsPaused { paused: false },
    }
}

fn walk(seed: u64, steps: usize) -> Vec<(Event, Vec<Effect>)> {
    let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut state = State::default();
    let mut made = 0;
    let mut unanswered: Vec<Effect> = Vec::new();
    let mut accepted = Vec::new();
    let mut finished = Vec::new();
    let mut held = false;
    let mut steps_taken = Vec::new();
    let mut take = |state: &mut State, unanswered: &mut Vec<Effect>, event: Event| {
        if let Event::HandsFree = &event {
            held = false;
        }
        let (next, effects) = reduce(std::mem::take(state), event.clone());
        *state = next;
        for effect in &effects {
            match effect {
                Effect::Stop { job, .. } => accepted.push(job.clone()),
                Effect::Start { press } => held = !press.hands_free,
                Effect::Finish { dictation } => finished.push(dictation.id.clone()),
                Effect::Insert { .. } => assert!(
                    state.status().capture.is_none() || !held,
                    "typed while a capture was held"
                ),
                _ => {}
            }
        }
        let status = state.status();
        assert!(status.jobs.len() <= MAX_PENDING_JOBS);
        // A window shows what the last status said, so it must be the state.
        if let Some(Effect::Status { status: told }) = effects
            .iter()
            .rfind(|effect| matches!(effect, Effect::Status { .. }))
        {
            assert_eq!(told.jobs, status.jobs);
            assert_eq!(told.capture, status.capture);
            assert_eq!(told.phase, status.phase);
        }
        unanswered.extend(effects.iter().cloned());
        steps_taken.push((event, effects));
    };
    for _ in 0..steps {
        let event = if !unanswered.is_empty() && random.below(5) < 3 {
            let index = random.below(unanswered.len() as u64) as usize;
            let effect = unanswered.remove(index);
            answer(&mut random, effect)
        } else {
            Some(asked(&mut random, &mut made))
        };
        if let Some(event) = event {
            take(&mut state, &mut unanswered, event);
        }
    }
    // Whatever happened, answering what is still open brings it back to rest.
    take(
        &mut state,
        &mut unanswered,
        Event::InsertionsPaused { paused: false },
    );
    take(&mut state, &mut unanswered, Event::CancelCapture);
    while !unanswered.is_empty() {
        let effect = unanswered.remove(0);
        if let Some(event) = answer(&mut random, effect) {
            let stop = matches!(event, Event::Started { .. });
            take(&mut state, &mut unanswered, event);
            if stop {
                take(&mut state, &mut unanswered, Event::Release);
            }
        }
    }
    assert_eq!(state.status().phase, Phase::Idle, "seed {seed}");
    assert_eq!(accepted, finished, "each dictation ends once, in order");
    steps_taken
}

#[test]
fn every_dictation_ends_once_in_order_whatever_happens() {
    for seed in 1..=3_000 {
        walk(seed, 80);
    }
}

#[test]
fn the_vectors_other_front_ends_test_against_are_current() {
    let walks: usize = std::env::var("VECTOR_WALKS")
        .ok()
        .and_then(|walks| walks.parse().ok())
        // The 32nd inserts one dictation while the next records.
        .unwrap_or(32);
    let mut vectors = String::new();
    for seed in 1..=walks as u64 {
        let steps = walk(seed, 30);
        vectors.push_str(&serde_json::to_string(&steps).unwrap());
        vectors.push('\n');
    }
    let path = std::env::var("VECTORS_FILE")
        .unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/tests/vectors.jsonl").into());
    if std::env::var_os("UPDATE_VECTORS").is_some() {
        std::fs::write(&path, &vectors).unwrap();
    }
    let written = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        written.replace("\r\n", "\n") == vectors,
        "vectors.jsonl is out of date; see this file's comment"
    );
}
