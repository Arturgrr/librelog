//! A second listen for a noisy room. The speech detector can miss speech under
//! steady noise such as a fan altogether, so while the noise floor is audible
//! it also hears the audio with that noise removed. Noise alone leaves nothing
//! behind to take for speech.

use std::collections::VecDeque;

use anlg_denoise::Denoiser;
use anlg_onnx::ndarray::ArrayView1;
use anlg_vad::silero_onnx::{CHUNK_SIZE_16KHZ, SileroVad};

/// A room whose quietest moment is louder than this has steady noise; a quiet
/// room falls below it between words.
const NOISY_FLOOR_DBFS: f32 = -58.0;
/// The floor is the quietest frame of about the last 3 s, longer than a
/// speaker goes without a breath.
const FLOOR_FRAMES: usize = 3 * 16_000 / CHUNK_SIZE_16KHZ;

#[derive(Default)]
pub(super) struct SecondListen {
    levels: VecDeque<f32>,
    /// Loaded in the first noisy room: most recordings never need it.
    ear: Option<Ear>,
}

struct Ear {
    denoiser: Denoiser,
    silero: SileroVad,
    clean: Vec<f32>,
    probability: f32,
    /// The room went quiet, so what it heard last is old.
    resting: bool,
}

impl SecondListen {
    /// How sure the detector is that the denoised frame holds speech, or
    /// `None` when the room is quiet enough to trust the first listen.
    pub(super) fn probability(&mut self, frame: &[f32]) -> Result<Option<f32>, crate::Error> {
        if self.levels.len() == FLOOR_FRAMES {
            self.levels.pop_front();
        }
        self.levels.push_back(level_dbfs(frame));
        let floor = self.levels.iter().copied().fold(f32::INFINITY, f32::min);
        if floor < NOISY_FLOOR_DBFS {
            if let Some(ear) = &mut self.ear {
                ear.resting = true;
            }
            return Ok(None);
        }
        let ear = match &mut self.ear {
            Some(ear) => ear,
            None => self.ear.insert(Ear {
                denoiser: Denoiser::new(),
                silero: SileroVad::new_embedded()
                    .map_err(|error| crate::Error::SessionCreationFailed(error.to_string()))?,
                clean: Vec::with_capacity(CHUNK_SIZE_16KHZ * 2),
                probability: 0.0,
                resting: false,
            }),
        };
        if std::mem::take(&mut ear.resting) {
            ear.silero.reset_states();
            ear.clean.clear();
            ear.probability = 0.0;
        }
        ear.clean.extend(ear.denoiser.process(frame));
        while ear.clean.len() >= CHUNK_SIZE_16KHZ {
            ear.probability = ear
                .silero
                .process_chunk(&ArrayView1::from(&ear.clean[..CHUNK_SIZE_16KHZ]), 16_000)
                .map_err(|error| crate::Error::ProcessingFailed(error.to_string()))?;
            ear.clean.drain(..CHUNK_SIZE_16KHZ);
        }
        Ok(Some(ear.probability))
    }
}

fn level_dbfs(frame: &[f32]) -> f32 {
    let count = frame.len().max(1) as f32;
    let mean = frame.iter().sum::<f32>() / count;
    let power = frame.iter().map(|s| (s - mean) * (s - mean)).sum::<f32>() / count;
    10.0 * power.max(1.0e-12).log10()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use crate::{Chunker, SpeechChunker, SpeechChunkingConfig};

    /// A fan: low rumble with a blade tone, at `rms`, its loudness drifting.
    fn fan(samples: usize, rms: f32) -> Vec<f32> {
        let mut seed = 1u32;
        let (mut first, mut second) = (0.0f32, 0.0f32);
        let mut noise: Vec<f32> = (0..samples)
            .map(|index| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                let white = seed as f32 / u32::MAX as f32 * 2.0 - 1.0;
                first += 0.1 * (white - first);
                second += 0.3 * (first - second);
                let at = index as f32 / 16_000.0 * std::f32::consts::TAU;
                let drift = 1.0 + 0.2 * (at * 0.7).sin();
                drift * (second + 0.05 * (at * 180.0).sin() + 0.02 * (at * 360.0).sin())
            })
            .collect();
        let measured = (noise.iter().map(|s| s * s).sum::<f32>() / samples as f32).sqrt();
        noise
            .iter_mut()
            .for_each(|sample| *sample *= rms / measured);
        noise
    }

    fn speech_samples(audio: &[f32]) -> usize {
        SpeechChunker::new(SpeechChunkingConfig::speech(Duration::from_millis(600)))
            .unwrap()
            .chunk(audio, 16_000)
            .unwrap()
            .iter()
            .map(|chunk| chunk.sample_end - chunk.sample_start)
            .sum()
    }

    #[test]
    fn speech_under_a_fan_is_kept_and_the_fan_alone_is_not() {
        let speech: Vec<f32> = anlg_data::english_1::AUDIO
            .chunks_exact(2)
            .map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32_768.0 * 0.5)
            .take(16_000 * 20)
            .collect();
        let heard = speech_samples(&speech);
        let rms = (speech.iter().map(|s| s * s).sum::<f32>() / speech.len() as f32).sqrt();
        // 5 dB louder than the voice, where the detector alone hears nothing.
        let mixed: Vec<f32> = fan(speech.len(), rms * 1.78)
            .iter()
            .zip(&speech)
            .map(|(noise, speech)| noise + speech)
            .collect();
        let recovered = speech_samples(&mixed);
        assert!(recovered * 10 > heard * 8, "{recovered} of {heard}");

        for rms in [0.003, 0.02, 0.1] {
            assert_eq!(speech_samples(&fan(16_000 * 20, rms)), 0, "fan at {rms}");
        }
    }
}
