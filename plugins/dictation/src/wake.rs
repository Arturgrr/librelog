//! Wake word: while it is on, the open microphone is listened to for a spoken phrase that starts
//! a dictation, and during one for the phrase that ends it. A voice detector finds the stretches
//! of speech, and a small local model transcribes only those as short as a phrase, so talking
//! nearby costs almost nothing. Nothing heard is kept, logged or sent.

use std::time::{Duration, Instant};

use anlg_dictation_core::WakePhrases;
use anlg_vad::earshot::{FRAME_20MS, VoiceActivityDetector};
use futures_util::{StreamExt, future::BoxFuture};
use tauri::{Manager, async_runtime::JoinHandle};

use crate::recorder::Recorder;

const FRAMES_PER_SECOND: usize = 50;
/// Speech before the detector noticed it.
const LEAD: usize = 15;
/// The pause that ends a stretch of speech.
const PAUSE: usize = 20;
/// Shorter than this is a cough or a click.
const SHORTEST: usize = 15;
/// Longer than this between two pauses is talk, not a phrase.
const LONGEST: usize = 3 * FRAMES_PER_SECOND + LEAD + PAUSE;
/// How much of what was said before a pause is searched for the stop phrase.
const TAIL: usize = 4 * FRAMES_PER_SECOND;
/// Quieter than this is taken as silence, whatever the detector says.
const FLOOR: f32 = 0.002;
/// Behind the microphone by this much, a dictation's pauses are let go unread.
const LATE: Duration = Duration::from_secs(2);
const REOPEN: Duration = Duration::from_millis(500);

/// Transcribes 16 kHz mono speech with a small model, already loaded.
pub type Recognize = Box<dyn FnMut(&[f32]) -> Result<String, String> + Send>;

type Load =
    dyn Fn(String, Vec<String>) -> BoxFuture<'static, Result<Recognize, String>> + Send + Sync;

/// Loads the model named, for speech in the languages given (BCP 47). The app manages one, so
/// this plugin needs no speech engine of its own.
pub struct WakeRecognizer(pub Box<Load>);

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum WakeUpdate {
    /// The model is loaded and the microphone is heard.
    Listening,
    /// The start phrase was said while nothing recorded.
    Start,
    /// The stop phrase was said while a dictation recorded.
    Stop,
    Failed {
        message: String,
    },
}

/// The listener running, if any. Dropping its task stops it.
#[derive(Default)]
pub struct Wake(std::sync::Mutex<Option<Task>>);

struct Task(JoinHandle<()>);

impl Drop for Task {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl Wake {
    fn set(&self, task: Option<Task>) {
        *self.0.lock().unwrap_or_else(|error| error.into_inner()) = task;
    }

    pub fn stop(&self) {
        self.set(None);
    }

    /// Listens until stopped, replacing a listener before it.
    pub fn start<R: tauri::Runtime>(
        &self,
        app: tauri::AppHandle<R>,
        model: String,
        phrases: WakePhrases,
        emit: impl Fn(WakeUpdate) -> bool + Send + Sync + 'static,
    ) {
        let task = tauri::async_runtime::spawn(async move {
            let loading = app
                .try_state::<WakeRecognizer>()
                .map(|load| (load.0)(model, phrases.languages.clone()));
            let loaded = match loading {
                Some(loading) => loading.await,
                None => Err("This build has no local speech engine.".into()),
            };
            let recognize = match loaded {
                Ok(recognize) => recognize,
                Err(message) => {
                    emit(WakeUpdate::Failed { message });
                    return;
                }
            };
            if let Err(message) = listen(&app, recognize, &phrases, &emit).await {
                emit(WakeUpdate::Failed { message });
            }
        });
        self.set(Some(Task(task)));
    }
}

/// Reads the open microphone, waiting for it to open again when it stops, until nobody reads the
/// updates.
async fn listen<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    mut recognize: Recognize,
    phrases: &WakePhrases,
    emit: &(impl Fn(WakeUpdate) -> bool + Send + Sync),
) -> Result<(), String> {
    let recorder = app.state::<Recorder>();
    loop {
        let Some(mut stream) = recorder.wake_audio() else {
            tokio::time::sleep(REOPEN).await;
            continue;
        };
        if !emit(WakeUpdate::Listening) {
            return Ok(());
        }
        let mut frames = Frames::default();
        let mut speech = Speech::default();
        let mut clock = Clock::new();
        let mut was_recording = false;
        while let Some(Ok(samples)) = stream.next().await {
            clock.heard(samples.len());
            let recording = recorder.is_recording();
            if recording != was_recording {
                was_recording = recording;
                speech = Speech::default();
            }
            for (frame, voiced) in frames.push(&samples) {
                let Some(said) = speech.push(&frame, voiced, recording) else {
                    continue;
                };
                if clock.late() {
                    continue;
                }
                let (heard, back) = tauri::async_runtime::spawn_blocking(move || {
                    let heard = recognize(&said);
                    (heard, recognize)
                })
                .await
                .map_err(|error| error.to_string())?;
                recognize = back;
                let heard = heard?;
                // What was said decides only on the state it was said in.
                if recorder.is_recording() != recording {
                    continue;
                }
                let update = if recording {
                    phrases.stops(&heard).then_some(WakeUpdate::Stop)
                } else {
                    phrases.starts(&heard).then_some(WakeUpdate::Start)
                };
                if let Some(update) = update
                    && !emit(update)
                {
                    return Ok(());
                }
            }
        }
    }
}

/// How far behind the microphone the listener is.
struct Clock {
    started: Instant,
    heard: Duration,
    /// The least it has been behind, which is the microphone's own delay.
    least: Option<Duration>,
}

impl Clock {
    fn new() -> Self {
        Self {
            started: Instant::now(),
            heard: Duration::ZERO,
            least: None,
        }
    }

    fn heard(&mut self, samples: usize) {
        self.heard +=
            Duration::from_secs_f64(samples as f64 / f64::from(crate::recorder::SAMPLE_RATE));
        let behind = self.behind();
        self.least = Some(self.least.map_or(behind, |least| least.min(behind)));
    }

    fn behind(&self) -> Duration {
        self.started.elapsed().saturating_sub(self.heard)
    }

    fn late(&self) -> bool {
        self.behind().saturating_sub(self.least.unwrap_or_default()) > LATE
    }
}

/// The microphone's audio in frames, and whether each holds a voice.
#[derive(Default)]
struct Frames {
    detector: VoiceActivityDetector,
    rest: Vec<f32>,
}

impl Frames {
    fn push(&mut self, samples: &[f32]) -> Vec<(Vec<f32>, bool)> {
        self.rest.extend_from_slice(samples);
        let whole = self.rest.len() / FRAME_20MS * FRAME_20MS;
        let ready: Vec<f32> = self.rest.drain(..whole).collect();
        ready
            .chunks_exact(FRAME_20MS)
            .map(|frame| {
                let loud = anlg_audio::level::measure(frame).0 >= FLOOR;
                let pcm: Vec<i16> = frame
                    .iter()
                    .map(|sample| (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16)
                    .collect();
                let voiced = loud && self.detector.predict_16khz(&pcm).unwrap_or(false);
                (frame.to_vec(), voiced)
            })
            .collect()
    }
}

/// Stretches of speech between two pauses.
#[derive(Default)]
struct Speech {
    /// The lead-in while nobody speaks, then the stretch so far.
    samples: Vec<f32>,
    speaking: bool,
    voiced: usize,
    quiet: usize,
    /// It ran past what a phrase takes, so it is only waited out.
    too_long: bool,
}

impl Speech {
    /// Takes one frame; returns what is worth transcribing once a pause ends it: a stretch no
    /// longer than a phrase, or with `tail`, the end of any stretch.
    fn push(&mut self, frame: &[f32], voiced: bool, tail: bool) -> Option<Vec<f32>> {
        self.samples.extend_from_slice(frame);
        if !self.speaking && !voiced {
            self.keep_last(LEAD);
            return None;
        }
        self.speaking = true;
        if voiced {
            self.voiced += 1;
            self.quiet = 0;
        } else {
            self.quiet += 1;
        }
        if tail {
            self.keep_last(TAIL);
        } else if self.samples.len() > LONGEST * FRAME_20MS {
            self.too_long = true;
            self.keep_last(LEAD);
        }
        if self.quiet < PAUSE {
            return None;
        }
        let said = std::mem::take(self);
        (said.voiced >= SHORTEST && !said.too_long).then_some(said.samples)
    }

    fn keep_last(&mut self, frames: usize) {
        let excess = self.samples.len().saturating_sub(frames * FRAME_20MS);
        self.samples.drain(..excess);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Feeds `(voiced, frames)` runs and returns how long each stretch handed over was.
    fn stretches(runs: &[(bool, usize)], tail: bool) -> Vec<usize> {
        let mut speech = Speech::default();
        runs.iter()
            .flat_map(|(voiced, count)| std::iter::repeat_n(*voiced, *count))
            .filter_map(|voiced| speech.push(&[0.1; FRAME_20MS], voiced, tail))
            .map(|said| said.len() / FRAME_20MS)
            .collect()
    }

    #[test]
    fn only_speech_as_short_as_a_phrase_is_transcribed() {
        assert_eq!(
            stretches(&[(false, 200), (true, 50), (false, 200)], false),
            [LEAD + 50 + PAUSE]
        );
        // A click, and a sentence that went on for ten seconds with short breaths.
        assert!(stretches(&[(true, 5), (false, 100)], false).is_empty());
        let talk = [(true, 100), (false, 10)].repeat(5);
        assert!(stretches(&[talk, vec![(false, 50)]].concat(), false).is_empty());
    }

    #[test]
    fn a_dictations_pause_hands_over_its_last_seconds() {
        assert_eq!(stretches(&[(true, 1000), (false, 100)], true), [TAIL]);
    }
}
