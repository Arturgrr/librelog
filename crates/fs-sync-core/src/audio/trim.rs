//! Cutting a session's recording down to one stretch. The original stays next
//! to the cut as `audio.untrimmed.<ext>` until the person keeps the cut or
//! undoes it, so a wrong cut never loses audio. A clip is the same cut saved
//! elsewhere, with the recording left as it is.

use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

use anlg_audio_utils::Source;

const BLOCK_FRAMES: usize = 4_096;
const UNTRIMMED_STEM: &str = "audio.untrimmed";
pub(super) const UNTRIMMED_ARTIFACTS: [&str; 3] = [
    "audio.untrimmed.mp3",
    "audio.untrimmed.wav",
    "audio.untrimmed.ogg",
];

/// The original recording of a cut not yet kept or undone.
pub fn untrimmed_path(session_dir: &Path) -> Option<PathBuf> {
    UNTRIMMED_ARTIFACTS
        .iter()
        .map(|name| session_dir.join(name))
        .find(|path| path.exists())
}

/// Replaces the session's recording with the part from `start_ms` to
/// `end_ms`, as an MP3 with the same channels, and sets the original aside.
pub fn trim(session_dir: &Path, start_ms: u64, end_ms: u64) -> io::Result<()> {
    if end_ms <= start_ms {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "audio_trim_empty_range",
        ));
    }
    if untrimmed_path(session_dir).is_some() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "audio_trim_pending",
        ));
    }
    let original = super::path(session_dir)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "audio_path_not_found"))?;
    let extension = original
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("mp3");
    let backup = session_dir.join(format!("{UNTRIMMED_STEM}.{extension}"));
    let partial = session_dir.join(".audio.trim.part");

    let written = write_range(&original, &partial, start_ms, end_ms);
    let swapped = written
        .and_then(|()| std::fs::rename(&original, &backup))
        .and_then(|()| {
            std::fs::rename(&partial, session_dir.join("audio.mp3")).inspect_err(|_| {
                let _ = std::fs::rename(&backup, &original);
            })
        });
    if swapped.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    swapped
}

/// Saves the part of the session's recording from `start_ms` to `end_ms` as
/// an MP3 at `target`, leaving the recording untouched. The clip is written
/// next to `target` first, so a failed export never leaves half a file there.
pub fn export_clip(
    session_dir: &Path,
    start_ms: u64,
    end_ms: u64,
    target: &Path,
) -> io::Result<()> {
    if end_ms <= start_ms {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "audio_clip_empty_range",
        ));
    }
    let source = super::path(session_dir)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "audio_path_not_found"))?;
    let file_name = target
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "audio_clip_target_name"))?;
    let mut partial_name = std::ffi::OsString::from(".");
    partial_name.push(file_name);
    partial_name.push(".part");
    let partial = target.with_file_name(partial_name);

    let written = write_range(&source, &partial, start_ms, end_ms)
        .and_then(|()| std::fs::rename(&partial, target));
    if written.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    written
}

/// The parts of the session's recording in `ranges` (start and end in
/// milliseconds), each as an MP3 in the same order, decoding the recording
/// once however many there are. A part past the end is empty.
pub fn clips(session_dir: &Path, ranges: &[(u64, u64)]) -> io::Result<Vec<Vec<u8>>> {
    if ranges.iter().any(|(start, end)| end <= start) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "audio_clip_empty_range",
        ));
    }
    let path = super::path(session_dir)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "audio_path_not_found"))?;
    let source = anlg_audio_utils::source_from_path(&path).map_err(io::Error::other)?;
    let channels = usize::from(source.channels().get());
    let sample_rate = source.sample_rate().get();
    let sample_at = |ms: u64| (ms as u128 * sample_rate as u128 / 1000) as usize * channels;
    let ranges: Vec<_> = ranges
        .iter()
        .map(|(start, end)| (sample_at(*start), sample_at(*end)))
        .collect();
    let first = ranges.iter().map(|range| range.0).min().unwrap_or(0);
    let last = ranges.iter().map(|range| range.1).max().unwrap_or(0);

    let mut samples = source.into_iter().skip(first).take(last - first);
    let mut clips = vec![Vec::new(); ranges.len()];
    let mut pending: Vec<Vec<f32>> = vec![Vec::new(); ranges.len()];
    let mut block = Vec::with_capacity(BLOCK_FRAMES * channels);
    let mut at = first;
    loop {
        block.clear();
        block.extend(samples.by_ref().take(BLOCK_FRAMES * channels));
        let end = at + block.len();
        for (index, (from, to)) in ranges.iter().enumerate() {
            let (from, until) = ((*from).max(at), (*to).min(end));
            if from < until {
                pending[index].extend_from_slice(&block[from - at..until - at]);
            }
            // Encoded as soon as it is whole, so few are held decoded.
            if (end >= *to || block.is_empty()) && !pending[index].is_empty() {
                let whole = std::mem::take(&mut pending[index]);
                encode(whole.into_iter(), channels, sample_rate, &mut clips[index])?;
            }
        }
        if block.is_empty() {
            return Ok(clips);
        }
        at = end;
    }
}

/// Keeps the cut: the original is deleted.
pub fn keep_trim(session_dir: &Path) -> io::Result<()> {
    match untrimmed_path(session_dir) {
        Some(backup) => std::fs::remove_file(backup),
        None => Ok(()),
    }
}

/// Undoes the cut: the original becomes the recording again.
pub fn undo_trim(session_dir: &Path) -> io::Result<()> {
    let Some(backup) = untrimmed_path(session_dir) else {
        return Ok(());
    };
    let name = backup
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix(UNTRIMMED_STEM))
        .map(|extension| format!("audio{extension}"))
        .ok_or_else(|| io::Error::other("audio_trim_backup_name"))?;
    match std::fs::remove_file(session_dir.join("audio.mp3")) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    std::fs::rename(backup, session_dir.join(name))
}

fn write_range(source_path: &Path, target: &Path, start_ms: u64, end_ms: u64) -> io::Result<()> {
    let source = anlg_audio_utils::source_from_path(source_path).map_err(io::Error::other)?;
    let channels = usize::from(source.channels().get());
    let sample_rate = source.sample_rate().get();
    let frame_at = |ms: u64| (ms as u128 * sample_rate as u128 / 1000) as usize;
    let (start, end) = (frame_at(start_ms), frame_at(end_ms));
    let samples = source
        .into_iter()
        .skip(start * channels)
        .take((end - start) * channels);
    let mut file = BufWriter::new(File::create(target)?);
    encode(samples, channels, sample_rate, &mut file)?;
    file.into_inner()
        .map_err(|error| error.into_error())?
        .sync_all()
}

/// Writes interleaved `samples` to `file` as an MP3.
fn encode(
    mut samples: impl Iterator<Item = f32>,
    channels: usize,
    sample_rate: u32,
    file: &mut impl Write,
) -> io::Result<()> {
    let mut bytes = Vec::new();
    let mut block = Vec::with_capacity(BLOCK_FRAMES * channels);
    match channels {
        1 => {
            let mut encoder =
                anlg_mp3::MonoStreamEncoder::new(sample_rate).map_err(io::Error::other)?;
            while next_block(&mut samples, &mut block, channels) {
                bytes.clear();
                encoder
                    .encode_f32(&block, &mut bytes)
                    .map_err(io::Error::other)?;
                file.write_all(&bytes)?;
            }
            bytes.clear();
            encoder.flush(&mut bytes).map_err(io::Error::other)?;
        }
        2 => {
            let mut encoder =
                anlg_mp3::StereoStreamEncoder::new(sample_rate).map_err(io::Error::other)?;
            while next_block(&mut samples, &mut block, channels) {
                let left: Vec<f32> = block.iter().step_by(2).copied().collect();
                let right: Vec<f32> = block.iter().skip(1).step_by(2).copied().collect();
                bytes.clear();
                encoder
                    .encode_f32(&left, &right, &mut bytes)
                    .map_err(io::Error::other)?;
                file.write_all(&bytes)?;
            }
            bytes.clear();
            encoder.flush(&mut bytes).map_err(io::Error::other)?;
        }
        other => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("audio_trim_unsupported_channels:{other}"),
            ));
        }
    }
    file.write_all(&bytes)
}

fn next_block(
    samples: &mut impl Iterator<Item = f32>,
    block: &mut Vec<f32>,
    channels: usize,
) -> bool {
    block.clear();
    block.extend(samples.by_ref().take(BLOCK_FRAMES * channels));
    !block.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_stereo_wav(path: &Path, seconds: u32) {
        let mut writer = hound::WavWriter::create(
            path,
            hound::WavSpec {
                channels: 2,
                sample_rate: 16_000,
                bits_per_sample: 32,
                sample_format: hound::SampleFormat::Float,
            },
        )
        .unwrap();
        for frame in 0..16_000 * seconds {
            let tone = 0.2 * (frame as f32 * 440.0 * std::f32::consts::TAU / 16_000.0).sin();
            writer.write_sample(tone).unwrap();
            writer.write_sample(-tone).unwrap();
        }
        writer.finalize().unwrap();
    }

    fn duration_seconds(path: &Path) -> f32 {
        let source = anlg_audio_utils::source_from_path(path).unwrap();
        let channels = source.channels().get() as f32;
        let rate = source.sample_rate().get() as f32;
        source.count() as f32 / channels / rate
    }

    #[test]
    fn a_cut_keeps_the_range_and_sets_the_original_aside() {
        let dir = tempfile::tempdir().unwrap();
        write_stereo_wav(&dir.path().join("audio.wav"), 4);

        trim(dir.path(), 1_000, 3_000).unwrap();

        let cut = dir.path().join("audio.mp3");
        assert_eq!(super::super::path(dir.path()), Some(cut.clone()));
        let seconds = duration_seconds(&cut);
        // MP3 pads a frame or so at each end.
        assert!((1.95..2.2).contains(&seconds), "{seconds}");
        assert_eq!(
            anlg_audio_utils::source_from_path(&cut)
                .unwrap()
                .channels()
                .get(),
            2
        );
        assert!(dir.path().join("audio.untrimmed.wav").exists());
        assert!(!dir.path().join(".audio.trim.part").exists());

        let pending = trim(dir.path(), 0, 500).unwrap_err();
        assert_eq!(pending.kind(), io::ErrorKind::AlreadyExists);
    }

    #[test]
    fn undo_brings_the_original_back() {
        let dir = tempfile::tempdir().unwrap();
        write_stereo_wav(&dir.path().join("audio.wav"), 2);
        trim(dir.path(), 0, 1_000).unwrap();

        undo_trim(dir.path()).unwrap();

        assert!(!dir.path().join("audio.mp3").exists());
        assert!(untrimmed_path(dir.path()).is_none());
        let restored = dir.path().join("audio.wav");
        assert_eq!(super::super::path(dir.path()), Some(restored.clone()));
        assert!((duration_seconds(&restored) - 2.0).abs() < 0.01);
    }

    #[test]
    fn keeping_the_cut_deletes_the_original() {
        let dir = tempfile::tempdir().unwrap();
        write_stereo_wav(&dir.path().join("audio.wav"), 2);
        trim(dir.path(), 500, 1_500).unwrap();

        keep_trim(dir.path()).unwrap();

        assert!(untrimmed_path(dir.path()).is_none());
        assert!(dir.path().join("audio.mp3").exists());
    }

    #[test]
    fn a_clip_saves_the_range_and_leaves_the_recording_alone() {
        let dir = tempfile::tempdir().unwrap();
        write_stereo_wav(&dir.path().join("audio.wav"), 4);
        let out = tempfile::tempdir().unwrap();
        let clip = out.path().join("clip.mp3");

        export_clip(dir.path(), 1_000, 2_500, &clip).unwrap();

        let seconds = duration_seconds(&clip);
        assert!((1.45..1.7).contains(&seconds), "{seconds}");
        assert!((duration_seconds(&dir.path().join("audio.wav")) - 4.0).abs() < 0.01);
        assert!(untrimmed_path(dir.path()).is_none());
        assert!(!out.path().join(".clip.mp3.part").exists());
        assert!(export_clip(dir.path(), 2_000, 2_000, &clip).is_err());
    }

    #[test]
    fn several_clips_come_from_one_pass_in_the_order_asked() {
        let dir = tempfile::tempdir().unwrap();
        write_stereo_wav(&dir.path().join("audio.wav"), 6);

        let ranges = [(4_000, 5_000), (500, 2_500), (2_000, 2_500), (9_000, 9_500)];
        let made = clips(dir.path(), &ranges).unwrap();

        for (clip, expected) in made.iter().zip([1.0, 2.0, 0.5]) {
            let path = dir.path().join("clip.mp3");
            std::fs::write(&path, clip).unwrap();
            let seconds = duration_seconds(&path);
            assert!(
                (expected - 0.05..expected + 0.2).contains(&seconds),
                "{seconds}"
            );
        }
        assert!(made[3].is_empty());
        assert!(clips(dir.path(), &[(5, 5)]).is_err());
        let empty = tempfile::tempdir().unwrap();
        let missing = clips(empty.path(), &[(0, 500)]).unwrap_err();
        assert_eq!(missing.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn an_empty_range_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        write_stereo_wav(&dir.path().join("audio.wav"), 1);
        assert!(trim(dir.path(), 800, 800).is_err());
        assert!(dir.path().join("audio.wav").exists());
    }
}
