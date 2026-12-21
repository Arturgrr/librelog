//! Whisper-style providers (Groq, Together) write words into silence: a muted
//! microphone or a call with no remote audio comes back as invented sentences.
//! Before uploading to them, a channel that stayed silent is dropped, and a
//! recording that is silent everywhere is not sent at all.

use std::path::Path;

use super::local::{ResampledChannelFile, audio_rms, resample_audio_to_channel_files_until};

/// Below this RMS (about -60 dBFS) a whole channel counts as silence.
const SILENT_CHANNEL_MAX_RMS: f64 = 0.001;

pub(in crate::batch) enum ChannelPlan {
    /// Every channel has sound: upload the recording as it is.
    Unchanged,
    /// Nothing to transcribe.
    AllSilent,
    /// Only this channel has sound: upload it alone, keeping its index.
    Only {
        channel: usize,
        file: ResampledChannelFile,
    },
}

pub(in crate::batch) fn plan_silent_channels(file_path: &str) -> Result<ChannelPlan, String> {
    let source = anlg_audio_utils::source_from_path(file_path).map_err(|e| e.to_string())?;
    let files = resample_audio_to_channel_files_until(file_path, source, || false)?;
    let mut loud = Vec::new();
    for (index, file) in files.into_iter().enumerate() {
        if channel_rms(file.file.path())? >= SILENT_CHANNEL_MAX_RMS {
            loud.push((index, file));
        }
    }
    Ok(match loud.len() {
        0 => ChannelPlan::AllSilent,
        1 => {
            let (channel, file) = loud.pop().expect("one loud channel");
            ChannelPlan::Only { channel, file }
        }
        _ => ChannelPlan::Unchanged,
    })
}

fn channel_rms(path: &Path) -> Result<f64, String> {
    let mut reader = hound::WavReader::open(path).map_err(|e| e.to_string())?;
    let samples = reader
        .samples::<f32>()
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    Ok(audio_rms(&samples))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_stereo(path: &Path, left: f32, right: f32) {
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 16_000,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut writer = hound::WavWriter::create(path, spec).unwrap();
        for index in 0..16_000 {
            let wave = ((index as f32) * 0.05).sin();
            writer.write_sample(wave * left).unwrap();
            writer.write_sample(wave * right).unwrap();
        }
        writer.finalize().unwrap();
    }

    #[test]
    fn keeps_only_the_channel_with_sound() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("call.wav");

        write_stereo(&path, 0.0, 0.5);
        match plan_silent_channels(path.to_str().unwrap()).unwrap() {
            ChannelPlan::Only { channel, .. } => assert_eq!(channel, 1),
            _ => panic!("expected only the remote channel"),
        }

        write_stereo(&path, 0.0, 0.0);
        assert!(matches!(
            plan_silent_channels(path.to_str().unwrap()).unwrap(),
            ChannelPlan::AllSilent
        ));

        write_stereo(&path, 0.4, 0.5);
        assert!(matches!(
            plan_silent_channels(path.to_str().unwrap()).unwrap(),
            ChannelPlan::Unchanged
        ));
    }
}
