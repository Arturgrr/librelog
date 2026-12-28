//! Random tasks through [`reduce`], checked against what must always hold, and written to
//! `vectors.jsonl`, which the desktop app's tests replay through their stand-in for this crate.
//!
//! After a deliberate change of behavior, rewrite them with
//! `UPDATE_VECTORS=1 cargo test -p ai-task-runtime --test vectors`.

use std::collections::HashSet;

use ai_task_runtime::{
    AiTaskEffect as Effect, AiTaskEvent as Event, AiTaskFailure as Failure, AiTaskModel,
    AiTaskStatus as Status, AiTaskStep as Step, State, reduce,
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

fn model(random: &mut Random) -> AiTaskModel {
    AiTaskModel {
        provider: random.pick(&["openai", "ollama"]).into(),
        id: random.pick(&["m", "n"]).into(),
        slow_start: random.below(2) == 0,
    }
}

fn asked(random: &mut Random, made: &mut u32) -> Event {
    let task = random.pick(&["a", "b", "c"]).into();
    match random.below(6) {
        0 => Event::Cancel { task },
        1 => Event::Reset { task },
        _ => {
            *made += 1;
            Event::Start {
                task,
                run: *made,
                model: model(random),
                fallback: (random.below(2) == 0).then(|| model(random)),
            }
        }
    }
}

fn answer(random: &mut Random, run: u32, step: Step) -> Event {
    if random.below(3) > 0 {
        return Event::StepDone { run, step };
    }
    let failure = random.pick(&[Failure::DatabaseLocked, Failure::Aborted, Failure::Other]);
    Event::StepFailed { run, step, failure }
}

fn walk(seed: u64, steps: usize) -> Vec<(Event, Vec<Effect>)> {
    let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut state = State::default();
    let mut made = 0;
    let mut open: Vec<(u32, Step)> = Vec::new();
    let mut ended = HashSet::new();
    let mut taken = Vec::new();
    for turn in 0.. {
        // After `steps`, answering what is still open brings every run to its end.
        if turn >= steps && open.is_empty() {
            break;
        }
        let event = if !open.is_empty() && (turn >= steps || random.below(5) < 3) {
            let index = random.below(open.len() as u64) as usize;
            let (run, step) = open.remove(index);
            answer(&mut random, run, step)
        } else {
            asked(&mut random, &mut made)
        };
        let (next, effects) = reduce(state, event.clone());
        state = next;
        for effect in &effects {
            match effect {
                Effect::Step { run, step, .. } => open.push((*run, *step)),
                Effect::Generate { run, .. } => open.push((*run, Step::Generate)),
                Effect::End { run, .. } => assert!(ended.insert(*run), "run {run} ended twice"),
                _ => {}
            }
        }
        // A window shows what it was told last, so it must be the state.
        if let Some(Effect::Show { task, status, .. }) = effects
            .iter()
            .rfind(|effect| matches!(effect, Effect::Show { .. }))
        {
            assert_eq!(state.status(task), Some(*status));
        }
        taken.push((event, effects));
    }
    assert_eq!(ended.len() as u32, made, "seed {seed}: each run ends");
    for task in ["a", "b", "c"] {
        assert_ne!(state.status(task), Some(Status::Generating));
    }
    taken
}

#[test]
fn every_run_ends_once_whatever_happens() {
    for seed in 1..=3_000 {
        walk(seed, 80);
    }
}

#[test]
fn the_vectors_other_front_ends_test_against_are_current() {
    let mut vectors = String::new();
    for seed in 1..=16 {
        vectors.push_str(&serde_json::to_string(&walk(seed, 30)).unwrap());
        vectors.push('\n');
    }
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/vectors.jsonl");
    if std::env::var_os("UPDATE_VECTORS").is_some() {
        std::fs::write(path, &vectors).unwrap();
    }
    let written = std::fs::read_to_string(path).unwrap_or_default();
    assert!(
        written.replace("\r\n", "\n") == vectors,
        "vectors.jsonl is out of date; see this file's comment"
    );
}
