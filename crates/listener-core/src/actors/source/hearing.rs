//! What the live transcription hears of a meeting, when it is not the
//! recording as it is: the recording itself never changes. It runs on its own
//! thread, after the capture, so a slow computer only delays the text; one
//! that cannot keep up goes back to hearing the audio as it is.

use std::time::{Duration, Instant};

use anlg_denoise::StreamDenoiser;
use anlg_voiceprint::own_voice::{self, OwnVoiceGate};

use crate::actors::SAMPLE_RATE;

/// Audio judged at a time when deciding whether the computer keeps up.
const PACE_WINDOW: Duration = Duration::from_secs(5);

#[derive(Default)]
pub struct HearingOptions {
    /// Cuts steady background noise from both sides.
    pub noise_cleanup: bool,
    /// Silences other people on the enrolled person's microphone.
    pub own_voice_only: bool,
}

pub(super) struct Hearing {
    denoisers: Option<(StreamDenoiser, StreamDenoiser)>,
    own_voice: Option<OwnVoiceGate>,
    heard: Duration,
    worked: Duration,
}

impl Hearing {
    /// `None` when the transcription hears the audio as it is.
    pub(super) fn new(options: HearingOptions) -> Option<Self> {
        let own_voice = options.own_voice_only.then(own_voice::gate).flatten();
        (options.noise_cleanup || own_voice.is_some()).then(|| Self {
            denoisers: options.noise_cleanup.then(Default::default),
            own_voice,
            heard: Duration::ZERO,
            worked: Duration::ZERO,
        })
    }

    /// Changes the speaker side in place and gives the mic audio that is
    /// ready, which trails what went in while other voices are judged. The
    /// second value is `false` once the work takes longer than the audio lasts.
    pub(super) fn process(&mut self, mut mic: Vec<f32>, speaker: &mut [f32]) -> (Vec<f32>, bool) {
        let started = Instant::now();
        let samples = mic.len().max(speaker.len());
        if let Some((mic_denoiser, speaker_denoiser)) = &mut self.denoisers {
            mic_denoiser.process(&mut mic);
            speaker_denoiser.process(speaker);
        }
        if let Some(gate) = &mut self.own_voice {
            mic = gate.process(&mic);
        }
        (mic, self.keeps_up(samples, started.elapsed()))
    }

    /// The mic audio still held back.
    pub(super) fn finish(&mut self) -> Vec<f32> {
        self.own_voice
            .as_mut()
            .map(OwnVoiceGate::flush)
            .unwrap_or_default()
    }

    /// The next audio does not follow what was heard so far.
    pub(super) fn restart(&mut self) {
        if let Some(gate) = &mut self.own_voice {
            gate.restart();
        }
    }

    fn keeps_up(&mut self, samples: usize, worked: Duration) -> bool {
        self.heard += Duration::from_secs_f64(samples as f64 / f64::from(SAMPLE_RATE));
        self.worked += worked;
        if self.heard < PACE_WINDOW {
            return true;
        }
        let keeps_up = self.worked < self.heard;
        self.heard = Duration::ZERO;
        self.worked = Duration::ZERO;
        keeps_up
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_computer_that_cannot_keep_up_is_noticed() {
        let mut hearing = Hearing::new(HearingOptions {
            noise_cleanup: true,
            ..HearingOptions::default()
        })
        .unwrap();
        let second = SAMPLE_RATE as usize;
        for _ in 0..4 {
            assert!(hearing.keeps_up(second, Duration::from_millis(1_500)));
        }
        assert!(!hearing.keeps_up(second, Duration::from_millis(1_500)));
        for _ in 0..20 {
            assert!(hearing.keeps_up(second, Duration::from_millis(300)));
        }
    }
}
