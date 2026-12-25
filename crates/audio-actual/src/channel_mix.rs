//! Turns a microphone's channels into mono. An interface or a microphone array
//! often carries the voice on one channel and little or nothing on the others,
//! so their plain average buries it: the mix leans on the channels where a
//! voice is heard. It runs in the capture callback, so it only allocates when
//! it is created.

const BLOCK_SECONDS: f32 = 0.02;
/// How quickly the weights follow a voice; short enough for the first word.
const RAMP_SECONDS: f32 = 0.06;
/// How long a channel's voice counts after it stops.
const EVIDENCE_SECONDS: f32 = 0.4;
/// The quietest block of the last one to two windows is the channel's noise.
const FLOOR_WINDOW_SECONDS: f32 = 1.0;
/// A voice stands this much (6 dB) above its channel's noise.
const VOICE_OVER_FLOOR: f32 = 4.0;
/// Below about -90 dBFS nothing is a voice, only a channel's own hiss.
const MIN_VOICE_POWER: f32 = 1.0e-9;
/// The band where a voice has most of its energy, leaving hum and hiss out.
const BAND_HZ: (f32, f32) = (150.0, 3_800.0);

pub(crate) enum ChannelMix {
    /// Every channel counts the same, as for the computer's own audio.
    Average,
    /// The channel the person picked, counted from 0.
    Picked(usize),
    Voice(VoiceMix),
}

impl ChannelMix {
    pub(crate) fn microphone(picked: Option<usize>, channels: usize, sample_rate: u32) -> Self {
        match picked.filter(|channel| *channel < channels) {
            Some(channel) => Self::Picked(channel),
            None if channels > 1 => Self::Voice(VoiceMix::new(channels, sample_rate)),
            None => Self::Average,
        }
    }

    /// One frame, given channel by channel, as a mono sample.
    #[inline]
    pub(crate) fn mix(&mut self, channels: usize, sample: impl Fn(usize) -> f32) -> f32 {
        match self {
            Self::Picked(channel) if *channel < channels => sample(*channel),
            Self::Voice(voice) if voice.channels.len() == channels => voice.mix(sample),
            _ => (0..channels).map(sample).sum::<f32>() / channels as f32,
        }
    }
}

#[derive(Clone)]
struct Channel {
    weight: f32,
    target: f32,
    low: f32,
    high: f32,
    power_sum: f32,
    evidence: f32,
    floor: f32,
    window_min: f32,
}

pub(crate) struct VoiceMix {
    channels: Vec<Channel>,
    low_step: f32,
    high_step: f32,
    ramp_step: f32,
    evidence_keep: f32,
    block_frames: usize,
    window_blocks: usize,
    frame: usize,
    block: usize,
}

impl VoiceMix {
    fn new(channels: usize, sample_rate: u32) -> Self {
        let rate = sample_rate.max(1) as f32;
        let one_pole = |hz: f32| 1.0 - (-std::f32::consts::TAU * hz / rate).exp();
        let share = 1.0 / channels as f32;
        Self {
            channels: vec![
                Channel {
                    weight: share,
                    target: share,
                    low: 0.0,
                    high: 0.0,
                    power_sum: 0.0,
                    evidence: 0.0,
                    floor: f32::INFINITY,
                    window_min: f32::INFINITY,
                };
                channels
            ],
            low_step: one_pole(BAND_HZ.0),
            high_step: one_pole(BAND_HZ.1),
            ramp_step: 1.0 - (-1.0 / (RAMP_SECONDS * rate)).exp(),
            evidence_keep: (-BLOCK_SECONDS / EVIDENCE_SECONDS).exp(),
            block_frames: ((BLOCK_SECONDS * rate) as usize).max(1),
            window_blocks: (FLOOR_WINDOW_SECONDS / BLOCK_SECONDS) as usize,
            frame: 0,
            block: 0,
        }
    }

    #[inline]
    fn mix(&mut self, sample: impl Fn(usize) -> f32) -> f32 {
        let mut mixed = 0.0;
        for (index, channel) in self.channels.iter_mut().enumerate() {
            let sample = sample(index);
            let sample = if sample.is_finite() { sample } else { 0.0 };
            channel.high += self.high_step * (sample - channel.high);
            channel.low += self.low_step * (channel.high - channel.low);
            let band = channel.high - channel.low;
            channel.power_sum += band * band;
            channel.weight += self.ramp_step * (channel.target - channel.weight);
            mixed += sample * channel.weight;
        }
        self.frame += 1;
        if self.frame == self.block_frames {
            self.frame = 0;
            self.finish_block();
        }
        mixed
    }

    fn finish_block(&mut self) {
        self.block += 1;
        let window_ends = self.block >= self.window_blocks;
        if window_ends {
            self.block = 0;
        }
        let mut heard = false;
        for channel in &mut self.channels {
            let power = channel.power_sum / self.block_frames as f32;
            channel.power_sum = 0.0;
            channel.window_min = channel.window_min.min(power);
            let floor = channel.floor.min(channel.window_min);
            let voice = if power > (floor * VOICE_OVER_FLOOR).max(MIN_VOICE_POWER) {
                heard = true;
                power - floor
            } else {
                0.0
            };
            channel.evidence =
                channel.evidence * self.evidence_keep + voice * (1.0 - self.evidence_keep);
            if window_ends {
                channel.floor = channel.window_min;
                channel.window_min = f32::INFINITY;
            }
        }
        // Between words the weights stay, so the room does not swell and fade.
        if !heard {
            return;
        }
        // A channel counts by the power of its voice, less when noise covers it.
        let score = |channel: &Channel| {
            let floor = channel.floor.min(channel.window_min);
            let floor = if floor.is_finite() { floor } else { 0.0 };
            channel.evidence * channel.evidence
                / (channel.evidence + VOICE_OVER_FLOOR * floor + f32::MIN_POSITIVE)
        };
        let total = self.channels.iter().map(score).sum::<f32>();
        if total > f32::MIN_POSITIVE {
            for channel in &mut self.channels {
                channel.target = score(channel) / total;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    /// A tone with a voice's rhythm: 200 ms syllables, 100 ms apart.
    fn voice(index: usize) -> f32 {
        let second = index as f32 / RATE as f32;
        let syllable = second % 0.3;
        if syllable > 0.2 {
            return 0.0;
        }
        let envelope = (std::f32::consts::PI * syllable / 0.2).sin();
        0.3 * envelope * (std::f32::consts::TAU * 440.0 * second).sin()
    }

    fn noise(index: usize) -> f32 {
        let mut x = index as u32 ^ 0x9e37_79b9;
        x = (x ^ (x >> 16)).wrapping_mul(0x45d9_f3b);
        x = (x ^ (x >> 16)).wrapping_mul(0x45d9_f3b);
        (x ^ (x >> 16)) as f32 / u32::MAX as f32 * 2.0 - 1.0
    }

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
    }

    fn run(seconds: usize, frame: impl Fn(usize) -> [f32; 2]) -> Vec<f32> {
        let mut mix = ChannelMix::microphone(None, 2, RATE);
        (0..RATE as usize * seconds)
            .map(|index| {
                let frame = frame(index);
                mix.mix(2, |channel| frame[channel])
            })
            .collect()
    }

    #[test]
    fn a_voice_on_one_channel_keeps_its_level_beside_a_noisy_one() {
        let mixed = run(4, |index| [0.02 * noise(index), voice(index)]);
        let half = mixed.len() / 2;
        let alone: Vec<f32> = (half..mixed.len()).map(voice).collect();
        let level = rms(&mixed[half..]) / rms(&alone);
        assert!((0.9..1.1).contains(&level), "level {level}");
    }

    #[test]
    fn the_same_voice_on_both_channels_sounds_as_it_did() {
        let mixed = run(3, |index| [voice(index), voice(index)]);
        for (index, sample) in mixed.iter().enumerate() {
            assert!((sample - voice(index)).abs() < 1.0e-3);
        }
    }

    #[test]
    fn moving_to_another_channel_never_clicks() {
        // The voice changes channel at 2 s; a constant offset on one channel
        // shows every weight change as a step in the output.
        let mut mix = ChannelMix::microphone(None, 2, RATE);
        let mut last: Option<f32> = None;
        for index in 0..RATE as usize * 4 {
            let first = index < RATE as usize * 2;
            let frame = if first {
                [voice(index), 0.0]
            } else {
                [0.0, voice(index)]
            };
            mix.mix(2, |channel| frame[channel]);
            let ChannelMix::Voice(state) = &mix else {
                unreachable!()
            };
            let weight = state.channels[0].weight;
            if let Some(last) = last {
                assert!((weight - last).abs() < 1.0e-3, "jump at {index}");
            }
            last = Some(weight);
        }
        assert!(last.is_some_and(|weight| weight < 0.1));
    }

    #[test]
    fn a_channel_picked_by_hand_is_the_only_one_heard() {
        let mut mix = ChannelMix::microphone(Some(0), 2, RATE);
        for index in 0..RATE as usize {
            let quiet = 0.01 * noise(index);
            assert_eq!(mix.mix(2, |c| [quiet, voice(index)][c]), quiet);
        }
    }
}
