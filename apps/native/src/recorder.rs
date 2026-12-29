use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use anlg_audio::AudioProvider;
use anlg_db_core::Db;
use anlg_listener_core::{
    DegradedError, ListenerRuntime, SessionDataEvent, SessionErrorEvent, SessionLifecycleEvent,
    SessionProgressEvent, SpeakerEmbedder, TranscriptionHealth, TranscriptionHealthEvent,
    TranscriptionMode,
    actors::{RootActor, RootArgs, RootMsg, SessionMsg, SessionParams, SourceActor, SourceMsg},
};
use anlg_meeting_runtime::{AfterStopAction, StoppedMeeting, plan_after_stop};
use anlg_meeting_transcripts::LiveTranscriptJournal;
use anlg_transcript::{FinalizedWord, PartialWord, WordState};
use anyhow::Context as _;
use futures::{StreamExt as _, channel::mpsc, channel::oneshot};
use gpui::{App, AppContext as _, Context, Entity, EventEmitter, Global, SharedString, Task};
use ractor::{Actor as _, ActorRef, rpc::CallResult};
use tokio::{
    runtime::{Handle, Runtime},
    sync::OnceCell,
};

use crate::{
    i18n::{fill, tr},
    models::{self, For, Here},
    store::{self, Capture, Keys, LiveSpeech, Store},
    voiceprints,
};

mod sound;

pub use sound::{HoldsComputer, source_key};

const TICK: Duration = Duration::from_millis(500);
/// How long the recording waits for the live transcription's key, which the
/// person may have to allow.
const KEY_WAIT: Duration = Duration::from_secs(5);
/// The words that are kept while they are not saved.
const MOST_UNSAVED: usize = 500;
/// How many bars show how loud it is.
pub const LEVELS: u8 = 4;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Phase {
    #[default]
    Idle,
    Starting,
    Recording,
    /// Finishing the file.
    Saving,
}

pub enum RecorderEvent {
    /// The note has a new recording, or more of the one it had, that still has to
    /// be transcribed.
    Recorded { note: String, capture: Capture },
    /// And this one has all its text already.
    Transcribed { note: String, capture: Capture },
    /// Something changed by itself and is fine.
    News(SharedString),
    /// Something the person has to know.
    Trouble(SharedString),
}

enum Event {
    Ended {
        note: String,
        failed: bool,
        live: Option<Live>,
        isolated: bool,
    },
    Heard(Vec<FinalizedWord>, Vec<PartialWord>),
    /// The live transcription goes on, or what holds it back.
    Live(Result<(), Hindrance>),
    Saved(i64),
    /// Of the microphone and of the computer.
    Level(u16, u16),
    Paused(bool),
    /// With the microphone that is heard.
    Ready(Option<String>),
    Trouble(String),
}

enum Hindrance {
    Failed(DegradedError),
    /// There is sound and no words come.
    Silent,
}

impl Hindrance {
    fn text(&self) -> SharedString {
        let paused = match self {
            Self::Failed(DegradedError::AuthenticationFailed { .. }) => {
                tr("Live transcript paused because {providerName} rejected your API key.")
            }
            Self::Failed(DegradedError::ProviderConfiguration { .. }) => tr(
                "Live transcript paused because {providerName} rejected the transcription settings.",
            ),
            Self::Failed(_) => {
                tr("Live transcript paused because Librelog can't reach {providerName}.")
            }
            Self::Silent => {
                tr("Live transcript paused because {providerName} stopped sending words.")
            }
        };
        let paused = fill(paused, "providerName", &tr("the transcription service"));
        let saved = tr(
            "Your audio is still being saved, and the missing part will be filled in from the recording.",
        );
        format!("{paused} {saved}").into()
    }
}

/// The live transcription of what is being recorded.
struct Live {
    journal: LiveTranscriptJournal,
    health: TranscriptionHealth,
    active: bool,
    separates_voices: bool,
}

struct Voices(anlg_embedding::EmbeddingExtractor);

impl SpeakerEmbedder for Voices {
    fn embed(&mut self, samples: &[f32]) -> Option<Vec<f32>> {
        self.0.compute_optional(samples).ok().flatten()
    }
}

/// The part of the recorder that the audio threads talk to.
struct Link {
    profile: PathBuf,
    events: mpsc::UnboundedSender<Event>,
    live: Mutex<Option<Live>>,
    /// The microphone hears nobody but the person.
    isolated: AtomicBool,
}

impl Link {
    fn send(&self, event: Event) {
        let _ = self.events.unbounded_send(event);
    }

    fn with_live<T>(&self, change: impl FnOnce(&mut Option<Live>) -> T) -> T {
        change(&mut self.live.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn observe(&self, event: TranscriptionHealthEvent) {
        let stalled = self.with_live(|live| {
            let live = live.as_mut()?;
            let health = std::mem::take(&mut live.health);
            let (health, stalled) = health.reduce(event, Instant::now());
            live.health = health;
            stalled
        });
        match stalled {
            Some(true) => self.send(Event::Live(Err(Hindrance::Silent))),
            Some(false) => self.send(Event::Live(Ok(()))),
            None => {}
        }
    }
}

impl anlg_storage::StorageRuntime for Link {
    fn global_base(&self) -> Result<PathBuf, anlg_storage::Error> {
        Ok(self.profile.clone())
    }

    fn vault_base(&self) -> Result<PathBuf, anlg_storage::Error> {
        Ok(self.profile.clone())
    }
}

impl ListenerRuntime for Link {
    fn emit_lifecycle(&self, event: SessionLifecycleEvent) {
        match event {
            SessionLifecycleEvent::Active {
                requested_transcription_mode: requested,
                current_transcription_mode: current,
                error,
                ..
            } => {
                let live = current == TranscriptionMode::Live;
                self.observe(TranscriptionHealthEvent::Active {
                    requested: requested == TranscriptionMode::Live,
                    live,
                    degraded: error.is_some(),
                });
                let hears = self.with_live(|state| {
                    let hears = state.as_mut().map(|state| state.active = live);
                    hears.is_some()
                });
                if hears {
                    self.send(Event::Live(match error {
                        Some(error) => Err(Hindrance::Failed(error)),
                        None if live => Ok(()),
                        None => Err(Hindrance::Silent),
                    }));
                }
            }
            SessionLifecycleEvent::Finalizing { .. } => {
                self.observe(TranscriptionHealthEvent::Finalizing);
            }
            SessionLifecycleEvent::Inactive {
                session_id, error, ..
            } => self.send(Event::Ended {
                note: session_id,
                failed: error.is_some(),
                live: self.with_live(Option::take),
                isolated: self.isolated.swap(false, Ordering::Relaxed),
            }),
        }
    }

    fn emit_progress(&self, event: SessionProgressEvent) {
        if let SessionProgressEvent::AudioReady { device, .. } = event {
            self.send(Event::Ready(device));
        }
    }

    fn emit_error(&self, event: SessionErrorEvent) {
        if let SessionErrorEvent::AudioError { error, .. } = event {
            self.send(Event::Trouble(error));
        }
    }

    fn emit_data(&self, event: SessionDataEvent) {
        match event {
            SessionDataEvent::AudioAmplitude { mic, speaker, .. } => {
                self.observe(TranscriptionHealthEvent::Level { mic, speaker });
                self.send(Event::Level(mic, speaker));
            }
            SessionDataEvent::MicIsolated { value, .. } => {
                self.isolated.store(value, Ordering::Relaxed);
            }
            SessionDataEvent::CapturePaused { value, .. } => {
                self.observe(TranscriptionHealthEvent::Paused(value));
                self.send(Event::Paused(value));
            }
            SessionDataEvent::TranscriptDelta { delta, .. } => {
                self.observe(TranscriptionHealthEvent::Transcript {
                    final_words: !delta.new_words.is_empty(),
                    partial_words: !delta.partials.is_empty(),
                });
                self.send(Event::Heard(
                    delta.new_words.clone(),
                    delta.partials.clone(),
                ));
                self.with_live(|live| {
                    if let Some(live) = live {
                        live.journal.append(*delta);
                    }
                });
            }
            _ => {}
        }
    }

    fn live_speaker_embedder(&self) -> Option<Box<dyn SpeakerEmbedder>> {
        if !self.with_live(|live| live.as_ref().is_some_and(|live| live.separates_voices)) {
            return None;
        }
        match anlg_embedding::EmbeddingExtractor::new() {
            Ok(extractor) => Some(Box::new(Voices(extractor))),
            Err(error) => {
                tracing::warn!(%error, "could not start telling the voices apart");
                None
            }
        }
    }
}

/// What runs the recordings. It also finishes the ones a crash interrupted.
#[derive(Clone)]
struct Engine {
    runtime: Handle,
    link: Arc<Link>,
    audio: Arc<dyn AudioProvider>,
    db: Arc<Db>,
    keys: Keys,
    here: Here,
    root: Arc<OnceCell<ActorRef<RootMsg>>>,
}

impl Engine {
    async fn root(&self) -> anyhow::Result<&ActorRef<RootMsg>> {
        self.root
            .get_or_try_init(|| async {
                let args = RootArgs {
                    runtime: self.link.clone(),
                    audio: self.audio.clone(),
                };
                let (root, _) = RootActor::spawn(None, RootActor, args)
                    .await
                    .context("start the recorder")?;
                Ok(root)
            })
            .await
    }

    /// Gets ready to write what is said while it is recorded, when the chosen
    /// model can hear it.
    async fn listen(&self, note: &str, began: u64) -> Option<LiveSpeech> {
        let load = store::load_live_speech(&self.db, &self.keys, note);
        let speech = match tokio::time::timeout(KEY_WAIT, load).await {
            Ok(Ok(speech)) => speech?,
            // Said once the recording ends, when it matters.
            Ok(Err(error)) => {
                tracing::info!(%error, "nothing is transcribed live");
                return None;
            }
            Err(_) => {
                tracing::warn!("the key of the provider took too long");
                return None;
            }
        };
        // A model of this computer that isn't here yet hears nothing.
        if let Some(local) = &speech.model.local
            && let Err(error) = self.here.speech(For::Notes, local).await
        {
            tracing::info!(error, "nothing is transcribed live");
            return None;
        }
        let target = store::live_transcript(&self.db, &speech, began).await;
        let target = target
            .inspect_err(|error| tracing::error!(%error, "could not start a transcript"))
            .ok()?;
        let events = self.link.events.clone();
        let journal = LiveTranscriptJournal::spawn(
            note.to_owned(),
            target,
            Arc::new(self.db.pool().clone()),
            Arc::new(move |status| {
                if let Some(error) = status.error {
                    tracing::error!(error, "could not save what was said");
                } else if let Some(through) = status.persisted_through_ms {
                    let _ = events.unbounded_send(Event::Saved(through));
                }
            }),
        );
        self.link.with_live(|live| {
            *live = Some(Live {
                journal,
                health: TranscriptionHealth::default(),
                active: false,
                separates_voices: speech.separate_voices,
            });
        });
        Some(speech)
    }

    async fn start(
        &self,
        note: String,
        microphone: Option<String>,
        live: Option<&LiveSpeech>,
        own_voice_only: bool,
    ) -> anyhow::Result<()> {
        let mut params = SessionParams {
            session_id: note,
            retain_audio: Some(true),
            languages: Vec::new(),
            onboarding: false,
            transcription_mode: TranscriptionMode::Batch,
            model: String::new(),
            base_url: String::new(),
            api_key: String::new(),
            keywords: Vec::new(),
            keyword_boost: Default::default(),
            mic_device: microphone,
            participant_human_ids: Vec::new(),
            self_human_id: None,
            speaker_assignments: Vec::new(),
            live_diarization: false,
            noise_cleanup: false,
            own_voice_only,
            channel_languages: None,
        };
        if let Some(live) = live {
            params = SessionParams {
                languages: live.model.languages.clone(),
                transcription_mode: TranscriptionMode::Live,
                model: live.model.model.clone(),
                base_url: live.model.address.clone(),
                api_key: live.model.key.clone(),
                keywords: live.keywords.clone(),
                keyword_boost: live.keyword_boost,
                live_diarization: live.separate_voices,
                noise_cleanup: live.noise_cleanup,
                ..params
            };
        }
        let root = self.root().await?;
        match root
            .call(|reply| RootMsg::StartSession(params, reply), None)
            .await?
        {
            CallResult::Success(started) => {
                started.map_err(|error| anyhow::anyhow!("could not start: {error:?}"))
            }
            _ => anyhow::bail!("the recorder is gone"),
        }
    }
}

/// What was just said on a side of the call, the microphone's being 0.
pub struct Said {
    pub side: i32,
    pub text: String,
    pub start: i64,
    pub end: i64,
}

/// What of the sound is heard, as far as the sources said.
#[derive(Default)]
struct Health {
    nothing: bool,
    microphone: Option<bool>,
    computer: Option<bool>,
}

impl Health {
    fn heard(&mut self, code: &str) {
        match code.split(':').next().unwrap_or_default() {
            "audio_capture_ready" => self.nothing = false,
            "audio_capture_unavailable" => self.nothing = true,
            "audio_mic_ready" => self.microphone = Some(true),
            "audio_mic_unavailable" => self.microphone = Some(false),
            "audio_speaker_ready" => self.computer = Some(true),
            "audio_speaker_unavailable" => self.computer = Some(false),
            _ => {}
        }
    }

    fn warning(&self) -> Option<SharedString> {
        match (self.microphone, self.computer) {
            _ if self.nothing => Some(tr("No audio is being captured")),
            (Some(false), Some(false)) => Some(tr("No audio is being captured")),
            (Some(false), Some(true)) => Some(tr("Microphone unavailable. System audio continues")),
            (Some(false), None) => Some(tr("Microphone unavailable")),
            (Some(true), Some(false)) => {
                Some(tr("System audio unavailable. Microphone capture continues"))
            }
            (None, Some(false)) => Some(tr("System audio unavailable")),
            _ => None,
        }
    }
}

/// Records one meeting at a time into its note.
pub struct Recorder {
    engine: Engine,
    /// Dropped here and not by one of its own threads, which can't.
    _runtime: Runtime,
    phase: Phase,
    note: Option<String>,
    /// The time recorded until the last pause.
    before: Duration,
    /// Since when it records without a pause.
    since: Option<Instant>,
    level: u8,
    paused: bool,
    muted: bool,
    /// The call app muted it, which it doesn't say here.
    call_muted: bool,
    /// How loud it was last, from 0 to 1.
    loudest: f32,
    sides: (f32, f32),
    /// When it started, in milliseconds since 1970.
    began: u64,
    /// How much of the note's recording was there before, in milliseconds.
    offset: u64,
    /// Nobody asked for it.
    by_itself: bool,
    /// Some of the sound could not be written to the file.
    incomplete: bool,
    health: Health,
    /// Whether what is said is written meanwhile, and what holds it back.
    live: Option<Option<SharedString>>,
    /// What was just said and is not in the transcript yet, and up to when it is.
    unsaved: Vec<FinalizedWord>,
    guessed: Vec<PartialWord>,
    saved_through: i64,
    sound: sound::Sound,
    /// Asked to stop while it was starting.
    stop_wanted: bool,
    waiting: Vec<oneshot::Sender<()>>,
    ticks: Task<()>,
    _events: Task<()>,
}

impl EventEmitter<RecorderEvent> for Recorder {}

/// The recorder of the app.
pub struct Recording(pub Entity<Recorder>);

impl Global for Recording {}

pub fn recorder(cx: &App) -> Entity<Recorder> {
    cx.global::<Recording>().0.clone()
}

/// Sets what records the meetings and finds the `keys` of the live transcription,
/// and lists the recordings that a crash left
/// out.
pub fn install(audio: Arc<dyn AudioProvider>, keys: Keys, cx: &mut App) -> anyhow::Result<()> {
    let store = cx.global::<Store>().clone();
    let (sender, mut events) = mpsc::unbounded();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("librelog-recorder")
        .enable_all()
        .build()?;
    let engine = Engine {
        runtime: runtime.handle().clone(),
        link: Arc::new(Link {
            profile: store.profile().to_owned(),
            events: sender,
            live: Mutex::default(),
            isolated: AtomicBool::default(),
        }),
        audio,
        db: store.db(),
        keys,
        here: models::here(cx),
        root: Arc::default(),
    };
    let (files, repairing) = (store.files(), engine.clone());
    let ready = engine
        .runtime
        .spawn(async move { repairing.root().await.map(|_| ()) });
    store.spawn(move |db| async move {
        match ready.await {
            Ok(Ok(())) => {
                if let Err(error) = store::list_missing_recordings(&db, &files).await {
                    tracing::error!(%error, "could not list the recordings left out");
                }
            }
            failed => tracing::error!(?failed, "could not start the recorder"),
        }
    });
    let recorder = cx.new(|cx| Recorder {
        engine,
        _runtime: runtime,
        phase: Phase::Idle,
        note: None,
        before: Duration::ZERO,
        since: None,
        level: 0,
        paused: false,
        muted: false,
        call_muted: false,
        loudest: 0.,
        sides: (0., 0.),
        began: 0,
        offset: 0,
        by_itself: false,
        incomplete: false,
        health: Health::default(),
        live: None,
        unsaved: Vec::new(),
        guessed: Vec::new(),
        saved_through: 0,
        sound: sound::Sound::default(),
        stop_wanted: false,
        waiting: Vec::new(),
        ticks: Task::ready(()),
        _events: cx.spawn(async move |recorder, cx| {
            while let Some(event) = events.next().await {
                let heard = recorder.update(cx, |recorder: &mut Recorder, cx| {
                    recorder.heard(event, cx);
                });
                if heard.is_err() {
                    return;
                }
            }
        }),
    });
    recorder.update(cx, Recorder::follow_the_choices);
    cx.set_global(Recording(recorder));
    Ok(())
}

impl Recorder {
    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// The note it records into, also while it starts and while it saves.
    pub fn note(&self) -> Option<&str> {
        self.note.as_deref()
    }

    pub fn holds(&self, note: &str) -> bool {
        self.note.as_deref() == Some(note)
    }

    pub fn paused(&self) -> bool {
        self.paused
    }

    pub fn muted(&self) -> bool {
        self.muted
    }

    /// Whether the microphone is left out, by the person or by the app of the call.
    pub fn is_silent(&self) -> bool {
        self.muted || self.call_muted
    }

    /// What is wrong with the sound right now.
    pub fn warning(&self) -> Option<SharedString> {
        self.health.warning()
    }

    /// Whether what is said in the note's meeting is being written.
    pub fn hears(&self, note: &str) -> bool {
        self.live.is_some() && self.holds(note)
    }

    /// What holds the live transcription back.
    pub fn hindrance(&self) -> Option<&SharedString> {
        self.live.as_ref()?.as_ref()
    }

    /// Up to when the transcript has what was said.
    pub fn saved_through(&self) -> i64 {
        self.saved_through
    }

    /// What was said after a time and may still change, each side of the call on
    /// its own.
    pub fn just_said(&self, after: i64) -> Vec<String> {
        let sides = self.sides_said(after).into_iter();
        sides.map(|side| side.text).collect()
    }

    pub fn sides_said(&self, after: i64) -> Vec<Said> {
        let known = self.unsaved.iter().filter(|word| word.end_ms > after);
        let known = known.map(|word| (word.start_ms, word.end_ms, word.channel, &*word.text));
        let guessed = self.guessed.iter();
        let guessed = guessed.map(|word| (word.start_ms, word.end_ms, word.channel, &*word.text));
        let mut words: Vec<_> = known.chain(guessed).collect();
        words.sort_by_key(|(start, ..)| *start);
        let mut sides = BTreeMap::<i32, Said>::new();
        for (start, end, side, word) in words {
            let word = word.trim();
            if word.is_empty() {
                continue;
            }
            let said = sides.entry(side).or_insert(Said {
                side,
                text: String::new(),
                start,
                end,
            });
            if !said.text.is_empty() {
                said.text.push(' ');
            }
            said.text.push_str(word);
            said.end = said.end.max(end);
        }
        sides.into_values().collect()
    }

    /// How loud it is, from 0 to `LEVELS`.
    pub fn level(&self) -> u8 {
        self.level
    }

    /// How much was recorded, without the pauses.
    pub fn elapsed(&self) -> Duration {
        self.before + self.since.map(|since| since.elapsed()).unwrap_or_default()
    }

    /// Records without the person asking, so a recording with nothing in it goes
    /// away.
    pub fn start_by_itself(&mut self, note: String, cx: &mut Context<Self>) {
        if self.phase == Phase::Idle {
            self.start(note, cx);
            self.by_itself = true;
        }
    }

    pub fn start(&mut self, note: String, cx: &mut Context<Self>) {
        if self.phase != Phase::Idle {
            return;
        }
        self.by_itself = false;
        self.phase = Phase::Starting;
        self.note = Some(note.clone());
        self.before = Duration::ZERO;
        self.since = None;
        self.level = 0;
        self.paused = false;
        self.muted = false;
        self.call_muted = false;
        self.loudest = 0.;
        self.sides = (0., 0.);
        self.began = chrono::Utc::now().timestamp_millis().max(0) as u64;
        self.incomplete = false;
        self.health = Health::default();
        self.stop_wanted = false;
        self.saved_through = 0;
        self.take_the_computer(cx);
        cx.notify();

        let (engine, began) = (self.engine.clone(), self.began);
        let settings = cx
            .global::<Store>()
            .spawn(|db| async move { store::microphones(&db).await });
        let files = cx.global::<Store>().files();
        let locks = cx.global::<Store>().recording_locks();
        let voices = voiceprints::voices(cx);
        let started = self.engine.runtime.spawn(async move {
            drop(locks.lock(&note).await);
            let id = note.clone();
            let before = tokio::task::spawn_blocking(move || store::recorded_before(&files, &id));
            let offset = before.await??;
            let (order, chosen) = settings.await??;
            let audio = engine.audio.clone();
            let microphone = if order.is_empty() {
                chosen
            } else {
                let connected =
                    tokio::task::spawn_blocking(move || audio.list_mic_devices()).await?;
                sound::first_connected(&order, &connected).or(chosen)
            };
            let live = engine.listen(&note, began).await;
            let only_mine = match &voices {
                Some(voices) => {
                    voiceprints::only_mine(voices, &engine.db, "meeting_own_voice_only").await
                }
                None => false,
            };
            engine
                .start(note, microphone, live.as_ref(), only_mine)
                .await?;
            anyhow::Ok((offset, live))
        });
        cx.spawn(async move |recorder, cx| {
            let outcome = started.await;
            let _ = recorder.update(cx, |recorder, cx| {
                if recorder.phase != Phase::Starting {
                    return;
                }
                if let Ok(Ok((offset, live))) = outcome {
                    recorder.offset = offset;
                    if live.as_ref().is_some_and(|live| live.main_language_only) {
                        cx.emit(RecorderEvent::Trouble(tr(
                            "What is written during the meeting is only right for your main language. Transcribe the recording again to get the others.",
                        )));
                    }
                    if live.is_some() && recorder.live.is_none() {
                        recorder.live = Some(None);
                    }
                    recorder.phase = Phase::Recording;
                    recorder.since = (!recorder.paused).then(Instant::now);
                    recorder.tick(cx);
                    recorder.watch_the_microphone(cx);
                    if recorder.stop_wanted {
                        recorder.stop(cx);
                    }
                    cx.notify();
                    return;
                }
                let outcome = outcome.map(|started| started.map(|_| ()));
                tracing::error!(?outcome, "could not start recording");
                if let Some(live) = recorder.engine.link.with_live(Option::take) {
                    live.journal.release();
                }
                recorder.rest(cx);
                cx.emit(RecorderEvent::Trouble(tr("Couldn't start recording")));
            });
        })
        .detach();
    }

    pub fn stop(&mut self, cx: &mut Context<Self>) {
        match self.phase {
            Phase::Starting => self.stop_wanted = true,
            Phase::Recording => {
                self.phase = Phase::Saving;
                self.hold_clock();
                self.ticks = Task::ready(());
                let engine = self.engine.clone();
                self.engine.runtime.spawn(async move {
                    let stopped = match engine.root().await {
                        Ok(root) => root.call(RootMsg::StopSession, None).await.is_ok(),
                        Err(_) => false,
                    };
                    if !stopped {
                        tracing::error!("could not stop recording");
                    }
                });
                cx.notify();
            }
            Phase::Idle | Phase::Saving => {}
        }
    }

    /// Stops, and ends once the file is complete.
    pub fn finish(&mut self, cx: &mut Context<Self>) -> Task<()> {
        if self.phase == Phase::Idle {
            return Task::ready(());
        }
        let (sender, ended) = oneshot::channel();
        self.waiting.push(sender);
        self.stop(cx);
        cx.spawn(async move |_, _| {
            let _ = ended.await;
        })
    }

    pub fn toggle_pause(&mut self, cx: &mut Context<Self>) {
        let Some(note) = self.note.clone().filter(|_| self.phase == Phase::Recording) else {
            return;
        };
        let name = anlg_listener_core::actors::session_supervisor_name(&note);
        let Some(session) = ractor::registry::where_is(name) else {
            return;
        };
        let (session, paused): (ActorRef<SessionMsg>, _) = (session.into(), !self.paused);
        let answer = self.engine.runtime.spawn(async move {
            session
                .call(|reply| SessionMsg::SetPaused(paused, reply), None)
                .await
        });
        cx.spawn(async move |recorder, cx| {
            if let Ok(Ok(CallResult::Success(paused))) = answer.await {
                let _ = recorder.update(cx, |recorder, cx| recorder.set_paused(paused, cx));
            }
        })
        .detach();
    }

    /// Leaves the microphone out. What the computer plays is still recorded.
    pub fn toggle_mute(&mut self, cx: &mut Context<Self>) {
        if self.phase == Phase::Recording {
            self.muted = !self.muted;
            self.send_mute();
            cx.notify();
        }
    }

    /// The person muted themselves in the app of the call.
    pub fn mute_with_call(&mut self, muted: bool) {
        if self.phase == Phase::Recording && self.call_muted != muted {
            self.call_muted = muted;
            self.send_mute();
        }
    }

    /// How loud the louder side was last, from 0 to 1 over 60 dB.
    pub fn loudest(&self) -> f32 {
        self.loudest
    }

    /// How loud the microphone and the computer were last, from 0 to 1.
    pub fn sides(&self) -> (f32, f32) {
        self.sides
    }

    fn source(&self) -> Option<ActorRef<SourceMsg>> {
        let name = SourceActor::name(self.note.as_ref()?);
        Some(ractor::registry::where_is(name)?.into())
    }

    fn send_mute(&self) {
        if let Some(source) = self.source() {
            let _ = source.cast(SourceMsg::SetMicMute(self.muted || self.call_muted));
        }
    }

    fn set_paused(&mut self, paused: bool, cx: &mut Context<Self>) {
        if self.paused == paused {
            return;
        }
        self.paused = paused;
        self.level = 0;
        if paused {
            self.hold_clock();
        } else if self.phase == Phase::Recording {
            self.since = Some(Instant::now());
        }
        cx.notify();
    }

    fn hold_clock(&mut self) {
        self.before = self.elapsed();
        self.since = None;
        self.level = 0;
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        self.ticks = cx.spawn(async move |recorder, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                if recorder.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
        });
    }

    fn heard(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Level(mic, speaker) => {
                let part = |level: u16| f32::from(level.min(1000)) / 1000.;
                self.sides = (part(mic), part(speaker));
                let level = mic.max(speaker);
                self.loudest = f32::from(level.min(1000)) / 1000.;
                let level = (level.min(1000) as f32 / 1000. * f32::from(LEVELS)).ceil() as u8;
                if self.phase == Phase::Recording && !self.paused && level != self.level {
                    self.level = level;
                    cx.notify();
                }
            }
            Event::Paused(paused) => self.set_paused(paused, cx),
            // A source that started again doesn't know of it.
            Event::Ready(device) => {
                self.sound.microphone = device.or(self.sound.microphone.take());
                if self.muted || self.call_muted {
                    self.send_mute();
                }
            }
            Event::Trouble(code) if code.ends_with("_ready") => {
                self.health.heard(&code);
                self.heard_of_the_source(&code, cx);
                cx.notify();
            }
            Event::Trouble(code) if self.heard_of_the_source(&code, cx) => {}
            Event::Trouble(code) => {
                self.health.heard(&code);
                self.incomplete |= code.starts_with("audio_storage_");
                if let Some(text) = trouble(&code) {
                    tracing::warn!(code, "the recording has a problem");
                    cx.emit(RecorderEvent::Trouble(text));
                }
            }
            Event::Heard(words, guessed) => {
                let words = words
                    .into_iter()
                    .filter(|word| word.state == WordState::Final);
                self.unsaved.extend(words);
                let extra = self.unsaved.len().saturating_sub(MOST_UNSAVED);
                self.unsaved.drain(..extra);
                self.guessed = guessed;
                cx.notify();
            }
            Event::Saved(through) => self.saved_through = through,
            Event::Live(state) => {
                self.live = Some(state.err().map(|hindrance| hindrance.text()));
                cx.notify();
            }
            Event::Ended {
                note,
                failed,
                live,
                isolated,
            } => self.ended(note, failed, live, isolated, cx),
        }
    }

    fn ended(
        &mut self,
        note: String,
        failed: bool,
        live: Option<Live>,
        isolated: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.holds(&note) {
            return;
        }
        if failed && self.phase != Phase::Saving {
            cx.emit(RecorderEvent::Trouble(tr(
                "The recording stopped by itself. What it had until then is in the note.",
            )));
        }
        self.phase = Phase::Saving;
        self.hold_clock();
        self.ticks = Task::ready(());
        cx.notify();
        let store = cx.global::<Store>();
        let files = store.files();
        let complete = !failed && !self.incomplete;
        let mut capture = Capture {
            began: self.began,
            ended: chrono::Utc::now().timestamp_millis().max(0) as u64,
            offset: self.offset,
            live: None,
            had_transcript: false,
            isolated,
        };
        let maybe_silence = self.by_itself && self.offset == 0;
        let id = note.clone();
        let settled = store.spawn(move |db| async move {
            let mut meeting = StoppedMeeting {
                has_audio: false,
                live_transcription_active: false,
                needs_batch_repair: false,
                transcript_write_failed: false,
                refine_speakers: false,
                can_run_batch: true,
                summary_pending: false,
            };
            let requested = live.is_some();
            if let Some(live) = live {
                meeting.live_transcription_active = live.active;
                meeting.needs_batch_repair = live.health.needs_repair();
                let (transcript, whole) = settle(&db, &id, live.journal, capture.ended).await;
                capture.live = transcript;
                meeting.transcript_write_failed = !whole;
            }
            let heard_all = !requested || meeting.live_transcription_active;
            if maybe_silence
                && heard_all
                && capture.live.is_none()
                && !meeting.needs_batch_repair
                && !meeting.transcript_write_failed
                && store::discard_silence(&db, &files, &id)
                    .await
                    .unwrap_or_else(|error| {
                        tracing::warn!(%error, "could not tell if anything was said");
                        false
                    })
            {
                return Ok(Settled::Silence);
            }
            meeting.has_audio =
                store::settle_recording(&db, &files, &id, capture.began, complete).await?;
            let again = plan_after_stop(&meeting).action == AfterStopAction::BatchThenEnhance;
            if meeting.has_audio && !again {
                store::text_is_complete(&db, &id).await?;
            }
            capture.had_transcript =
                store::has_transcript(&db, &id, capture.live.as_deref()).await?;
            anyhow::Ok(match meeting.has_audio {
                true => Settled::Meeting(capture, again),
                false => Settled::Nothing,
            })
        });
        cx.spawn(async move |recorder, cx| {
            let settled = settled.await;
            let _ = recorder.update(cx, |recorder, cx| {
                match settled {
                    Ok(Ok(Settled::Meeting(capture, true))) => {
                        cx.emit(RecorderEvent::Recorded { note, capture });
                    }
                    Ok(Ok(Settled::Meeting(capture, false))) => {
                        cx.emit(RecorderEvent::Transcribed { note, capture });
                    }
                    Ok(Ok(Settled::Silence)) => {}
                    Ok(Ok(Settled::Nothing)) => {
                        cx.emit(RecorderEvent::Trouble(tr("Nothing was recorded.")));
                    }
                    failed => tracing::error!(?failed, "could not list a recording"),
                }
                recorder.rest(cx);
            });
        })
        .detach();
    }

    fn rest(&mut self, cx: &mut Context<Self>) {
        self.phase = Phase::Idle;
        self.note = None;
        self.leave_the_computer(cx);
        self.live = None;
        self.unsaved.clear();
        self.guessed.clear();
        self.ticks = Task::ready(());
        for waiting in self.waiting.drain(..) {
            let _ = waiting.send(());
        }
        cx.notify();
    }
}

/// What a recording left.
#[derive(Debug)]
enum Settled {
    /// With whether it still has to be transcribed.
    Meeting(Capture, bool),
    Nothing,
    /// It started by itself and nobody spoke, so it was deleted.
    Silence,
}

/// Saves the rest of what was said. Says the transcript that has it, when
/// something was, and whether it has all of it.
async fn settle(
    db: &Db,
    note: &str,
    journal: LiveTranscriptJournal,
    ended: u64,
) -> (Option<String>, bool) {
    let saved = journal.flush().await;
    journal.release();
    let saved = match saved {
        Ok(saved) => saved,
        Err(error) => {
            tracing::error!(error, "could not save what was said");
            return (None, false);
        }
    };
    if !saved.transcript_created {
        return (None, saved.error.is_none());
    }
    let settled = store::settle_live(db, note, &saved.transcript_id, ended).await;
    if let Err(error) = &settled {
        tracing::error!(%error, "could not finish a live transcript");
    }
    (
        Some(saved.transcript_id),
        saved.error.is_none() && settled.is_ok(),
    )
}

fn trouble(code: &str) -> Option<SharedString> {
    let text = if code.starts_with("audio_saving_delayed") {
        tr("Audio saving is delayed")
    } else if code == "audio_disk_low" {
        tr("Disk almost full")
    } else if code.starts_with("audio_storage_") {
        tr("Audio saving was interrupted")
    } else if code.starts_with("audio_mic_unavailable") {
        tr("The microphone can't be heard. The computer's sound is still recorded.")
    } else if code.starts_with("audio_speaker_unavailable") {
        tr("The computer's sound can't be heard. Your microphone is still recorded.")
    } else if code.starts_with("audio_capture_unavailable") {
        tr("Nothing can be heard right now. Check your microphone.")
    } else {
        return None;
    };
    Some(text)
}
