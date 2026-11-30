//! A long dictation to a model without live text, transcribed a piece at a
//! time while it records: each piece ends in the middle of a pause, and is
//! transcribed in the background as soon as it closes, so the stop only
//! waits for the last piece. A dictation shorter than a piece is transcribed
//! whole, as before. The pause detection is Hex's (see `PauseCutter`).

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use futures_util::StreamExt;
use owhisper_interface::ListenParams;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::recorder::SAMPLE_RATE;

/// Where the pieces of a dictation are transcribed: the on-device server's
/// `/v1/listen`, as the whole recording would be.
#[derive(Clone, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PiecesConfig {
    pub base_url: String,
    pub params: ListenParams,
}

type Transcribe = Arc<
    dyn Fn(PathBuf) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send>> + Send + Sync,
>;

pub struct Pieces {
    cutter: PauseCutter,
    /// The audio since the last cut, from `start` on.
    current: Vec<f32>,
    start: usize,
    cut: bool,
    sender: Option<mpsc::UnboundedSender<Vec<f32>>>,
    /// The samples sent and not transcribed yet.
    pending: Arc<AtomicUsize>,
    task: Option<tauri::async_runtime::JoinHandle<Option<Vec<String>>>>,
    cancellation: CancellationToken,
    minimum_wait: Duration,
}

impl Pieces {
    pub fn start(config: PiecesConfig) -> Self {
        let PiecesConfig {
            base_url,
            mut params,
        } = config;
        params.channels = 1;
        params.sample_rate = SAMPLE_RATE;
        let params = Arc::new(params);
        let base_url: Arc<str> = base_url.into();
        Self::with_transcriber(Arc::new(move |path| {
            let params = params.clone();
            let base_url = base_url.clone();
            Box::pin(async move { transcribe(&base_url, &params, &path).await })
        }))
    }

    fn with_transcriber(transcribe: Transcribe) -> Self {
        let (sender, receiver) = mpsc::unbounded_channel();
        let cancellation = CancellationToken::new();
        let cancelled = cancellation.clone();
        let pending = Arc::new(AtomicUsize::new(0));
        let transcribed = pending.clone();
        let task = tauri::async_runtime::spawn(async move {
            tokio::select! {
                biased;
                _ = cancelled.cancelled() => None,
                texts = transcribe_in_order(receiver, transcribe, transcribed) => texts,
            }
        });
        Self {
            cutter: PauseCutter::default(),
            current: Vec::new(),
            start: 0,
            cut: false,
            sender: Some(sender),
            pending,
            task: Some(task),
            cancellation,
            minimum_wait: MINIMUM_FINISH_WAIT,
        }
    }

    fn send(&self, piece: Vec<f32>) {
        if let Some(sender) = &self.sender {
            self.pending.fetch_add(piece.len(), Ordering::SeqCst);
            let _ = sender.send(piece);
        }
    }

    /// The next recorded samples; a piece that closes in them starts
    /// transcribing.
    pub fn push(&mut self, samples: &[f32]) {
        if self.sender.is_none() {
            return;
        }
        self.current.extend_from_slice(samples);
        let Some(cut) = self.cutter.push(samples) else {
            // Without a pause to cut at, the recording is transcribed whole
            // rather than held here as well.
            if self.current.len() > samples_in(LONGEST_PIECE) {
                self.give_up();
            }
            return;
        };
        let rest = self.current.split_off(cut - self.start);
        let piece = std::mem::replace(&mut self.current, rest);
        self.start = cut;
        self.cut = true;
        self.send(piece);
    }

    fn give_up(&mut self) {
        self.sender = None;
        self.current = Vec::new();
        self.cancellation.cancel();
    }

    /// The whole dictation's text, once its last piece is transcribed;
    /// `None` when it never grew past one piece, or a piece failed, so the
    /// recording is transcribed whole.
    /// A stuck server gives up after a while too, scaled to the audio still
    /// to transcribe.
    pub async fn finish(mut self) -> Option<String> {
        if !self.cut {
            return None;
        }
        let last = std::mem::take(&mut self.current);
        self.send(last);
        self.sender.take()?;
        let pending = Duration::from_secs_f64(
            self.pending.load(Ordering::SeqCst) as f64 / f64::from(SAMPLE_RATE),
        );
        let wait = self.minimum_wait.max(pending * FINISH_WAIT_PER_AUDIO);
        let task = self.task.take()?;
        let Ok(texts) = tokio::time::timeout(wait, task).await else {
            tracing::warn!(?wait, "the dictation pieces took too long to transcribe");
            return None;
        };
        let texts = texts.ok()??;
        // Models invent text for a piece that is mostly a pause, as for a
        // silent recording. A piece before the last is 10 s or more, so one
        // that is only a thanks is such a piece.
        let last = texts.len().saturating_sub(1);
        Some(
            texts
                .iter()
                .enumerate()
                .map(|(index, text)| {
                    anlg_dictation_core::credits::drop_ghost_text(text, index == last)
                })
                .filter(|text| !text.is_empty())
                .collect::<Vec<_>>()
                .join(" "),
        )
    }
}

impl Drop for Pieces {
    fn drop(&mut self) {
        self.cancellation.cancel();
    }
}

/// One piece at a time, so a piece never waits behind a later one and the
/// texts stay in the order spoken. After a failure the rest is not sent.
async fn transcribe_in_order(
    mut receiver: mpsc::UnboundedReceiver<Vec<f32>>,
    transcribe: Transcribe,
    pending: Arc<AtomicUsize>,
) -> Option<Vec<String>> {
    let mut texts = Vec::new();
    let mut failed = false;
    while let Some(piece) = receiver.recv().await {
        let length = piece.len();
        if failed {
            pending.fetch_sub(length, Ordering::SeqCst);
            continue;
        }
        let text = match write_piece(piece).await {
            Ok(file) => {
                let text = transcribe(file.to_path_buf()).await;
                drop(file);
                text
            }
            Err(error) => Err(error),
        };
        pending.fetch_sub(length, Ordering::SeqCst);
        match text {
            Ok(text) => texts.push(text),
            Err(error) => {
                tracing::warn!(%error, "a dictation piece could not be transcribed");
                failed = true;
            }
        }
    }
    (!failed).then_some(texts)
}

async fn write_piece(piece: Vec<f32>) -> Result<tempfile::TempPath, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let file = tempfile::Builder::new()
            .prefix("librelog-dictation-piece-")
            .suffix(".wav")
            .tempfile()
            .map_err(|error| error.to_string())?
            .into_temp_path();
        let mut writer = hound::WavWriter::create(
            &file,
            hound::WavSpec {
                channels: 1,
                sample_rate: SAMPLE_RATE,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .map_err(|error| error.to_string())?;
        for sample in piece {
            writer
                .write_sample((sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)).round() as i16)
                .map_err(|error| error.to_string())?;
        }
        writer.finalize().map_err(|error| error.to_string())?;
        Ok(file)
    })
    .await
    .map_err(|error| error.to_string())?
}

async fn transcribe(base_url: &str, params: &ListenParams, path: &Path) -> Result<String, String> {
    use owhisper_interface::batch_stream::BatchStreamEvent;

    let mut events =
        owhisper_client::WhisperCppAdapter::transcribe_file_streaming(base_url, params, path)
            .await
            .map_err(|error| error.to_string())?;
    while let Some(event) = events.next().await {
        match event.map_err(|error| error.to_string())? {
            event @ BatchStreamEvent::Result { .. } => {
                return Ok(event.text().unwrap_or_default().to_string());
            }
            BatchStreamEvent::Error { error_message, .. } => return Err(error_message),
            _ => {}
        }
    }
    Err("the transcription ended without a result".into())
}

// From Hex's `src/transcription/pause_segmenter.rs` (MIT, Copyright (c) 2026
// Christopher Langton), with longer pieces for dictation.
const FRAME_SAMPLES: usize = SAMPLE_RATE as usize / 50;
const SPEECH_MARGIN_DB: f32 = 12.0;
const MINIMUM_SPEECH_DB: f32 = -55.0;
const LOWEST_FLOOR_DB: f32 = -90.0;
/// About 3 dB per second at 50 frames per second.
const FLOOR_RISE_DB_PER_FRAME: f32 = 0.06;
/// No piece is shorter, so a dictation under it is transcribed whole.
const MINIMUM_PIECE: Duration = Duration::from_secs(10);
const PAUSE: Duration = Duration::from_millis(600);
const LONG_PIECE: Duration = Duration::from_secs(20);
const LONG_PIECE_PAUSE: Duration = Duration::from_millis(300);
/// Audio without a pause this long is transcribed whole instead.
const LONGEST_PIECE: Duration = Duration::from_secs(60);
const MINIMUM_FINISH_WAIT: Duration = Duration::from_secs(15);
const FINISH_WAIT_PER_AUDIO: u32 = 3;

/// Finds the pauses to cut at. Speech is any 20 ms frame at least 12 dB above
/// an adaptive noise floor and never quieter than -55 dBFS. The floor starts
/// at the first frame, falls immediately and rises slowly, so speech between
/// word gaps can't drag it up to the speech level. A cut lands in the middle
/// of a pause, so both pieces keep some of its silence and no word is split.
#[derive(Default)]
struct PauseCutter {
    floor_db: Option<f32>,
    frame: Vec<f32>,
    position: usize,
    piece_start: usize,
    silent_frames: usize,
    heard_speech: bool,
}

impl PauseCutter {
    /// The last cut in `samples`, counted from the first sample pushed.
    fn push(&mut self, mut samples: &[f32]) -> Option<usize> {
        let mut cut = None;
        while !samples.is_empty() {
            let take = samples.len().min(FRAME_SAMPLES - self.frame.len());
            self.frame.extend_from_slice(&samples[..take]);
            samples = &samples[take..];
            if self.frame.len() == FRAME_SAMPLES {
                cut = self.complete_frame().or(cut);
                self.frame.clear();
            }
        }
        cut
    }

    fn complete_frame(&mut self) -> Option<usize> {
        self.position += FRAME_SAMPLES;
        if self.is_speech() {
            self.silent_frames = 0;
            self.heard_speech = true;
            return None;
        }
        self.silent_frames += 1;
        let piece = self.position - self.piece_start;
        let pause = if piece >= samples_in(LONG_PIECE) {
            LONG_PIECE_PAUSE
        } else {
            PAUSE
        };
        if !self.heard_speech
            || piece < samples_in(MINIMUM_PIECE)
            || self.silent_frames * FRAME_SAMPLES < samples_in(pause)
        {
            return None;
        }
        let cut = self.position - self.silent_frames * FRAME_SAMPLES / 2;
        self.piece_start = cut;
        self.silent_frames = 0;
        self.heard_speech = false;
        Some(cut)
    }

    /// Against the floor after the frame. The level leaves out DC, which
    /// some microphones carry far louder than the speech on it.
    fn is_speech(&mut self) -> bool {
        let count = self.frame.len() as f32;
        let mean = self.frame.iter().sum::<f32>() / count;
        let energy = self
            .frame
            .iter()
            .map(|sample| (sample - mean) * (sample - mean))
            .sum::<f32>()
            / count;
        let level_db = if energy.is_finite() {
            10.0 * energy.max(1e-18).log10()
        } else {
            0.0
        };
        let floor_db = match self.floor_db {
            Some(floor_db) if level_db >= floor_db => floor_db + FLOOR_RISE_DB_PER_FRAME,
            _ => level_db.max(LOWEST_FLOOR_DB),
        };
        self.floor_db = Some(floor_db);
        level_db > (floor_db + SPEECH_MARGIN_DB).max(MINIMUM_SPEECH_DB)
    }
}

const fn samples_in(duration: Duration) -> usize {
    duration.as_millis() as usize * SAMPLE_RATE as usize / 1_000
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    /// Deterministic noise at `level_db` dBFS RMS.
    fn noise(duration_ms: usize, level_db: f32, seed: &mut u32) -> Vec<f32> {
        let amplitude = 10f32.powf(level_db / 20.0) * 3f32.sqrt();
        (0..duration_ms * SAMPLE_RATE as usize / 1_000)
            .map(|_| {
                *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                amplitude * ((*seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0)
            })
            .collect()
    }

    /// `(speech_ms, pause_ms)` pairs: syllable-like bursts with 60 ms dips
    /// to a quiet room between them.
    fn utterance(parts: &[(usize, usize)]) -> Vec<f32> {
        let mut seed = 7;
        let mut audio = Vec::new();
        for &(speech, pause) in parts {
            let mut remaining = speech;
            while remaining > 0 {
                let burst = remaining.min(240);
                audio.extend(noise(burst, -20.0, &mut seed));
                remaining -= burst;
                if remaining > 0 {
                    let dip = remaining.min(60);
                    audio.extend(noise(dip, -70.0, &mut seed));
                    remaining -= dip;
                }
            }
            audio.extend(noise(pause, -70.0, &mut seed));
        }
        audio
    }

    /// Answers each piece with its length in milliseconds, after `delay`.
    fn lengths(delay: Duration, seen: Arc<Mutex<Vec<usize>>>) -> Transcribe {
        Arc::new(move |path| {
            let seen = seen.clone();
            Box::pin(async move {
                tokio::time::sleep(delay).await;
                let reader = hound::WavReader::open(&path).map_err(|error| error.to_string())?;
                let ms = reader.duration() as usize * 1_000 / SAMPLE_RATE as usize;
                seen.lock().unwrap().push(ms);
                Ok(format!("{ms}"))
            })
        })
    }

    fn record(pieces: &mut Pieces, audio: &[f32]) {
        for buffer in audio.chunks(320) {
            pieces.push(buffer);
        }
    }

    #[tokio::test]
    async fn a_long_dictation_is_cut_at_its_pauses_and_joined_without_losing_audio() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let mut pieces = Pieces::with_transcriber(lengths(Duration::ZERO, seen.clone()));
        // A pause before 10 s of piece doesn't cut; after 20 s a short one does.
        let audio = utterance(&[(4_000, 700), (7_000, 700), (20_000, 350), (3_000, 0)]);
        record(&mut pieces, &audio);

        let text = pieces.finish().await.unwrap();
        let seen = seen.lock().unwrap().clone();
        assert_eq!(seen.len(), 3, "{seen:?}");
        // Cut at 12.0 s, in the middle of the 600 ms of pause it waited for,
        // then at 32.55 s, 150 ms into a 300 ms one.
        assert_eq!(&seen[..2], &[12_000, 20_550]);
        assert_eq!(
            seen.iter().sum::<usize>(),
            audio.len() * 1_000 / SAMPLE_RATE as usize
        );
        assert_eq!(
            text,
            seen.iter()
                .map(usize::to_string)
                .collect::<Vec<_>>()
                .join(" ")
        );
    }

    #[tokio::test]
    async fn short_dictations_and_failed_pieces_fall_back_to_the_whole_recording() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let mut short = Pieces::with_transcriber(lengths(Duration::ZERO, seen.clone()));
        record(&mut short, &utterance(&[(4_000, 700), (4_000, 0)]));
        assert_eq!(short.finish().await, None);
        assert!(seen.lock().unwrap().is_empty());

        let mut failing =
            Pieces::with_transcriber(Arc::new(|_| Box::pin(async { Err("busy".to_string()) })));
        record(&mut failing, &utterance(&[(11_000, 700), (2_000, 0)]));
        assert_eq!(failing.finish().await, None);
    }

    #[tokio::test]
    async fn a_cancelled_dictation_stops_transcribing_its_pieces() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let mut pieces =
            Pieces::with_transcriber(lengths(Duration::from_millis(200), seen.clone()));
        record(&mut pieces, &utterance(&[(11_000, 700), (2_000, 0)]));
        drop(pieces);
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert!(seen.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_piece_that_is_only_ghost_text_is_dropped() {
        let answers = Arc::new(Mutex::new(vec![
            "Hello there. Subtitles by the Amara.org community",
            "Thank you.",
            "Thank you.",
        ]));
        let mut pieces = Pieces::with_transcriber(Arc::new(move |_| {
            let answer = answers.lock().unwrap().remove(0);
            Box::pin(async move { Ok(answer.to_string()) })
        }));
        record(
            &mut pieces,
            &utterance(&[(11_000, 700), (11_000, 700), (2_000, 0)]),
        );
        assert_eq!(pieces.finish().await.unwrap(), "Hello there. Thank you.");
    }

    #[tokio::test(start_paused = true)]
    async fn a_stuck_server_falls_back_to_the_whole_recording() {
        let mut pieces = Pieces::with_transcriber(Arc::new(|_| {
            Box::pin(std::future::pending::<Result<String, String>>())
        }));
        record(&mut pieces, &utterance(&[(11_000, 700), (2_000, 0)]));
        assert_eq!(pieces.finish().await, None);
    }

    #[tokio::test]
    async fn a_minute_without_a_pause_falls_back_to_the_whole_recording() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let mut pieces = Pieces::with_transcriber(lengths(Duration::ZERO, seen.clone()));
        let audio = utterance(&[(11_000, 700), (61_000, 700), (2_000, 0)]);
        record(&mut pieces, &audio);
        assert_eq!(pieces.finish().await, None);
    }
}
