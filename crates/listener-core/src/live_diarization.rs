//! Telling voices apart while a meeting records, for engines that return no
//! speakers of their own (the on-device ones). Each finished stretch of speech
//! is cut where the voice changes, and each piece joins the closest voice heard
//! so far or starts a new one, so no speaker count is needed. Providers that
//! diarize keep their own labels: only unlabeled words change.

use std::collections::VecDeque;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use owhisper_interface::stream::{StreamResponse, Word};

/// Turns 16 kHz mono speech into a voice embedding. Implemented by the app,
/// which owns the embedding model.
pub trait SpeakerEmbedder: Send {
    fn embed(&mut self, samples: &[f32]) -> Option<Vec<f32>>;
}

const SAMPLE_RATE: usize = crate::actors::SAMPLE_RATE as usize;
// Long enough to cover a final result arriving a few seconds after the speech.
const BUFFER_SECONDS: usize = 30;
// Shorter speech gives an embedding too noisy to compare at all.
const MIN_SPAN_SECONDS: f64 = 0.5;
// Shorter speech may join a voice it clearly matches but never starts one.
const MIN_NEW_VOICE_SECONDS: f64 = 1.0;
// A second person on the microphone changes who a sentence is credited to, so
// it takes more evidence than one more voice in the call.
const MIN_NEW_MIC_VOICE_SECONDS: f64 = 1.5;
// Longer stretches are heard window by window to find where the voice changes.
const WINDOW_SECONDS: f64 = 2.0;
const WINDOW_HOP_SECONDS: f64 = 1.0;
const MIN_SPLIT_SECONDS: f64 = WINDOW_SECONDS + WINDOW_HOP_SECONDS;
// The cosine distance the bundled diarizer clusters with (pyannote-local's
// DiarizationConfig::clustering_threshold), so live and settled labels agree.
const SAME_VOICE_MAX_DISTANCE: f32 = 0.7045;
const SHORT_SPAN_MAX_DISTANCE: f32 = 0.5;
const MIC_CHANNEL: i32 = 0;
/// The call channel of a microphone-and-system-audio stream.
const REMOTE_CHANNEL: i32 = 1;
// Mirrors REMOTE_SILENCE_MAX_SECONDS in listener2-core: once the far end has
// said more than this it is a call, and the settled transcript credits the
// whole microphone to its owner, so the live one does too.
const IN_PERSON_MAX_REMOTE_SECONDS: f64 = 3.0;
// A result this late means the machine cannot tell voices apart and transcribe
// at once. The transcript matters more.
const MAX_LAG: Duration = Duration::from_secs(4);

/// The voices heard so far. They outlive any one listener, so a person keeps
/// their label when the transcription reconnects.
#[derive(Default)]
pub struct LiveVoices {
    remote: VoiceClusters,
    mic: VoiceClusters,
    remote_speech_seconds: f64,
}

pub type SharedLiveVoices = Arc<Mutex<LiveVoices>>;

pub struct LiveDiarizer {
    embedder: Box<dyn SpeakerEmbedder>,
    voices: SharedLiveVoices,
    remote: RecentAudio,
    /// `None` when headphones are on: nobody else reaches the microphone.
    mic: Option<RecentAudio>,
}

impl LiveDiarizer {
    /// `stream_offset_secs` is the session time the stream's first sample was
    /// heard at; results are timed against the session.
    pub fn new(
        embedder: Box<dyn SpeakerEmbedder>,
        voices: SharedLiveVoices,
        stream_offset_secs: f64,
        mic_isolated: bool,
    ) -> Self {
        Self {
            embedder,
            voices,
            remote: RecentAudio::starting_at(stream_offset_secs),
            mic: (!mic_isolated).then(|| RecentAudio::starting_at(stream_offset_secs)),
        }
    }

    /// Keeps the audio sent to the stream, as 16-bit little-endian PCM.
    pub fn push(&mut self, mic: &[u8], remote: &[u8]) {
        self.remote.push(remote);
        if let Some(audio) = &mut self.mic {
            audio.push(mic);
        }
    }

    /// Gives the unlabeled words of a final result a voice. On the microphone
    /// voice 0 is the first one heard, taken for the owner's. Says whether the
    /// result came from the microphone and got voices.
    pub fn label(&mut self, response: &mut StreamResponse) -> bool {
        let StreamResponse::TranscriptResponse {
            is_final: true,
            channel,
            channel_index,
            ..
        } = response
        else {
            return false;
        };
        let Some(words) = channel
            .alternatives
            .first_mut()
            .map(|alternative| &mut alternative.words)
        else {
            return false;
        };
        if words.is_empty() || words.iter().any(|word| word.speaker.is_some()) {
            return false;
        }
        let Ok(mut voices) = self.voices.lock() else {
            return false;
        };
        let audio = match channel_index.first() {
            Some(&REMOTE_CHANNEL) => {
                voices.remote_speech_seconds += words
                    .iter()
                    .map(|word| (word.end - word.start).max(0.0))
                    .sum::<f64>();
                &self.remote
            }
            Some(&MIC_CHANNEL) if voices.remote_speech_seconds <= IN_PERSON_MAX_REMOTE_SECONDS => {
                match &self.mic {
                    Some(audio) => audio,
                    None => return false,
                }
            }
            _ => return false,
        };
        let on_mic = channel_index.first() == Some(&MIC_CHANNEL);

        for turn in voice_turns(self.embedder.as_mut(), audio, words) {
            let LiveVoices { remote, mic, .. } = &mut *voices;
            let voice = if on_mic {
                // The far end coming back through the speakers is nobody new.
                if remote.distance(&turn.embedding) < mic.distance(&turn.embedding)
                    && remote.distance(&turn.embedding) <= SAME_VOICE_MAX_DISTANCE
                {
                    None
                } else {
                    mic.assign(&turn.embedding, turn.seconds, MIN_NEW_MIC_VOICE_SECONDS)
                }
            } else {
                remote.assign(&turn.embedding, turn.seconds, MIN_NEW_VOICE_SECONDS)
            };
            for word in &mut words[turn.words] {
                word.speaker = voice.map(|voice| voice as i32);
            }
        }
        on_mic && words.iter().any(|word| word.speaker.is_some())
    }
}

struct RecentAudio {
    samples: VecDeque<f32>,
    /// The session sample `samples[0]` was heard at.
    start: usize,
}

impl RecentAudio {
    fn starting_at(seconds: f64) -> Self {
        Self {
            samples: VecDeque::with_capacity(SAMPLE_RATE * BUFFER_SECONDS),
            start: (seconds.max(0.0) * SAMPLE_RATE as f64) as usize,
        }
    }

    fn push(&mut self, pcm: &[u8]) {
        self.samples.extend(
            pcm.chunks_exact(2)
                .map(|bytes| f32::from(i16::from_le_bytes([bytes[0], bytes[1]])) / 32768.0),
        );
        let excess = self
            .samples
            .len()
            .saturating_sub(SAMPLE_RATE * BUFFER_SECONDS);
        self.samples.drain(..excess);
        self.start += excess;
    }

    fn between(&self, start: f64, end: f64) -> Option<Vec<f32>> {
        let first = (start.max(0.0) * SAMPLE_RATE as f64) as usize;
        let last = (end.max(0.0) * SAMPLE_RATE as f64) as usize;
        let from = first.checked_sub(self.start)?;
        let to = last.saturating_sub(self.start).min(self.samples.len());
        (to > from).then(|| self.samples.range(from..to).copied().collect())
    }
}

struct VoiceTurn {
    words: Range<usize>,
    seconds: f64,
    embedding: Vec<f32>,
}

/// Cuts a result where the voice changes. Results without a change come back
/// as one turn; words with too little audio behind them come back in none.
fn voice_turns(
    embedder: &mut dyn SpeakerEmbedder,
    audio: &RecentAudio,
    words: &[Word],
) -> Vec<VoiceTurn> {
    let start = words.iter().map(|word| word.start).fold(f64::MAX, f64::min);
    let end = words.iter().map(|word| word.end).fold(f64::MIN, f64::max);
    if end - start < MIN_SPAN_SECONDS {
        return Vec::new();
    }
    let Some(samples) = audio.between(start, end) else {
        return Vec::new();
    };
    let seconds = samples.len() as f64 / SAMPLE_RATE as f64;
    if seconds < MIN_SPLIT_SECONDS {
        return embedder
            .embed(&samples)
            .map(|embedding| VoiceTurn {
                words: 0..words.len(),
                seconds,
                embedding: normalize(&embedding),
            })
            .into_iter()
            .collect();
    }

    let window = (WINDOW_SECONDS * SAMPLE_RATE as f64) as usize;
    let hop = (WINDOW_HOP_SECONDS * SAMPLE_RATE as f64) as usize;
    let heard: Vec<(f64, Vec<f32>)> = (0..=samples.len() - window)
        .step_by(hop)
        .filter_map(|from| {
            let embedding = embedder.embed(&samples[from..from + window])?;
            Some((from as f64 / SAMPLE_RATE as f64, normalize(&embedding)))
        })
        .collect();

    let mut turns: Vec<VoiceTurn> = Vec::new();
    let mut first_word = 0;
    let mut turn_start = 0.0;
    let mut sum: Vec<f32> = Vec::new();
    for (index, (at, embedding)) in heard.iter().enumerate() {
        let differs = |embedding: &[f32]| {
            cosine_distance(&normalize(&sum), embedding) > SAME_VOICE_MAX_DISTANCE
        };
        // One odd window is a cough or a laugh; a change holds in the next one.
        let changed = !sum.is_empty()
            && differs(embedding)
            && heard.get(index + 1).is_none_or(|(_, next)| differs(next));
        if changed {
            let cut = change_between_words(words, first_word, start + at);
            if cut > first_word && cut < words.len() {
                turns.push(VoiceTurn {
                    words: first_word..cut,
                    seconds: at + WINDOW_HOP_SECONDS / 2.0 - turn_start,
                    embedding: normalize(&sum),
                });
                first_word = cut;
                turn_start = at + WINDOW_HOP_SECONDS / 2.0;
                sum.clear();
            }
        }
        add(&mut sum, embedding);
    }
    if !sum.is_empty() {
        turns.push(VoiceTurn {
            words: first_word..words.len(),
            seconds: seconds - turn_start,
            embedding: normalize(&sum),
        });
    }
    turns
}

/// The word the new voice starts at. The window that first sounds different
/// began up to one hop before the change, so the longest pause around there is
/// taken for it.
fn change_between_words(words: &[Word], first_word: usize, window_start: f64) -> usize {
    let expected = window_start + WINDOW_HOP_SECONDS / 2.0;
    let mut best: Option<(f64, f64, usize)> = None;
    for index in first_word + 1..words.len() {
        let pause = (words[index].start - words[index - 1].end).max(0.0);
        let away = (words[index].start - expected).abs();
        if away > WINDOW_HOP_SECONDS {
            continue;
        }
        if best.is_none_or(|(best_pause, best_away, _)| {
            pause > best_pause + 0.05 || (pause > best_pause - 0.05 && away < best_away)
        }) {
            best = Some((pause, away, index));
        }
    }
    best.map_or(first_word, |(_, _, index)| index)
}

#[derive(Default)]
struct VoiceClusters {
    /// Sum of each voice's normalized embeddings; its direction is the centroid.
    sums: Vec<Vec<f32>>,
}

impl VoiceClusters {
    fn closest(&self, embedding: &[f32]) -> Option<(usize, f32)> {
        self.sums
            .iter()
            .enumerate()
            .map(|(index, sum)| (index, cosine_distance(&normalize(sum), embedding)))
            .min_by(|left, right| left.1.total_cmp(&right.1))
    }

    fn distance(&self, embedding: &[f32]) -> f32 {
        self.closest(embedding)
            .map_or(f32::INFINITY, |(_, distance)| distance)
    }

    fn assign(&mut self, embedding: &[f32], seconds: f64, new_voice_seconds: f64) -> Option<usize> {
        let closest = self.closest(embedding);
        if seconds < MIN_NEW_VOICE_SECONDS {
            return closest
                .filter(|(_, distance)| *distance <= SHORT_SPAN_MAX_DISTANCE)
                .map(|(index, _)| index);
        }
        match closest {
            Some((index, distance)) if distance <= SAME_VOICE_MAX_DISTANCE => {
                add(&mut self.sums[index], embedding);
                Some(index)
            }
            _ if seconds >= new_voice_seconds => {
                self.sums.push(embedding.to_vec());
                Some(self.sums.len() - 1)
            }
            _ => None,
        }
    }
}

fn add(sum: &mut Vec<f32>, embedding: &[f32]) {
    if sum.is_empty() {
        sum.extend_from_slice(embedding);
        return;
    }
    for (total, value) in sum.iter_mut().zip(embedding) {
        *total += value;
    }
}

fn normalize(vector: &[f32]) -> Vec<f32> {
    let norm = vector.iter().map(|value| value * value).sum::<f32>().sqrt();
    if norm == 0.0 {
        return vector.to_vec();
    }
    vector.iter().map(|value| value / norm).collect()
}

fn cosine_distance(left: &[f32], right: &[f32]) -> f32 {
    1.0 - left.iter().zip(right).map(|(a, b)| a * b).sum::<f32>()
}

pub(crate) struct Labeled {
    pub(crate) response: StreamResponse,
    /// Mic words carry voices heard here, not a provider's.
    pub(crate) mic_voices: bool,
}

enum Job {
    Audio(Bytes, Bytes),
    Response(StreamResponse, Instant),
}

/// Runs a [`LiveDiarizer`] on its own thread: the listener has to answer its
/// provider within a second and an embedding can take longer on a busy machine.
/// Every result passes through in order, labeled or not.
pub(crate) struct DiarizerThread {
    jobs: std::sync::mpsc::Sender<Job>,
    labeled: tokio::sync::mpsc::UnboundedReceiver<Labeled>,
    gave_up: Arc<AtomicBool>,
}

impl DiarizerThread {
    /// `on_labeled` is called whenever [`Self::try_next`] has something.
    pub(crate) fn spawn(
        mut diarizer: LiveDiarizer,
        on_labeled: impl Fn() + Send + 'static,
    ) -> Option<Self> {
        let (jobs, received) = std::sync::mpsc::channel();
        let (sender, labeled) = tokio::sync::mpsc::unbounded_channel();
        let gave_up = Arc::new(AtomicBool::new(false));
        let given_up = gave_up.clone();
        let run = move || {
            while let Ok(job) = received.recv() {
                match job {
                    Job::Audio(mic, remote) => {
                        if !given_up.load(Ordering::Relaxed) {
                            diarizer.push(&mic, &remote);
                        }
                    }
                    Job::Response(mut response, queued_at) => {
                        let mut mic_voices = false;
                        if !given_up.load(Ordering::Relaxed) {
                            let labeling =
                                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                    diarizer.label(&mut response)
                                }));
                            mic_voices = matches!(labeling, Ok(true));
                            let lag = queued_at.elapsed();
                            if labeling.is_err() || lag > MAX_LAG {
                                tracing::warn!(
                                    lag_ms = lag.as_millis() as u64,
                                    failed = labeling.is_err(),
                                    "live_diarization_gave_up"
                                );
                                given_up.store(true, Ordering::Relaxed);
                            }
                        }
                        if sender
                            .send(Labeled {
                                response,
                                mic_voices,
                            })
                            .is_err()
                        {
                            return;
                        }
                        on_labeled();
                    }
                }
            }
        };
        std::thread::Builder::new()
            .name("live-diarization".into())
            .spawn(run)
            .inspect_err(|error| tracing::warn!(?error, "live_diarization_thread_failed"))
            .ok()?;
        Some(Self {
            jobs,
            labeled,
            gave_up,
        })
    }

    pub(crate) fn push(&self, mic: Bytes, remote: Bytes) {
        if !self.gave_up.load(Ordering::Relaxed) {
            let _ = self.jobs.send(Job::Audio(mic, remote));
        }
    }

    /// Hands the response back when the thread is gone.
    pub(crate) fn submit(&self, response: StreamResponse) -> Option<StreamResponse> {
        match self.jobs.send(Job::Response(response, Instant::now())) {
            Err(std::sync::mpsc::SendError(Job::Response(response, _))) => Some(response),
            _ => None,
        }
    }

    pub(crate) fn try_next(&mut self) -> Option<Labeled> {
        self.labeled.try_recv().ok()
    }

    /// The results still on their way. Past `patience` the rest come back
    /// without voices, which takes no longer than the embedding under way.
    pub(crate) async fn finish(self, patience: Duration) -> Vec<Labeled> {
        let Self {
            jobs,
            mut labeled,
            gave_up,
        } = self;
        drop(jobs);
        let mut responses = Vec::new();
        let mut deadline = tokio::time::Instant::now() + patience;
        loop {
            match tokio::time::timeout_at(deadline, labeled.recv()).await {
                Ok(Some(response)) => responses.push(response),
                Ok(None) => return responses,
                Err(_) if gave_up.swap(true, Ordering::Relaxed) => {
                    tracing::warn!("live_diarization_thread_stuck");
                    return responses;
                }
                Err(_) => deadline = tokio::time::Instant::now() + patience,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use owhisper_interface::stream::{Alternatives, Channel, Metadata, Word};

    // Two "voices": the embedding is which of two pitches the audio holds.
    struct PitchEmbedder;

    impl SpeakerEmbedder for PitchEmbedder {
        fn embed(&mut self, samples: &[f32]) -> Option<Vec<f32>> {
            let high = samples.iter().filter(|sample| **sample > 0.0).count();
            Some(if high * 2 > samples.len() {
                vec![1.0, 0.0]
            } else {
                vec![0.0, 1.0]
            })
        }
    }

    fn pcm(seconds: usize, value: i16) -> Vec<u8> {
        std::iter::repeat_n(value.to_le_bytes(), SAMPLE_RATE * seconds)
            .flatten()
            .collect()
    }

    fn diarizer(voices: &SharedLiveVoices, offset: f64) -> LiveDiarizer {
        LiveDiarizer::new(Box::new(PitchEmbedder), voices.clone(), offset, false)
    }

    fn result(channel: i32, start: f64, end: f64, speaker: Option<i32>) -> StreamResponse {
        StreamResponse::TranscriptResponse {
            start,
            duration: end - start,
            is_final: true,
            speech_final: true,
            from_finalize: false,
            channel: Channel {
                alternatives: vec![Alternatives {
                    transcript: "hello there".into(),
                    words: vec![
                        Word {
                            word: "hello".into(),
                            start,
                            end: (start + end) / 2.0,
                            confidence: 1.0,
                            speaker,
                            punctuated_word: None,
                            language: None,
                        },
                        Word {
                            word: "there".into(),
                            start: (start + end) / 2.0,
                            end,
                            confidence: 1.0,
                            speaker,
                            punctuated_word: None,
                            language: None,
                        },
                    ],
                    confidence: 1.0,
                    languages: vec![],
                }],
            },
            metadata: Metadata::default(),
            channel_index: vec![channel, 2],
        }
    }

    fn speakers(response: &StreamResponse) -> Vec<Option<i32>> {
        let StreamResponse::TranscriptResponse { channel, .. } = response else {
            unreachable!()
        };
        channel.alternatives[0]
            .words
            .iter()
            .map(|word| word.speaker)
            .collect()
    }

    fn label(diarizer: &mut LiveDiarizer, mut response: StreamResponse) -> Vec<Option<i32>> {
        diarizer.label(&mut response);
        speakers(&response)
    }

    #[test]
    fn a_voice_keeps_its_number_through_the_call_and_a_reconnection() {
        let voices = SharedLiveVoices::default();
        let mut call = diarizer(&voices, 0.0);
        call.push(&pcm(6, 0), &[pcm(2, 1000), pcm(4, -1000)].concat());
        assert_eq!(label(&mut call, result(1, 0.0, 2.0, None)), [Some(0); 2]);
        assert_eq!(label(&mut call, result(1, 2.0, 4.0, None)), [Some(1); 2]);

        // The new stream starts counting its audio at 60 s of the session.
        let mut resumed = diarizer(&voices, 60.0);
        resumed.push(&pcm(4, 0), &[pcm(2, -1000), pcm(2, 1000)].concat());
        assert_eq!(
            label(&mut resumed, result(1, 60.0, 62.0, None)),
            [Some(1); 2]
        );
        assert_eq!(
            label(&mut resumed, result(1, 62.0, 64.0, None)),
            [Some(0); 2]
        );
    }

    #[test]
    fn one_result_with_two_people_is_cut_where_the_voice_changes() {
        let mut call = diarizer(&SharedLiveVoices::default(), 0.0);
        call.push(&pcm(8, 0), &[pcm(4, 1000), pcm(4, -1000)].concat());
        assert_eq!(
            label(&mut call, result(1, 0.0, 8.0, None)),
            [Some(0), Some(1)]
        );
    }

    #[test]
    fn people_around_one_microphone_are_told_apart_until_it_is_a_call() {
        let mut room = diarizer(&SharedLiveVoices::default(), 0.0);
        room.push(&[pcm(2, 1000), pcm(8, -1000)].concat(), &pcm(10, 500));
        assert_eq!(label(&mut room, result(0, 0.0, 2.0, None)), [Some(0); 2]);
        assert_eq!(label(&mut room, result(0, 2.0, 4.0, None)), [Some(1); 2]);
        label(&mut room, result(1, 4.0, 8.0, None));
        assert_eq!(label(&mut room, result(0, 8.0, 10.0, None)), [None; 2]);
    }

    #[test]
    fn leaves_headphones_short_speech_stale_audio_and_provider_labels_alone() {
        let mut call = LiveDiarizer::new(
            Box::new(PitchEmbedder),
            SharedLiveVoices::default(),
            0.0,
            true,
        );
        call.push(
            &pcm(BUFFER_SECONDS + 5, 1000),
            &pcm(BUFFER_SECONDS + 5, 1000),
        );
        assert_eq!(label(&mut call, result(0, 30.0, 32.0, None)), [None; 2]);
        assert_eq!(label(&mut call, result(1, 30.0, 30.8, None)), [None; 2]);
        assert_eq!(label(&mut call, result(1, 0.0, 2.0, None)), [None; 2]);
        assert_eq!(
            label(&mut call, result(1, 30.0, 32.0, Some(3))),
            [Some(3); 2]
        );
        assert_eq!(label(&mut call, result(1, 30.0, 32.0, None)), [Some(0); 2]);
        assert_eq!(label(&mut call, result(1, 33.0, 33.8, None)), [Some(0); 2]);
    }

    struct StuckEmbedder;

    impl SpeakerEmbedder for StuckEmbedder {
        fn embed(&mut self, _samples: &[f32]) -> Option<Vec<f32>> {
            std::thread::sleep(Duration::from_millis(200));
            Some(vec![1.0])
        }
    }

    #[tokio::test]
    async fn stopping_a_machine_that_cannot_keep_up_loses_no_words() {
        let slow = LiveDiarizer::new(
            Box::new(StuckEmbedder),
            SharedLiveVoices::default(),
            0.0,
            false,
        );
        let thread = DiarizerThread::spawn(slow, || {}).unwrap();
        thread.push(pcm(20, 0).into(), pcm(20, 1000).into());
        for index in 0..10 {
            let start = f64::from(index) * 2.0;
            assert!(thread.submit(result(1, start, start + 2.0, None)).is_none());
        }

        // Less than all ten take, and far more than one does on a busy machine.
        let responses = thread.finish(Duration::from_secs(1)).await;

        assert_eq!(responses.len(), 10);
        assert_eq!(speakers(&responses[0].response), [Some(0); 2]);
        assert_eq!(speakers(&responses[9].response), [None; 2]);
    }
}
