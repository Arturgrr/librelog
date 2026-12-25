//! The copy of a recording that is transcribed in its place when the person
//! asked for a cleaner one. The recording itself is never touched, and
//! speakers are still told apart from it. A copy that can't be made only
//! logs: the recording is transcribed as it is.

use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anlg_audio_utils::Source;
use anlg_denoise::StreamDenoiser;
use anlg_transcribe_core::TARGET_SAMPLE_RATE;
use anlg_voiceprint::own_voice::{self, OwnVoiceGate};

use super::diarize::is_local_batch;
use super::upload::temporary_audio_directory;
use super::{BatchParams, BatchProvider};
use crate::BatchRuntime;

/// What encoding and decoding an MP3 puts before the first sample. The copy
/// starts this much later, so its words keep the recording's times.
const MP3_DELAY: usize = 1_105;

/// `params` pointing at the copy to transcribe, which lives as long as the
/// returned directory; unchanged when there is nothing to clean.
pub(super) async fn clean_for_transcription(
    runtime: &Arc<dyn BatchRuntime>,
    params: BatchParams,
) -> (BatchParams, Option<tempfile::TempDir>) {
    // A diarize-only run transcribes nothing.
    if matches!(params.provider, BatchProvider::LocalDiarization) {
        return (params, None);
    }
    let own_voice = params.own_voice_only.then(own_voice::gate).flatten();
    if !params.noise_cleanup && own_voice.is_none() {
        return (params, None);
    }
    let noise_cleanup = params.noise_cleanup;
    let started_at = std::time::Instant::now();
    let source = params.file_path.clone();
    // A hosted provider gets an upload no larger than the recording; an
    // on-device one reads the samples as they are.
    let compressed = !is_local_batch(&params);
    let runtime = runtime.clone();
    let copy = tokio::task::spawn_blocking(move || {
        let directory = temporary_audio_directory(&source).map_err(|error| error.to_string())?;
        let work = Work {
            noise_cleanup,
            own_voice,
            compressed,
        };
        let path = write_copy(&source, directory.path(), work, || runtime.is_cancelled())?;
        Ok::<_, String>((directory, path))
    })
    .await
    .unwrap_or_else(|error| Err(error.to_string()));
    match copy {
        Ok((directory, path)) => {
            tracing::info!(
                elapsed_ms = started_at.elapsed().as_millis() as u64,
                "recording_cleaned_for_transcription"
            );
            let file_path = path.to_string_lossy().into_owned();
            (
                BatchParams {
                    file_path,
                    ..params
                },
                Some(directory),
            )
        }
        Err(error) => {
            tracing::warn!(%error, "recording_cleanup_failed");
            (params, None)
        }
    }
}

struct Work {
    noise_cleanup: bool,
    own_voice: Option<OwnVoiceGate>,
    compressed: bool,
}

fn write_copy(
    source_path: &str,
    directory: &Path,
    Work {
        noise_cleanup,
        own_voice,
        compressed,
    }: Work,
    is_cancelled: impl Fn() -> bool,
) -> Result<PathBuf, String> {
    let source =
        anlg_audio_utils::source_from_path(source_path).map_err(|error| error.to_string())?;
    let channels = usize::from(u16::from(source.channels()));
    if !(1..=2).contains(&channels) {
        return Err(format!("unsupported channel count: {channels}"));
    }
    let mut writer = CopyWriter::create(directory, channels, compressed)?;
    let mut denoisers: Vec<_> = (0..channels).map(|_| StreamDenoiser::default()).collect();
    // One side alone holds everyone, so there is no microphone to keep to.
    let mut own_voice = own_voice.filter(|_| channels == 2);
    // The far end waits for the microphone audio still being judged.
    let mut waiting = Vec::new();
    anlg_audio_utils::for_each_resampled_channel_block::<_, anlg_audio_utils::Error>(
        source,
        TARGET_SAMPLE_RATE,
        |block| {
            if is_cancelled() {
                return Err(std::io::Error::other("cancelled").into());
            }
            let mut cleaned: Vec<Vec<f32>> = block.iter().map(|side| side.to_vec()).collect();
            if noise_cleanup {
                for (denoiser, side) in denoisers.iter_mut().zip(&mut cleaned) {
                    denoiser.process(side);
                }
            }
            if let Some(gate) = &mut own_voice {
                cleaned[0] = gate.process(&cleaned[0]);
                waiting.append(&mut cleaned[1]);
                cleaned[1] = waiting.drain(..cleaned[0].len()).collect();
            }
            writer
                .write(&cleaned)
                .map_err(|error| std::io::Error::other(error).into())
        },
    )
    .map_err(|error| error.to_string())?;
    if let Some(gate) = &mut own_voice {
        writer.write(&[gate.flush(), waiting])?;
    }
    writer.finish()
}

struct CopyWriter {
    path: PathBuf,
    output: Output,
}

enum Output {
    Wav(hound::WavWriter<BufWriter<std::fs::File>>),
    Mp3 {
        encoder: Mp3Encoder,
        file: BufWriter<std::fs::File>,
        encoded: Vec<u8>,
        to_skip: usize,
    },
}

enum Mp3Encoder {
    Mono(anlg_mp3::MonoStreamEncoder),
    Stereo(anlg_mp3::StereoStreamEncoder),
}

impl CopyWriter {
    fn create(directory: &Path, channels: usize, compressed: bool) -> Result<Self, String> {
        let path = directory.join(if compressed { "audio.mp3" } else { "audio.wav" });
        let output = if compressed {
            let encoder = if channels == 2 {
                anlg_mp3::StereoStreamEncoder::new(TARGET_SAMPLE_RATE).map(Mp3Encoder::Stereo)
            } else {
                anlg_mp3::MonoStreamEncoder::new(TARGET_SAMPLE_RATE).map(Mp3Encoder::Mono)
            };
            Output::Mp3 {
                encoder: encoder.map_err(|error| error.to_string())?,
                file: BufWriter::new(
                    std::fs::File::create(&path).map_err(|error| error.to_string())?,
                ),
                encoded: Vec::new(),
                to_skip: MP3_DELAY,
            }
        } else {
            let specification = hound::WavSpec {
                channels: channels as u16,
                sample_rate: TARGET_SAMPLE_RATE,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            };
            Output::Wav(
                hound::WavWriter::create(&path, specification)
                    .map_err(|error| error.to_string())?,
            )
        };
        Ok(Self { path, output })
    }

    fn write(&mut self, sides: &[Vec<f32>]) -> Result<(), String> {
        match &mut self.output {
            Output::Wav(writer) => {
                for frame in 0..sides[0].len() {
                    for side in sides {
                        let sample = (side[frame].clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16;
                        writer
                            .write_sample(sample)
                            .map_err(|error| error.to_string())?;
                    }
                }
                Ok(())
            }
            Output::Mp3 {
                encoder,
                file,
                encoded,
                to_skip,
            } => {
                let skip = (*to_skip).min(sides[0].len());
                *to_skip -= skip;
                encoded.clear();
                match encoder {
                    Mp3Encoder::Mono(encoder) => encoder.encode_f32(&sides[0][skip..], encoded),
                    Mp3Encoder::Stereo(encoder) => {
                        encoder.encode_f32(&sides[0][skip..], &sides[1][skip..], encoded)
                    }
                }
                .map_err(|error| error.to_string())?;
                file.write_all(encoded).map_err(|error| error.to_string())
            }
        }
    }

    fn finish(self) -> Result<PathBuf, String> {
        match self.output {
            Output::Wav(writer) => writer.finalize().map_err(|error| error.to_string())?,
            Output::Mp3 {
                encoder,
                mut file,
                mut encoded,
                ..
            } => {
                encoded.clear();
                match encoder {
                    Mp3Encoder::Mono(mut encoder) => encoder.flush(&mut encoded),
                    Mp3Encoder::Stereo(mut encoder) => encoder.flush(&mut encoded),
                }
                .map_err(|error| error.to_string())?;
                file.write_all(&encoded)
                    .and_then(|()| file.flush())
                    .map_err(|error| error.to_string())?;
            }
        }
        Ok(self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::batch::test_fixtures::{NeverCancelled, params};

    /// Four seconds of hiss, quieter on one side.
    fn recording() -> (tempfile::TempDir, PathBuf) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("recording.wav");
        let mut writer = hound::WavWriter::create(
            &path,
            hound::WavSpec {
                channels: 2,
                sample_rate: TARGET_SAMPLE_RATE,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .unwrap();
        let mut seed = 7u32;
        for _ in 0..TARGET_SAMPLE_RATE * 4 {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let hiss = (seed as f32 / u32::MAX as f32 - 0.5) * 3_000.0;
            writer.write_sample(hiss as i16).unwrap();
            writer.write_sample((hiss * 0.5) as i16).unwrap();
        }
        writer.finalize().unwrap();
        (directory, path)
    }

    fn sides(path: &str) -> Vec<Vec<f32>> {
        anlg_audio_utils::resample_audio_channels(
            anlg_audio_utils::source_from_path(path).unwrap(),
            TARGET_SAMPLE_RATE,
        )
        .unwrap()
    }

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len() as f32).sqrt()
    }

    #[tokio::test]
    async fn a_noisy_recording_is_transcribed_from_a_clean_copy_and_stays_as_it_was() {
        let (_directory, path) = recording();
        let original = std::fs::read(&path).unwrap();
        let runtime: Arc<dyn BatchRuntime> = Arc::new(NeverCancelled);
        for (provider, base_url, extension) in [
            (BatchProvider::Deepgram, "https://api.deepgram.com", "mp3"),
            (BatchProvider::Soniqo, "soniqo://local", "wav"),
        ] {
            let mut asked = params(provider, base_url, path.to_str().unwrap());
            asked.noise_cleanup = true;
            let (cleaned, directory) = clean_for_transcription(&runtime, asked).await;
            assert!(cleaned.file_path.ends_with(extension));
            let (before, after) = (sides(path.to_str().unwrap()), sides(&cleaned.file_path));
            assert_eq!(after.len(), 2);
            assert!(before[0].len().abs_diff(after[0].len()) < 3_000);
            let end = after[0].len().min(before[0].len()) - 4_000;
            for side in 0..2 {
                let window = end - 16_000..end;
                assert!(rms(&after[side][window.clone()]) < rms(&before[side][window]) * 0.3);
            }
            drop(directory);
            assert!(!Path::new(&cleaned.file_path).exists());
        }
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }
}
