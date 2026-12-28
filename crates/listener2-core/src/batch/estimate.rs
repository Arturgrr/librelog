use std::time::Duration;

use super::{BatchParams, BatchProvider, expects_progressive_batch};

const START: f64 = 0.06;
const LIMIT: f64 = 0.88;
const TIME_CONSTANT_SECS: f64 = 32.0;

/// How often an estimate moves on.
pub const ESTIMATED_PROGRESS_INTERVAL: Duration = Duration::from_millis(800);

/// Whether nothing tells how far this transcription is until it ends, so its progress is
/// guessed from the time it takes.
pub fn estimates_batch_progress(params: &BatchParams) -> bool {
    !matches!(
        params.provider,
        BatchProvider::Soniqo | BatchProvider::LocalDiarization
    ) && !expects_progressive_batch(params)
}

/// The progress to show after `elapsed`: always a little further, and never done.
pub fn estimated_batch_progress(elapsed: Duration) -> f64 {
    let eased = 1.0 - (-elapsed.as_secs_f64() / TIME_CONSTANT_SECS).exp();
    (START + eased * (LIMIT - START)).min(LIMIT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimated_progress_starts_visible_and_waits_short_of_done() {
        assert_eq!(estimated_batch_progress(Duration::ZERO), START);
        let first = estimated_batch_progress(ESTIMATED_PROGRESS_INTERVAL);
        assert!(first > START && first < 0.1);
        assert!(estimated_batch_progress(Duration::from_secs(3600)) <= LIMIT);
    }
}
