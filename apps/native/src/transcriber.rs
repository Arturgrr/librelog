mod dictations;

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use anlg_db_core::Db;
use anlg_fs_sync_core::{FsSyncCore, audio};
use anlg_known_voices::{Voices, known_speakers_for_session};
use anlg_meeting_runtime::SummaryMode;
use anlg_transcription_core::listener2::{
    BatchEvent, BatchParams, BatchProvider, BatchRuntime, KnownSpeaker, run_batch,
};
use anyhow::Context as _;
use futures::{
    StreamExt as _,
    channel::{mpsc, oneshot},
};
use gpui::{App, AppContext as _, Context, Entity, EventEmitter, Global, SharedString, Task};
use tokio::runtime::Runtime;

use crate::{
    i18n::{fill, tr},
    identity::{APP_ID, CURRENT_APPS},
    models::{self, For, Here},
    recorder::{RecorderEvent, recorder},
    store::{self, Capture, Keys, Saved, Speech, SpeechChoice, SpeechError, SpeechModel, Store},
    voiceprints,
};

pub use dictations::{Again, hear_dictation, hear_narration, hear_words};

/// The room for what a provider says went wrong.
const LONGEST_REASON: usize = 240;

pub enum TranscriberEvent {
    /// The first model failed and another one goes on.
    Fallback(SharedString),
    Failed(SharedString),
    /// The recording has one voice, so its transcript was left as it was.
    OneVoice,
    /// The note has its transcript, and may need a summary of it.
    Done {
        note: String,
        summary: Option<SummaryMode>,
    },
    /// A dictation has the text of its recording.
    Dictated {
        id: String,
        text: String,
    },
}

/// An audio or video file from elsewhere.
#[derive(Clone)]
pub struct AudioFile {
    pub path: PathBuf,
    /// The note is then from when it was recorded.
    pub dates_note: bool,
}

/// What of a note is transcribed, and how.
#[derive(Clone, Default)]
pub struct Hearing {
    /// Only this part, when the note has a transcript of the rest.
    pub capture: Option<Capture>,
    /// Becomes the recording of the note first.
    pub file: Option<AudioFile>,
    pub choice: SpeechChoice,
    /// Tells the voices of this transcript apart, and hears no words.
    pub separate: Option<String>,
}

/// One recording that is being transcribed.
struct Job {
    /// How much is done, from 0 to 1, for the models that say.
    progress: f32,
    /// Its file is still being read.
    importing: bool,
    /// Only its voices are being told apart.
    separating: bool,
    waiting: Vec<oneshot::Sender<bool>>,
    stopped: Arc<AtomicBool>,
    _work: Task<()>,
}

/// Transcribes the recordings of notes, each on its own.
pub struct Transcriber {
    runtime: Runtime,
    keys: Keys,
    jobs: HashMap<String, Job>,
    dictations: HashMap<String, dictations::Attempt>,
}

impl EventEmitter<TranscriberEvent> for Transcriber {}

/// The transcriber of the app.
struct Transcribing(Entity<Transcriber>);

impl Global for Transcribing {}

pub fn transcriber(cx: &App) -> Entity<Transcriber> {
    cx.global::<Transcribing>().0.clone()
}

/// The keys this app saved, or else the ones of the current app.
pub fn keys_of_the_computer() -> Keys {
    Arc::new(|name| {
        for app in std::iter::once(&APP_ID).chain(CURRENT_APPS) {
            let secret = anlg_secure_store::Secret::new(app, "ai-provider-api-keys", name)
                .and_then(|secret| secret.read());
            if let Some(key) = secret.map_err(anyhow::Error::msg)? {
                // Renewing a sign-in ends it for the app that has it.
                if *app != APP_ID && key.starts_with('{') {
                    continue;
                }
                return Ok(Some(key));
            }
        }
        Ok(None)
    })
}

/// Transcribes each meeting once its recording ends, with the `keys` of the
/// providers.
pub fn install(keys: Keys, cx: &mut App) -> anyhow::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("librelog-transcriber")
        .enable_all()
        .build()?;
    let transcriber = cx.new(|cx| {
        cx.subscribe(&recorder(cx), |this: &mut Transcriber, _, event, cx| {
            if let RecorderEvent::Recorded { note, capture } = event {
                this.start(note.clone(), Some(capture.clone()), cx);
            }
        })
        .detach();
        Transcriber {
            runtime,
            keys,
            jobs: HashMap::new(),
            dictations: HashMap::new(),
        }
    });
    cx.set_global(Transcribing(transcriber));
    Ok(())
}

#[derive(Debug, thiserror::Error)]
enum Failure {
    /// The person stopped it or there is nothing to transcribe any more.
    #[error("stopped")]
    Stopped,
    #[error("could not read {0}: {1}")]
    Import(String, anyhow::Error),
    #[error("the recording is gone")]
    NoRecording,
    #[error("one voice")]
    OneVoice,
    #[error("could not separate the voices: {0}")]
    Separation(String),
    #[error("no speech")]
    NoSpeech,
    #[error(transparent)]
    Setup(SpeechError),
    #[error("{0}")]
    Provider(String),
    #[error("much less than there was")]
    MuchLess,
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

impl Failure {
    fn text(&self) -> Option<SharedString> {
        Some(match self {
            Self::Stopped | Self::OneVoice => return None,
            Self::NoRecording => tr("Recording not found. It may have been deleted."),
            Self::Separation(reason) => {
                let reason: String = reason.trim().chars().take(LONGEST_REASON).collect();
                format!("{}: {reason}", tr("Speakers could not be separated")).into()
            }
            Self::NoSpeech => tr("No speech was detected in the audio."),
            Self::Import(name, error) => {
                let reason: String = error.to_string().chars().take(LONGEST_REASON).collect();
                fill(
                    fill(tr("Could not import {name}: {0}"), "0", &reason),
                    "name",
                    name,
                )
            }
            Self::Setup(error) => setup_text(error),
            Self::Provider(reason) => {
                let reason: String = reason.trim().chars().take(LONGEST_REASON).collect();
                format!("{}: {reason}", tr("Transcription failed")).into()
            }
            Self::MuchLess => tr(
                "The new transcription returned much less text. Your saved transcript and recording were kept. Try transcribing again.",
            ),
            Self::Other(_) => tr("Transcription failed"),
        })
    }
}

/// Why nothing can be transcribed with the settings as they are.
pub fn setup_text(error: &SpeechError) -> SharedString {
    match error {
        SpeechError::NotSetUp => {
            tr("No transcription provider is set up, so only the sound was kept.")
        }
        SpeechError::NotHere(model) => fill(
            tr("{model} doesn't run in this app yet, so only the sound was kept."),
            "model",
            model,
        ),
        SpeechError::Languages(model) => fill(
            tr(
                "{providerLabel} is not available for batch transcription with the selected languages. Choose languages it supports, or configure another speech-to-text provider.",
            ),
            "providerLabel",
            model,
        ),
        SpeechError::Other(error) => {
            tracing::error!(%error, "could not read how to transcribe");
            tr("Transcription failed")
        }
    }
}

enum Step {
    Imported,
    Progress(f32),
    Fallback { failed: String, next: String },
}

/// The part of a job that the model talks to.
struct Link {
    stopped: Arc<AtomicBool>,
    steps: mpsc::UnboundedSender<Step>,
}

impl BatchRuntime for Link {
    fn emit(&self, event: BatchEvent) {
        if let BatchEvent::BatchResponseStreamed { event, .. } = event {
            let _ = self
                .steps
                .unbounded_send(Step::Progress(event.percentage() as f32));
        }
    }

    fn is_cancelled(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }
}

impl Transcriber {
    /// How much of the note's recording is transcribed, from 0 to 1, while it
    /// is.
    pub fn progress(&self, note: &str) -> Option<f32> {
        self.jobs.get(note).map(|job| job.progress)
    }

    /// Whether a recording of a note is being transcribed.
    pub fn is_working(&self) -> bool {
        !self.jobs.is_empty()
    }

    /// Transcribes the recording of a note: all of it, or only the `capture`
    /// when the note already has a transcript of the rest.
    pub fn start(&mut self, note: String, capture: Option<Capture>, cx: &mut Context<Self>) {
        let hearing = Hearing {
            capture,
            ..Hearing::default()
        };
        self.hear(note, hearing, cx);
    }

    /// Whether the note's recording is still being read from another file.
    pub fn is_importing(&self, note: &str) -> bool {
        self.jobs.get(note).is_some_and(|job| job.importing)
    }

    /// Whether only the voices of the note are being told apart.
    pub fn is_separating(&self, note: &str) -> bool {
        self.jobs.get(note).is_some_and(|job| job.separating)
    }

    /// Tells the voices of a note's only transcript apart, in place.
    pub fn separate(&mut self, note: String, transcript: String, cx: &mut Context<Self>) {
        let hearing = Hearing {
            separate: Some(transcript),
            ..Hearing::default()
        };
        self.hear(note, hearing, cx);
    }

    /// Tells once the recording of a note is not being transcribed any more, and
    /// whether the note has its transcript.
    pub fn ended(&mut self, note: &str) -> oneshot::Receiver<bool> {
        let (sender, ended) = oneshot::channel();
        if let Some(job) = self.jobs.get_mut(note) {
            job.waiting.push(sender);
        }
        ended
    }

    /// A note got a transcript that was written elsewhere.
    pub fn arrived(&self, note: String, cx: &mut Context<Self>) {
        cx.emit(TranscriberEvent::Done {
            note,
            summary: Some(SummaryMode::IfEmpty),
        });
    }

    /// Transcribes the recording of a note as it was asked for.
    pub fn hear(&mut self, note: String, hearing: Hearing, cx: &mut Context<Self>) {
        // One that was recorded again meanwhile has more to say.
        self.stop(&note, cx);
        let stopped = Arc::new(AtomicBool::new(false));
        let (steps, mut taken) = mpsc::unbounded();
        let link = Arc::new(Link {
            stopped: stopped.clone(),
            steps,
        });
        let (importing, separating) = (hearing.file.is_some(), hearing.separate.is_some());
        let store = cx.global::<Store>();
        let (db, files, keys) = (store.db(), store.files(), self.keys.clone());
        let (here, voices) = (models::here(cx), voiceprints::voices(cx));
        let locks = store.recording_locks();
        let work = {
            let note = note.clone();
            let hearing = hearing.clone();
            self.runtime.spawn(async move {
                drop(locks.lock(&note).await);
                let transcript = transcribe(
                    &db,
                    files,
                    keys,
                    (&here, voices.as_ref()),
                    &link,
                    &note,
                    hearing,
                );
                transcript.await
            })
        };
        let of = note.clone();
        let summary = match &hearing.capture {
            _ if separating => None,
            Some(capture) => capture.summary(true),
            None => Some(SummaryMode::IfEmpty),
        };
        let work = cx.spawn(async move |this, cx| {
            while let Some(step) = taken.next().await {
                let heard = this.update(cx, |this: &mut Self, cx| this.heard(&of, step, cx));
                if heard.is_err() {
                    return;
                }
            }
            let outcome = work.await;
            let _ = this.update(cx, |this, cx| {
                let failure = match outcome {
                    Ok(Ok(())) => None,
                    Ok(Err(failure)) => Some(failure),
                    Err(error) => Some(Failure::Other(error.into())),
                };
                let done = failure.is_none();
                match failure {
                    None => cx.emit(TranscriberEvent::Done {
                        note: of.clone(),
                        summary,
                    }),
                    Some(Failure::OneVoice) => cx.emit(TranscriberEvent::OneVoice),
                    Some(failure) => {
                        tracing::warn!(%failure, "a recording was not transcribed");
                        if let Some(text) = failure.text() {
                            cx.emit(TranscriberEvent::Failed(text));
                        }
                    }
                }
                if let Some(job) = this.jobs.remove(&of) {
                    for waiting in job.waiting {
                        let _ = waiting.send(done);
                    }
                }
                cx.notify();
            });
        });
        self.jobs.insert(
            note,
            Job {
                progress: 0.,
                importing,
                separating,
                waiting: Vec::new(),
                stopped,
                _work: work,
            },
        );
        cx.notify();
    }

    pub fn stop(&mut self, note: &str, cx: &mut Context<Self>) {
        if let Some(job) = self.jobs.remove(note) {
            job.stopped.store(true, Ordering::Relaxed);
            cx.notify();
        }
    }

    fn heard(&mut self, note: &str, step: Step, cx: &mut Context<Self>) {
        match step {
            Step::Progress(progress) => {
                if let Some(job) = self.jobs.get_mut(note) {
                    job.progress = progress.clamp(job.progress, 1.);
                    cx.notify();
                }
            }
            Step::Imported => {
                if let Some(job) = self.jobs.get_mut(note) {
                    (job.progress, job.importing) = (0., false);
                    cx.notify();
                }
            }
            Step::Fallback { failed, next } => say_fallback(&failed, &next, cx),
        }
    }
}

fn say_fallback(failed: &str, next: &str, cx: &mut Context<Transcriber>) {
    cx.emit(TranscriberEvent::Fallback(fallback_text(failed, next)));
}

fn fallback_text(failed: &str, next: &str) -> SharedString {
    let text =
        tr("{failedLabel} could not transcribe this recording. Trying {fallbackLabel} instead.");
    fill(fill(text, "failedLabel", failed), "fallbackLabel", next)
}

async fn transcribe(
    db: &Db,
    files: Arc<FsSyncCore>,
    keys: Keys,
    (here, voices): (&Here, Option<&Voices>),
    link: &Arc<Link>,
    note: &str,
    Hearing {
        capture,
        file,
        choice,
        separate,
    }: Hearing,
) -> Result<(), Failure> {
    if let Some(file) = file {
        let name = file.path.file_name().unwrap_or_default();
        let name = name.to_string_lossy().into_owned();
        let steps = link.steps.clone();
        let progress = move |part: f64| {
            let _ = steps.unbounded_send(Step::Progress(part as f32));
        };
        let imported =
            store::import_recording(db, &files, note, (file.path, file.dates_note), progress).await;
        imported.map_err(|error| Failure::Import(name, error))?;
        let _ = link.steps.unbounded_send(Step::Imported);
        if link.is_cancelled() {
            return Err(Failure::Stopped);
        }
    }
    let id = note.to_owned();
    let recorded = tokio::task::spawn_blocking(move || {
        let Some(path) = store::recording(&files, &id)? else {
            return Ok(None);
        };
        let length = audio::source_metadata(&path)?.duration_ms;
        anyhow::Ok(Some((path, length)))
    })
    .await
    .context("look for the recording")??;
    if let Some(transcript) = separate {
        let (path, _) = recorded.ok_or(Failure::NoRecording)?;
        return tell_apart(db, voices, link, note, &transcript, path).await;
    }
    let Some((path, length)) = recorded else {
        return Err(Failure::Stopped);
    };
    // A file that is shorter than it was began again.
    let capture = capture.map(|capture| Capture {
        offset: match length {
            Some(length) if length + 1000 >= capture.offset => capture.offset.min(length),
            _ => 0,
        },
        ..capture
    });

    let speech = store::load_speech(db, &keys, note, &choice)
        .await
        .map_err(Failure::Setup)?;
    let whose = Whose::expected(db, voices, note).await;
    let isolated = capture.as_ref().is_some_and(|capture| capture.isolated);
    let recording = path.to_string_lossy().into_owned();
    let (used, heard) = hear_with_any(
        (here, For::Notes),
        link,
        note,
        (&recording, &whose),
        &speech,
    )
    .await?;
    match store::save_transcription(db, note, used, &speech, &heard, capture).await? {
        Saved::Yes(transcript) => {
            if let (Some(voices), Some(transcript)) = (voices, transcript) {
                voiceprints::learn(voices, db, note, transcript, &path, isolated).await;
            }
            Ok(())
        }
        Saved::NothingNew => Err(Failure::NoSpeech),
        Saved::MuchLess => Err(Failure::MuchLess),
    }
}

/// Whose voices are expected in a recording.
#[derive(Default)]
struct Whose {
    known: Vec<KnownSpeaker>,
    /// Leaves out who else the microphone hears.
    only_mine: bool,
}

impl Whose {
    async fn expected(db: &Db, voices: Option<&Voices>, note: &str) -> Self {
        let Some(voices) = voices else {
            return Self::default();
        };
        let known = known_speakers_for_session(voices, note).await.into_iter();
        Self {
            known: known
                .map(|speaker| KnownSpeaker {
                    id: speaker.id,
                    embedding: speaker.embedding,
                })
                .collect(),
            only_mine: voiceprints::only_mine(voices, db, "meeting_own_voice_only").await,
        }
    }
}

/// Labels the words that a transcript has with who says them.
async fn tell_apart(
    db: &Db,
    voices: Option<&Voices>,
    link: &Arc<Link>,
    note: &str,
    transcript: &str,
    recording: PathBuf,
) -> Result<(), Failure> {
    let of = store::load_unseparated(db, note, transcript).await?;
    let Some(of) = of else {
        return Err(Failure::Stopped);
    };
    let whose = Whose::expected(db, voices, note).await;
    let params = BatchParams {
        session_id: note.to_owned(),
        provider: BatchProvider::LocalDiarization,
        file_path: recording.to_string_lossy().into_owned(),
        model: Some(store::SEPARATOR.into()),
        base_url: String::new(),
        api_key: String::new(),
        languages: Vec::new(),
        keywords: Vec::new(),
        keyword_boost: Default::default(),
        num_speakers: of.speakers,
        min_speakers: None,
        max_speakers: None,
        known_speakers: whose.known,
        diarize_words: of.for_model(),
        noise_cleanup: of.noise_cleanup,
        own_voice_only: whose.only_mine,
    };
    let answer = run_batch(link.clone(), params).await;
    if link.is_cancelled() {
        return Err(Failure::Stopped);
    }
    let answer = answer.map_err(|error| Failure::Separation(error.to_string()))?;
    let heard = anlg_transcript::batch_response_words(&answer.response);
    if !store::has_two_voices(&heard) {
        return Err(Failure::OneVoice);
    }
    match store::save_separation(db, note, &of, &heard).await? {
        Saved::Yes(saved) => {
            if let (Some(voices), Some(saved)) = (voices, saved) {
                voiceprints::learn(voices, db, note, saved, &recording, false).await;
            }
            Ok(())
        }
        Saved::NothingNew => Err(Failure::NoSpeech),
        Saved::MuchLess => Err(Failure::MuchLess),
    }
}

/// Hears a recording with the model of the settings, or with the other one when
/// it fails.
async fn hear_with_any<'a>(
    here: (&Here, For),
    link: &Arc<Link>,
    id: &str,
    path: (&str, &Whose),
    speech: &'a Speech,
) -> Result<(&'a SpeechModel, Vec<anlg_transcript::BatchTranscriptWord>), Failure> {
    let mut used = &speech.model;
    let mut heard = hear(here, link, id, path, speech, used).await;
    if let (Err(Failure::Provider(reason)), Some(fallback)) = (&heard, &speech.fallback) {
        tracing::warn!(reason, model = used.model, "a model failed");
        let _ = link.steps.unbounded_send(Step::Fallback {
            failed: used.model.clone(),
            next: fallback.model.clone(),
        });
        used = fallback;
        heard = hear(here, link, id, path, speech, used).await;
    }
    let heard = heard?;
    // Another one, of a longer recording, may have taken its place.
    if link.is_cancelled() {
        return Err(Failure::Stopped);
    }
    Ok((used, heard))
}

async fn hear(
    (here, whose): (&Here, For),
    link: &Arc<Link>,
    note: &str,
    (path, voices): (&str, &Whose),
    speech: &Speech,
    model: &SpeechModel,
) -> Result<Vec<anlg_transcript::BatchTranscriptWord>, Failure> {
    let served = match &model.local {
        Some(local) => Some(here.speech(whose, local).await.map_err(Failure::Provider)?),
        None => None,
    };
    if link.is_cancelled() {
        return Err(Failure::Stopped);
    }
    let address = served.as_ref().map(|served| served.address.clone());
    let params = BatchParams {
        session_id: note.to_owned(),
        provider: model.provider.clone(),
        file_path: path.to_owned(),
        model: Some(model.model.clone()),
        base_url: address.unwrap_or_else(|| model.address.clone()),
        api_key: model.key.clone(),
        languages: model.languages.clone(),
        keywords: speech.keywords.clone(),
        keyword_boost: speech.keyword_boost,
        num_speakers: speech.speakers,
        min_speakers: None,
        max_speakers: None,
        known_speakers: voices.known.clone(),
        diarize_words: Vec::new(),
        noise_cleanup: speech.noise_cleanup,
        own_voice_only: voices.only_mine,
    };
    let answer = run_batch(link.clone(), params).await;
    drop(served);
    if link.is_cancelled() {
        return Err(Failure::Stopped);
    }
    let answer = answer.map_err(|error| Failure::Provider(error.to_string()))?;
    let words = anlg_transcript::batch_response_words(&answer.response);
    if words.is_empty() {
        return Err(Failure::NoSpeech);
    }
    Ok(words)
}
