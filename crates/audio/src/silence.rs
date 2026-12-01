//! Digital silence: a microphone stream that runs but delivers only exact
//! zeros, as a device a call app let go can until its sample rate changes.
//! Only zeros from the moment a stream opens count: once it delivers a
//! single other sample it is live, so a noise gate or a muted call app
//! silencing it later never reads as stuck.

use std::time::Duration;

const FIRST_WINDOW: Duration = Duration::from_secs(2);
const MAX_WINDOW: Duration = Duration::from_secs(60);

/// How long a stream that has delivered only zeros since it opened runs
/// before it counts as stuck, after `silent_streams` streams in a row that
/// did the same: 2 s, doubling up to a minute, so a device that keeps
/// sending zeros (a headset muted at its switch) is reopened ever more
/// rarely instead of every two seconds.
pub fn digital_silence_window(silent_streams: u32) -> Duration {
    FIRST_WINDOW
        .saturating_mul(2u32.saturating_pow(silent_streams.min(16)))
        .min(MAX_WINDOW)
}

/// Watches one stream from its open for digital silence.
#[derive(Debug, Clone)]
pub struct DigitalSilence {
    limit: u64,
    zeros: u64,
    heard: bool,
}

impl DigitalSilence {
    pub fn new(sample_rate: u32, window: Duration) -> Self {
        Self {
            limit: (u128::from(sample_rate) * window.as_millis() / 1_000) as u64,
            zeros: 0,
            heard: false,
        }
    }

    /// Takes the stream's next samples; true once it has delivered only
    /// zeros for the whole window, and from then on.
    pub fn observe(&mut self, samples: &[f32]) -> bool {
        if self.heard {
            return false;
        }
        if samples.iter().any(|sample| *sample != 0.0) {
            self.heard = true;
            return false;
        }
        self.zeros += samples.len() as u64;
        self.stuck()
    }

    pub fn stuck(&self) -> bool {
        !self.heard && self.zeros >= self.limit
    }

    /// Whether the stream delivered anything but zeros.
    pub fn heard(&self) -> bool {
        self.heard
    }
}

/// Below about -70 dBFS: what a muted or turned-down microphone delivers.
/// A live one in a quiet room peaks above it, and a voice far above it.
const MUTED_PEAK: f32 = 0.000_3;

/// Watches the start of a recording someone speaks into, such as a
/// dictation, for a microphone that is muted: nothing above a whisper of
/// noise for the whole window.
#[derive(Debug, Clone)]
pub struct MutedStart {
    limit: u64,
    seen: u64,
    done: bool,
}

impl MutedStart {
    pub fn new(sample_rate: u32, window: Duration) -> Self {
        Self {
            limit: (u128::from(sample_rate) * window.as_millis() / 1_000) as u64,
            seen: 0,
            done: false,
        }
    }

    /// Takes the recording's next samples; true once, when the window ends
    /// with nothing heard. Any sound settles it for good.
    pub fn observe(&mut self, samples: &[f32]) -> bool {
        if self.done {
            return false;
        }
        if samples
            .iter()
            .any(|sample| sample.is_finite() && sample.abs() >= MUTED_PEAK)
        {
            self.done = true;
            return false;
        }
        self.seen += samples.len() as u64;
        if self.seen < self.limit {
            return false;
        }
        self.done = true;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_stream_of_zeros_from_its_open_counts_as_stuck() {
        let mut silence = DigitalSilence::new(16_000, Duration::from_secs(2));
        assert!(!silence.observe(&[0.0; 31_999]));
        assert!(silence.observe(&[0.0]));

        // One quiet but real sample proves the stream for good.
        let mut live = DigitalSilence::new(16_000, Duration::from_secs(2));
        assert!(!live.observe(&[0.0, 1e-7]));
        assert!(!live.observe(&[0.0; 64_000]));
        assert!(live.heard());
    }

    #[test]
    fn a_muted_start_is_reported_once_and_never_after_a_sound() {
        let mut muted = MutedStart::new(16_000, Duration::from_secs(3));
        assert!(!muted.observe(&[0.0; 47_999]));
        assert!(muted.observe(&[0.000_1]));
        assert!(!muted.observe(&[0.0; 16_000]));

        // A quiet room's hiss is a live microphone.
        let mut live = MutedStart::new(16_000, Duration::from_secs(3));
        assert!(!live.observe(&[0.001, -0.002]));
        assert!(!live.observe(&[0.0; 64_000]));
    }

    #[test]
    fn a_device_that_stays_silent_is_retried_ever_more_rarely() {
        let windows: Vec<u64> = (0..8)
            .map(|streams| digital_silence_window(streams).as_secs())
            .collect();
        assert_eq!(windows, [2, 4, 8, 16, 32, 60, 60, 60]);
        assert_eq!(digital_silence_window(u32::MAX).as_secs(), 60);
    }
}
