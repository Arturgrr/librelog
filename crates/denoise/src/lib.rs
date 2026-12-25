//! Cuts steady background noise from 16 kHz speech with RNNoise, through
//! nnnoiseless, which works on 48 kHz frames: each block is taken up to 48 kHz
//! for it and back down after. Dictation cleans its microphone with it, a
//! meeting its audio before it is transcribed, and the speech detector takes a
//! second listen through it when the room is noisy.

use std::collections::VecDeque;

use nnnoiseless::DenoiseState;

const FACTOR: usize = 3;
/// 16 kHz samples per RNNoise frame.
const BLOCK: usize = DenoiseState::FRAME_SIZE / FACTOR;
/// RNNoise reads samples on the scale of 16-bit PCM.
const SCALE: f32 = 32_768.0;

pub struct Denoiser {
    state: Box<DenoiseState<'static>>,
    /// 16 kHz samples short of a whole block, held for the next buffer.
    pending: Vec<f32>,
    /// The last sample taken up, which the next block's first rises from.
    last: f32,
    up: Vec<f32>,
    out: Vec<f32>,
}

impl Default for Denoiser {
    fn default() -> Self {
        Self::new()
    }
}

impl Denoiser {
    pub fn new() -> Self {
        Self {
            state: DenoiseState::new(),
            pending: Vec::with_capacity(BLOCK * 2),
            last: 0.0,
            up: vec![0.0; DenoiseState::FRAME_SIZE],
            out: vec![0.0; DenoiseState::FRAME_SIZE],
        }
    }

    /// `samples` with background noise cut, a block (10 ms) behind: the
    /// rest waits for the next buffer.
    pub fn process(&mut self, samples: &[f32]) -> Vec<f32> {
        self.pending.extend_from_slice(samples);
        let whole = self.pending.len() / BLOCK * BLOCK;
        let mut output = Vec::with_capacity(whole);
        for start in (0..whole).step_by(BLOCK) {
            for (index, sample) in self.pending[start..start + BLOCK].iter().enumerate() {
                for step in 0..FACTOR {
                    let at = (step + 1) as f32 / FACTOR as f32;
                    self.up[index * FACTOR + step] =
                        (self.last + (sample - self.last) * at) * SCALE;
                }
                self.last = *sample;
            }
            self.state.process_frame(&mut self.out, &self.up);
            output.extend(
                self.out
                    .chunks_exact(FACTOR)
                    .map(|frame| frame.iter().sum::<f32>() / (FACTOR as f32 * SCALE)),
            );
        }
        self.pending.drain(..whole);
        output
    }
}

/// A [`Denoiser`] for audio that must keep its length, such as one side of a
/// recording: what comes out is as long as what went in, a block (10 ms) late.
pub struct StreamDenoiser {
    denoiser: Denoiser,
    ready: VecDeque<f32>,
}

impl Default for StreamDenoiser {
    fn default() -> Self {
        Self {
            denoiser: Denoiser::new(),
            ready: VecDeque::from(vec![0.0; BLOCK]),
        }
    }
}

impl StreamDenoiser {
    pub fn process(&mut self, samples: &mut [f32]) {
        self.ready.extend(self.denoiser.process(samples));
        for sample in samples {
            *sample = self.ready.pop_front().unwrap_or(0.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len() as f32).sqrt()
    }

    /// Steady hiss, the background noise it is for, comes out far quieter
    /// once the model has listened for a moment.
    #[test]
    fn steady_background_noise_is_cut() {
        let mut seed = 0x2545_f491_u32;
        let mut noise = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed as f32 / u32::MAX as f32 - 0.5) * 0.1
        };
        let input: Vec<f32> = (0..16_000 * 3).map(|_| noise()).collect();
        let mut denoiser = Denoiser::new();
        let output: Vec<f32> = input
            .chunks(320)
            .flat_map(|chunk| denoiser.process(chunk))
            .collect();
        assert!(output.len() + BLOCK > input.len());
        let tail = 16_000;
        assert!(rms(&output[output.len() - tail..]) < rms(&input[input.len() - tail..]) * 0.3);
    }

    #[test]
    fn a_stream_in_uneven_buffers_keeps_its_length_and_never_runs_dry() {
        let mut stream = StreamDenoiser::default();
        let mut whole = Denoiser::new();
        let input: Vec<f32> = (0..16_000)
            .map(|index| (index as f32 * 0.05).sin() * 0.3)
            .collect();
        let expected = whole.process(&input);
        let mut output = Vec::new();
        for chunk in input.chunks(97) {
            let mut chunk = chunk.to_vec();
            stream.process(&mut chunk);
            output.extend(chunk);
        }
        assert_eq!(output.len(), input.len());
        assert_eq!(output[BLOCK..], expected[..input.len() - BLOCK]);
    }
}
