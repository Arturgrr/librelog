//! Noise reduction for a dictation's microphone where the system offers no
//! voice processing (Linux and Windows): RNNoise, through nnnoiseless, which
//! works on 48 kHz frames. Dictation records at 16 kHz, so each block is
//! taken up to 48 kHz for it and back down after.

use nnnoiseless::DenoiseState;

const FACTOR: usize = 3;
/// 16 kHz samples per RNNoise frame.
const BLOCK: usize = DenoiseState::FRAME_SIZE / FACTOR;
/// RNNoise reads samples on the scale of 16-bit PCM.
const SCALE: f32 = 32_768.0;

pub(crate) struct Denoiser {
    state: Box<DenoiseState<'static>>,
    /// 16 kHz samples short of a whole block, held for the next buffer.
    pending: Vec<f32>,
    /// The last sample taken up, which the next block's first rises from.
    last: f32,
    up: Vec<f32>,
    out: Vec<f32>,
}

impl Denoiser {
    pub(crate) fn new() -> Self {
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
    pub(crate) fn process(&mut self, samples: &[f32]) -> Vec<f32> {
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
}
