//! Every plan and a random set of outcomes, written to `vectors.jsonl`, which the desktop app's
//! tests replay through their stand-in for this crate.
//!
//! After a deliberate change of behavior, rewrite them with
//! `UPDATE_VECTORS=1 cargo test -p meeting-runtime --test vectors`.

use meeting_runtime::{
    AfterStopAction, MeetingProgress, RepairFailure, StoppedMeeting, SummaryMode,
    after_repair_failure, meeting_outcome, plan_after_stop,
};
use serde_json::json;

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

    fn flip(&mut self) -> bool {
        self.below(2) == 0
    }
}

#[test]
fn decisions_match_the_vectors_the_desktop_tests_replay() {
    let mut lines = Vec::new();
    for bits in 0..1 << 7 {
        let bit = |index: u32| bits & (1 << index) != 0;
        let input = StoppedMeeting {
            has_audio: bit(0),
            live_transcription_active: bit(1),
            needs_batch_repair: bit(2),
            transcript_write_failed: bit(3),
            refine_speakers: bit(4),
            can_run_batch: bit(5),
            summary_pending: bit(6),
        };
        lines.push(json!({ "plan": input, "output": plan_after_stop(&input) }));
    }

    let mut random = Random(7);
    for _ in 0..200 {
        let input = MeetingProgress {
            action: random.pick(&[
                AfterStopAction::None,
                AfterStopAction::EnhanceOnly,
                AfterStopAction::BatchThenEnhance,
            ]),
            repaired: random.flip(),
            summary_pending: random.pick(&[
                None,
                None,
                None,
                Some(SummaryMode::Refresh),
                Some(SummaryMode::IfEmpty),
            ]),
            transcript_touched: random.flip(),
            had_transcript: random.flip(),
            transcript_write_failed: random.flip(),
            has_audio: random.flip(),
            retain_audio: random.flip(),
            recovered: random.flip(),
            chunked_audio: random.flip(),
            needs_batch_repair: random.flip(),
            refresh_summary: random.flip(),
            summary_scheduled: random.flip(),
        };
        lines.push(json!({ "outcome": input, "output": meeting_outcome(&input) }));
    }

    for _ in 0..40 {
        let input = RepairFailure {
            error: random
                .pick(&[
                    "No speech detected",
                    "upload failed",
                    "401",
                    "database is locked",
                ])
                .to_string(),
            stopped: random.below(4) == 0,
            result_unusable: random.below(4) == 0,
            refining: random.flip(),
            superseded: random.flip(),
        };
        lines.push(json!({ "failure": input, "output": after_repair_failure(&input) }));
    }

    let vectors: String = lines.iter().map(|line| format!("{line}\n")).collect();
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/vectors.jsonl");
    if std::env::var_os("UPDATE_VECTORS").is_some() {
        std::fs::write(path, &vectors).unwrap();
    }
    assert!(
        std::fs::read_to_string(path).unwrap() == vectors,
        "the decisions changed: see the top of this file"
    );
}
