//! Keeps the enrolled person's voice and silences other people's. It compares
//! each stretch of speech with their voiceprint, so it works on whole
//! stretches: people talking at the same time are not pulled apart, and
//! anything it is unsure of stays.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

const SAMPLE_RATE: usize = 16_000;
/// Decided at a time; each is judged by the three windows that hold it.
const BLOCK: usize = SAMPLE_RATE / 2;
const WINDOW_BLOCKS: usize = 3;
const FRAME: usize = SAMPLE_RATE / 50;
/// -50 dBFS: quieter than this is not speech worth comparing.
const SPEECH_RMS: f32 = 0.003;
// Windows of 1.5 s compared with three enrolled samples: the same person
// scores 0.64 at the median and 0.53 at the 5th percentile (0.25 at worst),
// other people 0.30 at most.
const OTHER_MAX: f32 = 0.22;
const OWN_MIN: f32 = 0.40;
/// Nothing is cut before the person was clearly heard once: an enrolment from
/// another microphone, or a cold, would otherwise cut them.
const HEARD_MIN: f32 = 0.45;
const FADE: f32 = 1.0 / (SAMPLE_RATE as f32 * 0.02);
/// Audio over which the computer has to keep up.
const PACE_SAMPLES: usize = SAMPLE_RATE * 5;

/// Turns 16 kHz mono speech into the kind of embedding the voiceprint holds.
pub trait VoiceEmbedder: Send {
    fn embed(&mut self, samples: &[f32]) -> Option<Vec<f32>>;
}

type SharedEmbedder = Arc<Mutex<Box<dyn VoiceEmbedder>>>;

#[derive(Clone)]
struct Enrolled {
    human_id: String,
    voice: Arc<Vec<Vec<f32>>>,
    embedder: SharedEmbedder,
}

/// Dictation and meetings live in different plugins and share one owner.
static ENROLLED: RwLock<Option<Enrolled>> = RwLock::new(None);

pub fn enroll(human_id: &str, voiceprint: &[Vec<f32>], embedder: Box<dyn VoiceEmbedder>) {
    let voice: Vec<_> = voiceprint.iter().map(|sample| normalize(sample)).collect();
    *ENROLLED.write().unwrap_or_else(|error| error.into_inner()) =
        (!voice.is_empty()).then(|| Enrolled {
            human_id: human_id.to_owned(),
            voice: Arc::new(voice),
            embedder: Arc::new(Mutex::new(embedder)),
        });
}

pub fn forget() {
    *ENROLLED.write().unwrap_or_else(|error| error.into_inner()) = None;
}

pub fn enrolled_human() -> Option<String> {
    let enrolled = ENROLLED.read().unwrap_or_else(|error| error.into_inner());
    enrolled.as_ref().map(|enrolled| enrolled.human_id.clone())
}

/// A gate for one stream of the enrolled person's microphone.
pub fn gate() -> Option<OwnVoiceGate> {
    let enrolled = ENROLLED.read().unwrap_or_else(|error| error.into_inner());
    enrolled
        .as_ref()
        .map(|enrolled| OwnVoiceGate::new(enrolled.voice.clone(), enrolled.embedder.clone()))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Heard {
    Own,
    Other,
    Unsure,
}

/// Takes 16 kHz mono audio of any length and gives all of it back, up to 1.5 s
/// later, with other people's speech silent.
pub struct OwnVoiceGate {
    voice: Arc<Vec<Vec<f32>>>,
    embedder: SharedEmbedder,
    /// Not given back yet, from the start of a block.
    pending: Vec<f32>,
    /// The windows starting two blocks before `pending`, one before, and at it.
    windows: VecDeque<Heard>,
    owner_heard: bool,
    gain: f32,
    silenced: usize,
    paced: usize,
    worked: Duration,
    gave_up: bool,
}

impl OwnVoiceGate {
    fn new(voice: Arc<Vec<Vec<f32>>>, embedder: SharedEmbedder) -> Self {
        Self {
            voice,
            embedder,
            pending: Vec::new(),
            windows: VecDeque::from([Heard::Unsure; WINDOW_BLOCKS - 1]),
            owner_heard: false,
            gain: 1.0,
            silenced: 0,
            paced: 0,
            worked: Duration::ZERO,
            gave_up: false,
        }
    }

    /// Starts over with audio that does not follow what it heard, dropping
    /// what it still held.
    pub fn restart(&mut self) {
        self.pending.clear();
        self.windows = VecDeque::from([Heard::Unsure; WINDOW_BLOCKS - 1]);
        self.gain = 1.0;
    }

    pub fn process(&mut self, samples: &[f32]) -> Vec<f32> {
        self.pending.extend_from_slice(samples);
        if self.gave_up {
            return std::mem::take(&mut self.pending);
        }
        let mut ready = Vec::new();
        while self.pending.len() >= BLOCK * WINDOW_BLOCKS {
            let heard = self.listen(BLOCK * WINDOW_BLOCKS);
            self.windows.push_back(heard);
            self.release_block(&mut ready);
            self.windows.pop_front();
        }
        ready
    }

    /// The rest, once the audio ended.
    pub fn flush(&mut self) -> Vec<f32> {
        let mut ready = Vec::new();
        while !self.pending.is_empty() {
            // Too short to compare: the end goes with the window before it.
            let heard = if !self.gave_up && self.pending.len() >= BLOCK * 2 {
                self.listen(self.pending.len().min(BLOCK * WINDOW_BLOCKS))
            } else {
                self.windows.back().copied().unwrap_or(Heard::Unsure)
            };
            self.windows.push_back(heard);
            self.release_block(&mut ready);
            self.windows.pop_front();
        }
        ready
    }

    /// Whether the enrolled person was recognized. Until then nothing is cut.
    pub fn owner_heard(&self) -> bool {
        self.owner_heard
    }

    pub fn silenced_seconds(&self) -> f32 {
        self.silenced as f32 / SAMPLE_RATE as f32
    }

    fn listen(&mut self, samples: usize) -> Heard {
        let window = &self.pending[..samples];
        let frames = window.chunks_exact(FRAME);
        let count = frames.len();
        let voiced = frames.filter(|frame| rms(frame) >= SPEECH_RMS).count();
        self.paced += BLOCK;
        if voiced * 2 < count {
            return Heard::Unsure;
        }
        let started = Instant::now();
        let embedding = self
            .embedder
            .lock()
            .ok()
            .and_then(|mut embedder| embedder.embed(window));
        self.worked += started.elapsed();
        if self.paced >= PACE_SAMPLES {
            // Half of real time leaves room for the transcription itself.
            self.gave_up = self.worked.as_secs_f64() * 2.0 > self.paced as f64 / SAMPLE_RATE as f64;
            self.paced = 0;
            self.worked = Duration::ZERO;
        }
        let Some(embedding) = embedding.map(|embedding| normalize(&embedding)) else {
            return Heard::Unsure;
        };
        let score = self
            .voice
            .iter()
            .map(|sample| sample.iter().zip(&embedding).map(|(a, b)| a * b).sum())
            .fold(-1.0_f32, f32::max);
        self.owner_heard |= score >= HEARD_MIN;
        if score >= OWN_MIN {
            Heard::Own
        } else if score < OTHER_MAX {
            Heard::Other
        } else {
            Heard::Unsure
        }
    }

    fn release_block(&mut self, ready: &mut Vec<f32>) {
        let others = self
            .windows
            .iter()
            .filter(|heard| **heard == Heard::Other)
            .count();
        let centered = self.windows[WINDOW_BLOCKS / 2];
        let cut = !self.gave_up
            && self.owner_heard
            && centered == Heard::Other
            && others >= 2
            && !self.windows.contains(&Heard::Own);
        let block = self.pending.len().min(BLOCK);
        if cut {
            self.silenced += block;
        }
        let target = if cut { 0.0 } else { 1.0 };
        for sample in self.pending.drain(..block) {
            self.gain += (target - self.gain).clamp(-FADE, FADE);
            ready.push(sample * self.gain);
        }
    }
}

fn rms(samples: &[f32]) -> f32 {
    (samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len() as f32).sqrt()
}

fn normalize(vector: &[f32]) -> Vec<f32> {
    let norm = vector.iter().map(|value| value * value).sum::<f32>().sqrt();
    if norm == 0.0 {
        return vector.to_vec();
    }
    vector.iter().map(|value| value / norm).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The owner's audio is above zero, other people's below it.
    struct SignEmbedder;

    impl VoiceEmbedder for SignEmbedder {
        fn embed(&mut self, samples: &[f32]) -> Option<Vec<f32>> {
            let own = samples.iter().filter(|sample| **sample > 0.0).count() as f32;
            let other = samples.iter().filter(|sample| **sample < 0.0).count() as f32;
            Some(vec![own, other])
        }
    }

    fn gate() -> OwnVoiceGate {
        OwnVoiceGate::new(
            Arc::new(vec![vec![1.0, 0.0]]),
            Arc::new(Mutex::new(Box::new(SignEmbedder))),
        )
    }

    fn seconds(value: f32, seconds: usize) -> Vec<f32> {
        vec![value; SAMPLE_RATE * seconds]
    }

    fn run(gate: &mut OwnVoiceGate, audio: &[f32]) -> Vec<f32> {
        let mut kept = Vec::new();
        for chunk in audio.chunks(320) {
            kept.extend(gate.process(chunk));
            assert!(audio.len() >= kept.len());
        }
        kept.extend(gate.flush());
        kept
    }

    #[test]
    fn someone_else_goes_silent_and_every_word_of_the_owner_stays() {
        let audio = [
            seconds(0.1, 4),
            seconds(-0.1, 6),
            seconds(0.1, 3),
            seconds(-0.1, 4),
        ]
        .concat();
        let mut gate = gate();
        let kept = run(&mut gate, &audio);

        assert_eq!(kept.len(), audio.len());
        for (index, (kept, heard)) in kept.iter().zip(&audio).enumerate() {
            let at = index as f32 / SAMPLE_RATE as f32;
            if (0.0..4.0).contains(&at) || (10.05..13.0).contains(&at) {
                assert_eq!(kept, heard, "the owner at {at} s");
            }
            if (5.05..9.0).contains(&at) || at >= 14.05 {
                assert_eq!(*kept, 0.0, "someone else at {at} s");
            }
        }
        assert!(gate.silenced_seconds() >= 7.0);
    }

    #[test]
    fn nothing_is_cut_before_the_owner_is_recognized_or_while_unsure() {
        let others = seconds(-0.1, 6);
        assert_eq!(run(&mut gate(), &others), others);

        // Both talk at once, or the voice is a poor match.
        let mixed: Vec<f32> = (0..SAMPLE_RATE * 6)
            .map(|index| if index % 4 == 0 { 0.1 } else { -0.1 })
            .collect();
        let audio = [seconds(0.1, 3), mixed].concat();
        assert_eq!(run(&mut gate(), &audio), audio);
    }
}
