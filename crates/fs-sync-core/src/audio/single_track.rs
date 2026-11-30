//! A recording with its microphone and system audio mixed into one track, as
//! an MP3 that sounds the same in every player. The session keeps its two
//! channels: transcription tells the speakers apart by them, so the mix is
//! only ever a copy.

use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::Path;

use anlg_audio_utils::{Source, mix_sample_f32};

const BLOCK_FRAMES: usize = 4_096;

/// Each frame of `interleaved` as one sample: the channels added, as the
/// recorder mixes them, and kept within full scale.
fn mix_down(interleaved: &[f32], channels: usize) -> Vec<f32> {
    interleaved
        .chunks(channels.max(1))
        .map(|frame| frame.iter().copied().fold(0.0, mix_sample_f32))
        .collect()
}

/// Writes the recording at `audio_path` to `target` as a single track. The
/// file appears only once it is complete.
pub fn export_single_track(audio_path: &Path, target: &Path) -> io::Result<()> {
    let source = anlg_audio_utils::source_from_path(audio_path).map_err(io::Error::other)?;
    let channels = usize::from(source.channels().get());
    let sample_rate = source.sample_rate().get();
    let mut encoder = anlg_mp3::MonoStreamEncoder::new(sample_rate).map_err(io::Error::other)?;

    let name = target
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "audio_export_no_file_name"))?;
    let partial = target.with_file_name(format!(".{}.part", name.to_string_lossy()));
    let written = (|| {
        let mut file = BufWriter::new(File::create(&partial)?);
        let mut samples = source.into_iter();
        let mut block = Vec::with_capacity(BLOCK_FRAMES * channels);
        let mut bytes = Vec::new();
        loop {
            block.clear();
            block.extend(samples.by_ref().take(BLOCK_FRAMES * channels));
            if block.is_empty() {
                break;
            }
            bytes.clear();
            encoder
                .encode_f32(&mix_down(&block, channels), &mut bytes)
                .map_err(io::Error::other)?;
            file.write_all(&bytes)?;
        }
        bytes.clear();
        encoder.flush(&mut bytes).map_err(io::Error::other)?;
        file.write_all(&bytes)?;
        file.into_inner()
            .map_err(|error| error.into_error())?
            .sync_all()
    })();
    match written.and_then(|()| std::fs::rename(&partial, target)) {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = std::fs::remove_file(&partial);
            Err(error)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn microphone_and_system_audio_become_one_track() {
        assert_eq!(mix_down(&[0.25, 0.5, -0.75, -0.5], 2), [0.75, -1.0]);
        assert_eq!(mix_down(&[0.1, 0.2], 1), [0.1, 0.2]);

        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("audio.wav");
        let mut writer = hound::WavWriter::create(
            &input,
            hound::WavSpec {
                channels: 2,
                sample_rate: 16_000,
                bits_per_sample: 32,
                sample_format: hound::SampleFormat::Float,
            },
        )
        .unwrap();
        for frame in 0..16_000 {
            let tone = 0.2 * (frame as f32 * 440.0 * std::f32::consts::TAU / 16_000.0).sin();
            writer.write_sample(tone).unwrap();
            writer.write_sample(tone).unwrap();
        }
        writer.finalize().unwrap();

        let output = dir.path().join("Meeting.mp3");
        export_single_track(&input, &output).unwrap();

        let decoded = anlg_audio_utils::source_from_path(&output).unwrap();
        assert_eq!(decoded.channels().get(), 1);
        let samples: Vec<f32> = decoded.collect();
        let middle = &samples[4_000..12_000];
        let rms = (middle.iter().map(|s| s * s).sum::<f32>() / middle.len() as f32).sqrt();
        // Both channels' 0.2 tone added: 0.4 peak, about 0.28 RMS.
        assert!((0.25..0.31).contains(&rms), "rms {rms}");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
    }
}
