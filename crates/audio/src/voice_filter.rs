//! What the people on a call hear of you while you dictate: the microphone
//! passes through untouched until a dictation starts, then fades into the
//! chosen filter, and fades back when it ends, so the edges never click.

use std::f32::consts::TAU;

/// The filtered microphone other apps see (`crates/virtual-mic`). Librelog
/// never records it.
pub const VIRTUAL_MICROPHONE_NAME: &str = "Librelog Microphone";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceFilterMode {
    /// As if behind a door: words become hard to make out.
    Muffled,
    /// Much quieter, still clear.
    Quiet,
    /// Silence.
    Muted,
    /// A metallic voice, plainly not meant for the call.
    Robot,
}

impl VoiceFilterMode {
    /// The mode's name in settings.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "muffled" => Some(Self::Muffled),
            "quiet" => Some(Self::Quiet),
            "muted" => Some(Self::Muted),
            "robot" => Some(Self::Robot),
            _ => None,
        }
    }
}

const FADE_MS: f32 = 30.0;
const MUFFLE_CUTOFF_HZ: f32 = 350.0;
// The low-pass removes most of the speech energy; this keeps the muffled voice
// below the normal one rather than merely duller.
const MUFFLE_GAIN: f32 = 0.5;
const QUIET_GAIN: f32 = 0.12;
const ROBOT_CARRIER_HZ: f32 = 60.0;

pub struct VoiceFilter {
    mode: VoiceFilterMode,
    sample_rate: f32,
    /// 0 is the dry microphone, 1 the filtered one.
    mix: f32,
    fade_step: f32,
    low_pass_alpha: f32,
    low_pass: f32,
    carrier_phase: f32,
}

impl VoiceFilter {
    pub fn new(mode: VoiceFilterMode, sample_rate: u32) -> Self {
        let sample_rate = sample_rate.max(1) as f32;
        let rc = 1.0 / (TAU * MUFFLE_CUTOFF_HZ);
        let dt = 1.0 / sample_rate;
        Self {
            mode,
            sample_rate,
            mix: 0.0,
            fade_step: 1.0 / (sample_rate * FADE_MS / 1000.0).max(1.0),
            low_pass_alpha: dt / (rc + dt),
            low_pass: 0.0,
            carrier_phase: 0.0,
        }
    }

    /// Filters `samples` in place, moving toward the filtered sound while
    /// `dictating` and back to the dry microphone otherwise.
    pub fn process(&mut self, samples: &mut [f32], dictating: bool) {
        let target = if dictating { 1.0 } else { 0.0 };
        for sample in samples {
            let dry = *sample;
            // The filter state follows the input even while dry, so fading in
            // starts from where the voice is rather than from silence.
            self.low_pass += self.low_pass_alpha * (dry - self.low_pass);
            let carrier = self.carrier_phase.sin();
            self.carrier_phase =
                (self.carrier_phase + TAU * ROBOT_CARRIER_HZ / self.sample_rate) % TAU;

            if self.mix < target {
                self.mix = (self.mix + self.fade_step).min(target);
            } else if self.mix > target {
                self.mix = (self.mix - self.fade_step).max(target);
            }
            if self.mix == 0.0 {
                continue;
            }
            let wet = match self.mode {
                VoiceFilterMode::Muffled => self.low_pass * MUFFLE_GAIN,
                VoiceFilterMode::Quiet => dry * QUIET_GAIN,
                VoiceFilterMode::Muted => 0.0,
                VoiceFilterMode::Robot => dry * carrier,
            };
            *sample = dry + (wet - dry) * self.mix;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 16_000;

    fn tone(hz: f32, seconds: f32) -> Vec<f32> {
        (0..(RATE as f32 * seconds) as usize)
            .map(|index| 0.5 * (TAU * hz * index as f32 / RATE as f32).sin())
            .collect()
    }

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len() as f32).sqrt()
    }

    #[test]
    fn the_microphone_passes_untouched_until_dictation() {
        let original = tone(1_000.0, 0.2);
        let mut samples = original.clone();
        VoiceFilter::new(VoiceFilterMode::Muted, RATE).process(&mut samples, false);
        assert_eq!(samples, original);
    }

    #[test]
    fn each_mode_lowers_the_voice_once_faded_in() {
        let original = tone(1_000.0, 0.5);
        let settled = (RATE / 10) as usize..original.len();
        let before = rms(&original[settled.clone()]);
        for (mode, at_most) in [
            (VoiceFilterMode::Muffled, 0.25),
            (VoiceFilterMode::Quiet, 0.15),
            (VoiceFilterMode::Muted, 0.0),
            (VoiceFilterMode::Robot, 0.75),
        ] {
            let mut samples = original.clone();
            VoiceFilter::new(mode, RATE).process(&mut samples, true);
            let after = rms(&samples[settled.clone()]);
            assert!(
                after <= before * at_most + 1e-6,
                "{mode:?}: {after} vs {before}"
            );
        }
    }

    #[test]
    fn dictation_edges_fade_instead_of_jumping() {
        let mut filter = VoiceFilter::new(VoiceFilterMode::Muted, RATE);
        let mut samples = vec![1.0; RATE as usize / 10];
        filter.process(&mut samples, true);
        let largest_step = samples
            .windows(2)
            .map(|pair| (pair[0] - pair[1]).abs())
            .fold(0.0, f32::max);
        assert!(largest_step < 0.01, "{largest_step}");
        assert_eq!(*samples.last().unwrap(), 0.0);

        let mut after = vec![1.0; RATE as usize / 10];
        filter.process(&mut after, false);
        assert!(after[0] < 0.01);
        assert_eq!(*after.last().unwrap(), 1.0);
    }
}
