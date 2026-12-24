//! Whether a dictation holds speech, so audio without any never reaches a
//! speech model, which tends to invent text for it ("Thank you."), and long
//! pauses cut before a whole clip is transcribed. Adapted from Hex (MIT,
//! Christopher Langton): the silence gate of `src/dictation.rs`, the speech
//! check of `src/transcription/speech_detector.rs` (with the Silero detector
//! the local batch server already uses instead of Hex's), and Skip long
//! pauses from `src/transcription/engine/streaming.rs` and
//! `src/transcription/pause_segmenter.rs`.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use anlg_audio_chunking::{Chunker, SpeechChunker, SpeechChunkingConfig};
use anlg_denoise::Denoiser;

use crate::recorder::SAMPLE_RATE;

/// A clip whose loudest 30 ms window reaches this level is handed to the
/// speech detector. Below it the clip's own noise floor decides: a built-in
/// microphone can record real speech at -51 to -60 dBFS while its room noise
/// sits 13-25 dB lower, which a fixed cutoff would throw away.
const SILENCE_THRESHOLD_DBFS: f32 = -50.0;
/// How far a window must rise above the clip's own noise floor to count as
/// speech there.
const SILENCE_RELATIVE_MARGIN_DB: f32 = 12.0;
/// The same over a room whose own noise is audible (at or above
/// [`SILENCE_RELATIVE_FLOOR_DBFS`]): a voice stands out less there, and steady
/// noise never moves this much.
const NOISY_RELATIVE_MARGIN_DB: f32 = 6.0;
/// No window quieter than this counts as speech over the floor, however quiet
/// the floor is, so a barely moving microphone never passes.
const SILENCE_RELATIVE_FLOOR_DBFS: f32 = -66.0;
/// Six 30 ms windows in one run over that relative threshold: 180 ms, the
/// speech detector's shortest speech rounded up to whole windows.
const SILENCE_SUSTAINED_WINDOWS: usize = 6;
const SILENCE_WINDOW_SAMPLES: usize = 480;
/// The quietest level a window reports; digital silence and a constant
/// offset sit here rather than at negative infinity.
const SILENCE_LEVEL_FLOOR_DBFS: f32 = -120.0;
/// The detector reads the recording in windows this long and stops at the
/// first one that holds speech.
const DETECTOR_WINDOW_SAMPLES: usize = SAMPLE_RATE as usize * 30;

/// What a recording holds, decided before it is transcribed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Speech {
    /// Nothing worth transcribing: it never got loud enough, or the speech
    /// detector heard nobody speak.
    None,
    /// The speech detector heard someone speak.
    Detected,
    /// Past the level gate, but the speech detector could not run.
    Unconfirmed,
}

/// The DC-removed level of each 30 ms window of a recording as it is written.
#[derive(Default)]
pub(crate) struct Levels {
    window: Vec<f32>,
    levels: Vec<f32>,
}

impl Levels {
    pub(crate) fn extend(&mut self, mut samples: &[f32]) {
        while !samples.is_empty() {
            let take = samples
                .len()
                .min(SILENCE_WINDOW_SAMPLES - self.window.len());
            self.window.extend_from_slice(&samples[..take]);
            samples = &samples[take..];
            if self.window.len() == SILENCE_WINDOW_SAMPLES {
                self.levels.push(window_level_dbfs(&self.window));
                self.window.clear();
            }
        }
    }

    pub(crate) fn gate(mut self) -> LevelGate {
        if !self.window.is_empty() {
            self.levels.push(window_level_dbfs(&self.window));
        }
        LevelGate::measure(&self.levels)
    }
}

/// The level gate over a recording: the fixed cutoff is met outright, or the
/// clip carries a run of sustained energy above its own noise floor to be
/// worth the speech detector's attention.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LevelGate {
    loudest_dbfs: f32,
    sustained_run_windows: usize,
}

impl LevelGate {
    fn measure(levels: &[f32]) -> Self {
        let loudest_dbfs = levels
            .iter()
            .copied()
            .fold(SILENCE_LEVEL_FLOOR_DBFS, f32::max);
        let sustained_run_windows = noise_floor_dbfs(levels)
            .map(|floor| {
                if floor >= SILENCE_RELATIVE_FLOOR_DBFS {
                    floor + NOISY_RELATIVE_MARGIN_DB
                } else {
                    (floor + SILENCE_RELATIVE_MARGIN_DB).max(SILENCE_RELATIVE_FLOOR_DBFS)
                }
            })
            .map_or(0, |threshold| longest_run_windows(levels, threshold));
        Self {
            loudest_dbfs,
            sustained_run_windows,
        }
    }

    fn reaches_fixed_threshold(&self) -> bool {
        self.loudest_dbfs >= SILENCE_THRESHOLD_DBFS
    }

    fn passes(&self) -> bool {
        self.reaches_fixed_threshold() || self.sustained_run_windows >= SILENCE_SUSTAINED_WINDOWS
    }

    /// What the recording holds, asking `detect` (whether it holds speech, or
    /// `None` when the detector cannot run) only once the level passes.
    pub(crate) fn judge(&self, detect: impl FnOnce() -> Option<bool>) -> Speech {
        if !self.passes() {
            tracing::info!(
                level_dbfs = self.loudest_dbfs,
                "discarding a dictation without speech: too quiet"
            );
            return Speech::None;
        }
        match detect() {
            Some(true) => Speech::Detected,
            Some(false) => {
                tracing::info!(
                    level_dbfs = self.loudest_dbfs,
                    "discarding a dictation without speech: none detected"
                );
                Speech::None
            }
            // A quiet dictation is still transcribed; what models invent for silence is
            // filtered from the text.
            None => Speech::Unconfirmed,
        }
    }
}

/// The most above-threshold windows in one contiguous run. A single quiet
/// window between loud ones is bridged but not counted; two in a row end the
/// run.
fn longest_run_windows(levels: &[f32], threshold: f32) -> usize {
    let (mut run, mut longest, mut bridged) = (0, 0, false);
    for &level in levels {
        if level >= threshold {
            run += 1;
            longest = longest.max(run);
            bridged = false;
        } else if run == 0 {
            bridged = false;
        } else if bridged {
            run = 0;
            bridged = false;
        } else {
            bridged = true;
        }
    }
    longest
}

/// The 10th-percentile window level, the clip's own noise floor. Windows at
/// the level floor (digital silence or a constant offset) don't define one.
fn noise_floor_dbfs(levels: &[f32]) -> Option<f32> {
    let mut audible: Vec<f32> = levels
        .iter()
        .copied()
        .filter(|&level| level > SILENCE_LEVEL_FLOOR_DBFS)
        .collect();
    if audible.is_empty() {
        return None;
    }
    audible.sort_by(f32::total_cmp);
    Some(audible[(audible.len() - 1) / 10])
}

fn window_level_dbfs(window: &[f32]) -> f32 {
    let count = window.len() as f64;
    let mean = window.iter().map(|&sample| f64::from(sample)).sum::<f64>() / count;
    let variance = window
        .iter()
        .map(|&sample| (f64::from(sample) - mean).powi(2))
        .sum::<f64>()
        / count;
    ((20.0 * variance.sqrt().max(1e-6).log10()) as f32).max(SILENCE_LEVEL_FLOOR_DBFS)
}

/// How the speech detector listens: how sure it must be that a frame holds
/// speech, and how long a silence ends speech. Set from Settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct VadTuning {
    pub(crate) threshold: f32,
    pub(crate) min_silence: Duration,
}

impl Default for VadTuning {
    fn default() -> Self {
        Self {
            threshold: 0.5,
            min_silence: Duration::from_millis(600),
        }
    }
}

static VAD_TUNING: Mutex<Option<VadTuning>> = Mutex::new(None);

/// Sets the speech detector's tuning, clamped to what it can use: a
/// threshold from 0.1 to 0.9 and a silence from 100 ms to 3 s.
pub(crate) fn set_vad_tuning(threshold: f32, min_silence_ms: u32) -> VadTuning {
    let tuning = VadTuning {
        threshold: if threshold.is_finite() {
            threshold.clamp(0.1, 0.9)
        } else {
            VadTuning::default().threshold
        },
        min_silence: Duration::from_millis(u64::from(min_silence_ms.clamp(100, 3_000))),
    };
    *VAD_TUNING.lock().unwrap_or_else(|e| e.into_inner()) = Some(tuning);
    tuning
}

pub(crate) fn vad_tuning() -> VadTuning {
    VAD_TUNING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .unwrap_or_default()
}

fn speech_chunking_config() -> SpeechChunkingConfig {
    let tuning = vad_tuning();
    SpeechChunkingConfig::speech(tuning.min_silence).with_threshold(tuning.threshold)
}

/// Whether the 16 kHz mono WAV at `path` holds speech by the Silero detector,
/// or `None` when it cannot tell.
pub(crate) fn detect_speech(path: &Path) -> Option<bool> {
    let run = || -> Result<bool, Box<dyn std::error::Error>> {
        let mut reader = hound::WavReader::open(path)?;
        let mut chunker = SpeechChunker::new(speech_chunking_config())?;
        let mut samples = reader.samples::<f32>();
        loop {
            let window = samples
                .by_ref()
                .take(DETECTOR_WINDOW_SAMPLES)
                .collect::<Result<Vec<_>, _>>()?;
            if window.is_empty() {
                return Ok(false);
            }
            if !chunker.chunk(&window, SAMPLE_RATE)?.is_empty() {
                return Ok(true);
            }
        }
    };
    run()
        .inspect_err(|error| tracing::warn!(%error, "dictation speech detection failed"))
        .ok()
}

/// 20 ms at 16 kHz.
const FRAME: usize = SAMPLE_RATE as usize / 50;
/// Pause audio kept after speech stops before a long pause is cut (2.5 s).
const PAUSE_HEAD: usize = 40_000;
/// Pause audio kept just before speech resumes after a cut (300 ms).
const PAUSE_TAIL: usize = 4_800;
/// How far above the noise floor a frame may sit and still count as quiet.
const QUIET_MARGIN_DB: f32 = 4.0;
/// Below this a frame is quiet whatever the floor.
const QUIET_MINIMUM_DB: f32 = -70.0;
const LOWEST_FLOOR_DB: f32 = -90.0;
/// Noise reduction takes at least this much off a frame of only noise; what it
/// leaves standing may be a voice no louder than the noise.
const NOISE_REDUCTION_DB: f32 = 8.0;
/// About 3 dB per second at 50 frames per second.
const FLOOR_RISE_DB_PER_FRAME: f32 = 0.06;

/// A dictation with each long pause cut to its first 2.5 s and last 300 ms,
/// and a trailing pause to its first 2.5 s. Only audio at the noise floor is
/// pause: speech over steady noise is never cut, nor is speech under it that
/// noise reduction brings out.
#[derive(Default)]
pub(crate) struct PauseCut {
    floor_db: Option<f32>,
    denoiser: Denoiser,
    frame: Vec<f32>,
    /// Quiet samples since the last frame above the noise floor.
    pause: usize,
    /// The newest pause samples past the head, kept if speech resumes.
    tail: VecDeque<f32>,
    dropped: usize,
    /// Whether any frame rose above the noise floor.
    heard: bool,
}

impl PauseCut {
    /// Takes `samples` and appends what is kept of them to `out`.
    pub(crate) fn feed(&mut self, mut samples: &[f32], out: &mut Vec<f32>) {
        while !samples.is_empty() {
            let take = samples.len().min(FRAME - self.frame.len());
            self.frame.extend_from_slice(&samples[..take]);
            samples = &samples[take..];
            if self.frame.len() == FRAME {
                self.cut_frame(out);
            }
        }
    }

    /// Appends the rest to `out`; how many samples were cut, or `None` when
    /// the clip should be transcribed whole: nothing was cut, or nothing rose
    /// above the noise floor, so the floor was misjudged.
    pub(crate) fn finish(mut self, out: &mut Vec<f32>) -> Option<usize> {
        if self.pause <= PAUSE_HEAD {
            out.append(&mut self.frame);
        } else {
            self.dropped += self.frame.len();
        }
        self.dropped += self.tail.len();
        (self.heard && self.dropped > 0).then_some(self.dropped)
    }

    fn cut_frame(&mut self, out: &mut Vec<f32>) {
        let quiet = self.quiet();
        self.heard |= !quiet;
        // Asked of every frame: noise reduction learns the noise as it goes.
        let hides_voice = self.hides_voice();
        if !quiet || hides_voice {
            out.extend(self.tail.drain(..));
            self.pause = 0;
            out.append(&mut self.frame);
            return;
        }
        self.pause += self.frame.len();
        if self.pause <= PAUSE_HEAD {
            out.append(&mut self.frame);
            return;
        }
        self.tail.extend(self.frame.drain(..));
        let overflow = self.tail.len().saturating_sub(PAUSE_TAIL);
        self.tail.drain(..overflow);
        self.dropped += overflow;
    }

    /// Whether the frame sits at the noise floor, which starts at the first
    /// frame, falls at once and rises slowly.
    fn quiet(&mut self) -> bool {
        let level_db = frame_level_db(&self.frame);
        let floor_db = match self.floor_db {
            Some(floor_db) if level_db >= floor_db => floor_db + FLOOR_RISE_DB_PER_FRAME,
            _ => level_db.max(LOWEST_FLOOR_DB),
        };
        self.floor_db = Some(floor_db);
        level_db <= (floor_db + QUIET_MARGIN_DB).max(QUIET_MINIMUM_DB)
    }

    /// Whether noise reduction leaves something standing in the frame.
    fn hides_voice(&mut self) -> bool {
        let level_db = frame_level_db(&self.frame);
        let clean_db = frame_level_db(&self.denoiser.process(&self.frame));
        level_db > QUIET_MINIMUM_DB && clean_db > level_db - NOISE_REDUCTION_DB
    }
}

/// Around the frame's mean, so a DC offset never hides the speech on it.
fn frame_level_db(frame: &[f32]) -> f32 {
    let count = frame.len().max(1) as f32;
    let mean = frame.iter().sum::<f32>() / count;
    let energy = frame
        .iter()
        .map(|sample| (sample - mean) * (sample - mean))
        .sum::<f32>()
        / count;
    if energy.is_finite() {
        10.0 * energy.max(1e-18).log10()
    } else {
        0.0
    }
}

/// Writes the 16 kHz mono WAV at `input` to `output` with its long pauses
/// cut; whether anything was cut. Without a cut, `output` is left for the
/// caller to remove.
pub(crate) fn skip_long_pauses(input: &Path, output: &Path) -> Result<bool, hound::Error> {
    let mut reader = hound::WavReader::open(input)?;
    let mut writer = hound::WavWriter::create(output, reader.spec())?;
    let mut cut = PauseCut::default();
    let mut kept = Vec::new();
    let mut samples = reader.samples::<f32>();
    loop {
        let block = samples
            .by_ref()
            .take(DETECTOR_WINDOW_SAMPLES)
            .collect::<Result<Vec<_>, _>>()?;
        if block.is_empty() {
            break;
        }
        cut.feed(&block, &mut kept);
        for sample in kept.drain(..) {
            writer.write_sample(sample)?;
        }
    }
    let Some(dropped) = cut.finish(&mut kept) else {
        return Ok(false);
    };
    for sample in kept {
        writer.write_sample(sample)?;
    }
    writer.finalize()?;
    tracing::info!(
        pauses_dropped_ms = dropped as u64 * 1_000 / u64::from(SAMPLE_RATE),
        "skipped long pauses before transcribing a dictation"
    );
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vad_tuning_is_clamped() {
        let tuning = set_vad_tuning(5.0, 10);
        assert!((tuning.threshold - 0.9).abs() < 1e-6);
        assert_eq!(tuning.min_silence, Duration::from_millis(100));
        let tuning = set_vad_tuning(f32::NAN, 10_000);
        assert!((tuning.threshold - 0.5).abs() < 1e-6);
        assert_eq!(tuning.min_silence, Duration::from_secs(3));
        set_vad_tuning(0.5, 600);
        assert_eq!(vad_tuning(), VadTuning::default());
    }

    /// Noise at about `level_db` dBFS RMS.
    fn noise(samples: usize, level_db: f32, seed: &mut u32) -> Vec<f32> {
        let amplitude = 10f32.powf(level_db / 20.0) * 3f32.sqrt();
        (0..samples)
            .map(|_| {
                *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (*seed as f32 / u32::MAX as f32 * 2.0 - 1.0) * amplitude
            })
            .collect()
    }

    fn tone(samples: usize) -> Vec<f32> {
        (0..samples)
            .map(|index| (index as f32 * 0.07).sin() * 0.3)
            .collect()
    }

    fn gate(samples: &[f32]) -> LevelGate {
        let mut levels = Levels::default();
        for chunk in samples.chunks(320) {
            levels.extend(chunk);
        }
        levels.gate()
    }

    #[test]
    fn silent_and_quiet_noise_clips_never_reach_the_detector() {
        let mut seed = 7;
        for clip in [
            vec![0.0; 32_000],
            vec![0.2; 32_000],
            noise(32_000, -62.0, &mut seed),
        ] {
            let speech = gate(&clip).judge(|| panic!("the detector must not run"));
            assert_eq!(speech, Speech::None);
        }
    }

    #[test]
    fn a_clip_past_the_level_gate_is_dropped_only_when_the_detector_hears_no_speech() {
        let mut seed = 11;
        let noisy = noise(32_000, -30.0, &mut seed);
        assert_eq!(gate(&noisy).judge(|| Some(false)), Speech::None);
        assert_eq!(gate(&noisy).judge(|| Some(true)), Speech::Detected);
        assert_eq!(gate(&noisy).judge(|| None), Speech::Unconfirmed);

        // Quiet speech over a quieter room passes on its noise floor: the
        // detector can drop it, but one that can't run never drops it unheard.
        let mut quiet = noise(16_000, -75.0, &mut seed);
        quiet.extend(noise(8_000, -55.0, &mut seed));
        quiet.extend(noise(16_000, -75.0, &mut seed));
        assert_eq!(gate(&quiet).judge(|| Some(true)), Speech::Detected);
        assert_eq!(gate(&quiet).judge(|| Some(false)), Speech::None);
        assert_eq!(gate(&quiet).judge(|| None), Speech::Unconfirmed);

        // Quiet speech close over a fan reaches the detector too.
        let mut fan = noise(16_000, -59.0, &mut seed);
        fan.extend(noise(8_000, -51.5, &mut seed));
        fan.extend(noise(16_000, -59.0, &mut seed));
        assert_eq!(gate(&fan).judge(|| Some(true)), Speech::Detected);
    }

    fn write_wav(path: &Path, samples: &[f32]) {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: SAMPLE_RATE,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut writer = hound::WavWriter::create(path, spec).unwrap();
        for sample in samples {
            writer.write_sample(*sample).unwrap();
        }
        writer.finalize().unwrap();
    }

    #[test]
    fn the_speech_detector_hears_speech_but_not_silence_or_noise() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("clip.wav");
        let mut seed = 3;
        write_wav(&path, &noise(48_000, -35.0, &mut seed));
        assert_eq!(detect_speech(&path), Some(false));
        write_wav(&path, &[0.0; 48_000]);
        assert_eq!(detect_speech(&path), Some(false));

        let mut speech =
            hound::WavReader::open(anlg_data::english_1::AUDIO_PART2_16000HZ_PATH).unwrap();
        let samples = speech
            .samples::<i16>()
            .map(|sample| f32::from(sample.unwrap()) / 32_768.0)
            .collect::<Vec<_>>();
        write_wav(&path, &samples);
        assert_eq!(detect_speech(&path), Some(true));
    }

    #[test]
    fn long_pauses_are_cut_to_their_ends_and_short_ones_kept() {
        // Speech, a 1 s pause, speech, a 10 s pause, speech, a 5 s trailing
        // pause.
        let mut clip = vec![0.0; 8_000];
        clip.extend(tone(16_000));
        clip.extend(vec![0.0; 16_000]);
        clip.extend(tone(16_000));
        clip.extend(vec![0.0; 160_000]);
        clip.extend(tone(16_000));
        clip.extend(vec![0.0; 80_000]);
        let mut cut = PauseCut::default();
        let mut kept = Vec::new();
        cut.feed(&clip, &mut kept);
        let dropped = cut.finish(&mut kept).expect("long pauses are cut");
        assert_eq!(
            dropped,
            (160_000 - PAUSE_HEAD - PAUSE_TAIL) + (80_000 - PAUSE_HEAD)
        );
        assert_eq!(kept.len(), clip.len() - dropped);
        assert_eq!(kept[..56_000], clip[..56_000]);
        let resumed = 56_000 + PAUSE_HEAD + PAUSE_TAIL;
        assert_eq!(kept[resumed..resumed + 16_000], clip[216_000..232_000]);

        // Steady noise is still a pause, once noise reduction has learned it.
        let mut seed = 9;
        let mut clip = noise(8_000, -40.0, &mut seed);
        clip.extend(tone(16_000));
        clip.extend(noise(160_000, -40.0, &mut seed));
        clip.extend(tone(16_000));
        let mut cut = PauseCut::default();
        cut.feed(&clip, &mut Vec::new());
        assert!(cut.finish(&mut Vec::new()) > Some(80_000));

        // Short pauses only, or nothing over the noise floor: kept whole.
        let mut seed = 5;
        for clip in [
            [
                vec![0.0; 8_000],
                tone(16_000),
                vec![0.0; 16_000],
                tone(16_000),
            ]
            .concat(),
            noise(100_000, -80.0, &mut seed),
        ] {
            let mut cut = PauseCut::default();
            let mut kept = Vec::new();
            cut.feed(&clip, &mut kept);
            assert_eq!(cut.finish(&mut kept), None);
        }
    }
}
