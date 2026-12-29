//! "Annotate in the code": the screen is recorded while the person talks and
//! draws over it, and a summary with pictures is left on the clipboard for a
//! coding agent. What happens next is decided by `anlg_annotate_runtime`; this
//! carries it out.

#[cfg(target_os = "linux")]
pub mod capsule;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod computer;
#[cfg(target_os = "linux")]
pub mod ink;
mod outside;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
#[cfg(test)]
mod tests;
#[cfg(target_os = "linux")]
pub mod windows;
mod words;

use std::{
    collections::HashMap,
    io::Write as _,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use anlg_annotate_engine::{self as engine, Listed, TranscriptInput, VideoImport, WordInput};
use anlg_annotate_runtime::{
    self as core, Effect, Event, Failure, Finalized, LastDestinations, Options, Step, Transcript,
};
pub use anlg_annotate_runtime::{Phase, Place, Refusal, Request, RequestState};
use anlg_audio_actual::ActualAudio;
use anlg_db_core::Db;
use anlg_global_shortcuts::AnnotateShortcutEvent;
use futures::{
    StreamExt as _,
    channel::mpsc::{UnboundedSender, unbounded},
};
use gpui::{App, AppContext as _, Context, Entity, EventEmitter, Global, SharedString, Task};
use tokio::runtime::{Handle, Runtime};

#[cfg(any(target_os = "linux", target_os = "macos"))]
use computer::Computer;
#[cfg(target_os = "linux")]
pub use computer::set_area_picker;
pub use outside::{Answer, Hold, Outside, Recording};
pub use words::act as act_name;

use crate::{
    hotkeys::Hotkeys,
    models::{self, For, Here, Warm},
    recorder::{self, recorder},
    store::{self, AnnotateChoices, AnnotateKeys, Keys, SETTINGS_TABLES, Store},
    transcriber,
};

/// The settings are looked at again this long after a change.
const SETTLE: Duration = Duration::from_millis(200);
/// Where the last annotation of each app and website was pasted.
const DESTINATIONS: &str = "annotate-destinations.json";

pub enum Annotated {
    Notice(Toast),
    /// One is ready, with the note of the meeting it was recorded in.
    Made {
        id: String,
        meeting: Option<String>,
    },
    /// Another program asks the person to show something.
    Asked(Request),
    /// The person needs not be asked any more.
    NotAsked(String),
    /// Where what a program asked for stands.
    Reported {
        request: String,
        state: RequestState,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Toast {
    pub text: SharedString,
    pub failed: bool,
    pub act: Option<Act>,
}

/// What the button of a toast does.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Reveal(PathBuf),
    PasteInto(Finalized, Place),
    OpenScreenSettings,
}

/// What the parts that work on their own tell the one that decides.
pub enum Message {
    Core(Event),
    Shortcut(anlg_global_shortcuts::Event),
    /// Why the shortcuts don't work.
    NotHeld(String),
    Choices(Arc<AnnotateChoices>),
    /// One records, maybe during a meeting.
    Began {
        id: String,
        meeting: Option<String>,
    },
    /// The app or website that was in front when one began.
    Source {
        id: String,
        source: String,
    },
    Say(Toast),
    /// An annotation went into a place.
    WentTo {
        id: String,
        place: Place,
    },
    Gone(Place),
}

type Messages = UnboundedSender<Message>;

pub struct Annotate {
    runtime: Runtime,
    outside: Arc<dyn Outside>,
    messages: Messages,
    db: Arc<Db>,
    keys_of_providers: Keys,
    here: Here,
    /// Keeps the model loaded while the person talks.
    warm: Option<Warm>,
    core: core::Runtime,
    phase: Phase,
    choices: Option<Arc<AnnotateChoices>>,
    held: AnnotateKeys,
    destinations: LastDestinations,
    destinations_file: PathBuf,
    /// The app or website where each annotation was recorded, by its id.
    sources: HashMap<String, String>,
    /// The note of the meeting each one was recorded in. It is only ready once
    /// the narration is transcribed, which may be after the meeting.
    meetings: HashMap<String, String>,
    loading: Task<()>,
    _messages: Task<()>,
}

impl EventEmitter<Annotated> for Annotate {}

struct Annotating(Entity<Annotate>);

impl Global for Annotating {}

pub fn annotate(cx: &App) -> Entity<Annotate> {
    cx.global::<Annotating>().0.clone()
}

/// Whether one records or is being prepared.
pub fn annotating(cx: &App) -> bool {
    cx.try_global::<Annotating>()
        .is_some_and(|it| it.0.read(cx).phase != Phase::Idle)
}

/// Whether annotations can be made on this computer.
pub fn available() -> bool {
    core::supported(std::env::consts::OS, false) && !cfg!(target_os = "windows")
}

/// Where the annotations of a profile are, which the recorder wants whole.
pub fn folder(store: &Store) -> PathBuf {
    let folder = store.profile().join("annotations");
    std::path::absolute(&folder).unwrap_or(folder)
}

/// Listens to the shortcuts of annotations while the settings have them on. Has
/// to come after the recorder of meetings.
pub fn install(
    keys: Keys,
    outside: impl FnOnce(&Handle, Messages) -> Arc<dyn Outside>,
    cx: &mut App,
) -> anyhow::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("librelog-annotate")
        .enable_all()
        .build()?;
    let store = cx.global::<Store>().clone();
    let destinations_file = store.profile().join(DESTINATIONS);
    let destinations = std::fs::read_to_string(&destinations_file).unwrap_or_default();
    let (messages, mut heard) = unbounded();
    let outside = outside(runtime.handle(), messages.clone());
    let here = models::here(cx);
    let annotate = cx.new(|cx| {
        cx.on_app_quit(|this: &mut Annotate, cx| this.finish(cx))
            .detach();
        let mut changes = store.changes();
        cx.spawn(async move |this, cx| {
            while let Some(tables) = changes.recv().await {
                if SETTINGS_TABLES.iter().any(|table| tables.contains(*table))
                    && this.update(cx, |this, cx| this.load(cx)).is_err()
                {
                    return;
                }
            }
        })
        .detach();
        let mut this = Annotate {
            runtime,
            outside,
            messages,
            db: store.db(),
            keys_of_providers: keys,
            here,
            warm: None,
            core: core::Runtime::default(),
            phase: Phase::Idle,
            choices: None,
            held: AnnotateKeys::default(),
            destinations: LastDestinations::from_json(&destinations),
            destinations_file,
            sources: HashMap::new(),
            meetings: HashMap::new(),
            loading: Task::ready(()),
            _messages: cx.spawn(async move |this, cx| {
                while let Some(message) = heard.next().await {
                    if this.update(cx, |this, cx| this.take(message, cx)).is_err() {
                        return;
                    }
                }
            }),
        };
        this.load(cx);
        this
    });
    cx.set_global(Annotating(annotate));
    Ok(())
}

/// The computer that this runs on, for [`install`].
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub fn computer(
    hotkeys: &Arc<Hotkeys>,
    cx: &App,
) -> impl FnOnce(&Handle, Messages) -> Arc<dyn Outside> + use<> {
    let (hotkeys, root) = (hotkeys.clone(), folder(cx.global::<Store>()));
    #[cfg(target_os = "linux")]
    let windows = Arc::new(windows::AppWindows::new(cx));
    move |runtime, messages| {
        Computer::new(
            Arc::new(ActualAudio),
            root,
            &hotkeys,
            runtime,
            messages,
            #[cfg(target_os = "linux")]
            windows,
        )
    }
}

impl Annotate {
    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// Whether the settings have it on.
    pub fn is_on(&self) -> bool {
        self.choices.as_ref().is_some_and(|choices| choices.on)
    }

    /// The computer it works on, whose permissions captures need too.
    pub fn outside(&self) -> Arc<dyn Outside> {
        self.outside.clone()
    }

    /// Records, or ends what records. Nothing happens while it is off.
    pub fn toggle(&mut self, cx: &mut Context<Self>) {
        self.ask(Event::Toggle, cx);
    }

    /// Starts recording, as the button of a request does.
    pub fn record(&mut self, cx: &mut Context<Self>) {
        self.ask(Event::Start, cx);
    }

    /// Another program asks the person for one, which only they can begin.
    pub fn request(&mut self, request: Request, cx: &mut Context<Self>) {
        self.send(Event::Asked(request), cx);
    }

    pub fn decline(&mut self, request: String, cx: &mut Context<Self>) {
        self.send(Event::Declined { request }, cx);
    }

    /// What programs ask through is off, so nobody waits any more.
    pub fn end_requests(&mut self, cx: &mut Context<Self>) {
        self.send(Event::ApiTurnedOff, cx);
    }

    /// Makes an annotation of a ready video, with the clicks kept with it.
    pub fn import_video(
        &mut self,
        path: String,
        clicks: Vec<core::VideoClick>,
        cx: &mut Context<Self>,
    ) {
        self.ask(Event::ImportVideo(core::Video { path, clicks }), cx);
    }

    /// Pastes the last annotation into the app in front.
    pub fn paste_last(&mut self, cx: &mut Context<Self>) {
        self.ask(Event::PasteLast, cx);
    }

    /// Every finished annotation, the newest first.
    pub fn list(&self, cx: &App) -> Task<anyhow::Result<Vec<Listed>>> {
        let listed = self.runtime.spawn(self.outside.list());
        cx.background_spawn(async move { listed.await?.map_err(anyhow::Error::msg) })
    }

    /// Discards what records or is being prepared, before the app ends.
    pub fn finish(&self, cx: &App) -> Task<()> {
        let done = self.runtime.spawn(self.outside.shutdown());
        cx.background_spawn(async move {
            if let Err(error) = done.await {
                tracing::error!(%error, "an annotation was not discarded");
            }
        })
    }

    /// What the button of a toast does.
    pub fn act(&mut self, act: Act, cx: &mut Context<Self>) {
        match act {
            Act::Reveal(path) => cx.reveal_path(&path),
            Act::PasteInto(finalized, place) => {
                let texts = vec![
                    core::shell_escape_path(&finalized.contact_sheet),
                    finalized.summary,
                ];
                let pasted = self.outside.paste_into(texts, place.clone());
                let id = finalized.id;
                self.work(async move {
                    match pasted.await {
                        Ok(()) => Message::WentTo { id, place },
                        Err(error) => {
                            tracing::warn!(error, "could not paste into the last place");
                            Message::Gone(place)
                        }
                    }
                });
            }
            Act::OpenScreenSettings => {
                let opened = self.outside.open_screen_settings();
                let messages = self.messages.clone();
                self.runtime.spawn(async move {
                    if let Err(error) = opened.await {
                        let _ = messages.unbounded_send(Message::Say(words::problem(&error)));
                    }
                });
            }
        }
    }

    fn runs(&self) -> bool {
        core::runs(self.is_on(), self.phase)
    }

    fn ask(&mut self, event: Event, cx: &mut Context<Self>) {
        if self.runs() {
            self.send(event, cx);
        }
    }

    /// Reads the settings again, a moment after they change.
    fn load(&mut self, cx: &mut Context<Self>) {
        if !available() {
            return;
        }
        let (db, messages) = (self.db.clone(), self.messages.clone());
        let runtime = self.runtime.handle().clone();
        let wait = if self.choices.is_some() {
            SETTLE
        } else {
            Duration::ZERO
        };
        self.loading = cx.spawn(async move |_, cx| {
            cx.background_executor().timer(wait).await;
            let loaded = runtime.spawn(async move { AnnotateChoices::load(&db).await });
            match loaded.await.map_err(anyhow::Error::from).flatten() {
                Ok(choices) => {
                    let _ = messages.unbounded_send(Message::Choices(Arc::new(choices)));
                }
                Err(error) => tracing::error!(%error, "could not read how to annotate"),
            }
        });
    }

    fn choose(&mut self, choices: Arc<AnnotateChoices>, cx: &mut Context<Self>) {
        if self.choices.as_ref().map(|before| before.retention) != Some(choices.retention) {
            self.runtime.spawn(self.outside.keep(choices.retention));
        }
        let options = Options {
            available: true,
            enabled: choices.on,
            privacy_mode: choices.private,
            picks_first: choices.picks_first(),
        };
        self.choices = Some(choices);
        self.hold_keys();
        self.send(Event::Options(options), cx);
        cx.notify();
    }

    /// Keeps the keys until what records has ended, also once it is turned off.
    fn hold_keys(&mut self) {
        let keys = match &self.choices {
            Some(choices) if self.runs() => choices.keys.clone(),
            _ => AnnotateKeys::default(),
        };
        if self.held != keys {
            self.held = keys.clone();
            self.outside.hold(Hold::Keys(keys));
        }
    }

    fn take(&mut self, message: Message, cx: &mut Context<Self>) {
        match message {
            Message::Core(event) => self.send(event, cx),
            Message::Shortcut(event) => {
                let event = match event {
                    anlg_global_shortcuts::Event::PasteLastAnnotation => Event::PasteLast,
                    anlg_global_shortcuts::Event::Annotate(event) => match event {
                        AnnotateShortcutEvent::Start => Event::Start,
                        AnnotateShortcutEvent::Stop => Event::Stop,
                        AnnotateShortcutEvent::InkOn => Event::Ink(true),
                        AnnotateShortcutEvent::InkOff | AnnotateShortcutEvent::Escape => {
                            Event::Ink(false)
                        }
                        AnnotateShortcutEvent::Pen => Event::Pen,
                    },
                    _ => return,
                };
                self.ask(event, cx);
            }
            Message::NotHeld(problem) => cx.emit(Annotated::Notice(words::problem(&problem))),
            Message::Choices(choices) => self.choose(choices, cx),
            Message::Began { id, meeting } => {
                if let Some(meeting) = meeting_now(cx).or(meeting) {
                    self.meetings.insert(id, meeting);
                }
            }
            Message::Source { id, source } => {
                self.sources.insert(id, source);
            }
            Message::Say(toast) => cx.emit(Annotated::Notice(toast)),
            Message::WentTo { id, place } => {
                if let Some(source) = self.sources.get(&id) {
                    let now = chrono::Utc::now().timestamp_millis();
                    self.destinations.remember(source, place, now);
                    self.save_destinations();
                }
            }
            Message::Gone(place) => {
                self.destinations.forget(&place);
                self.save_destinations();
                cx.emit(Annotated::Notice(words::not_pasted(&place)));
            }
        }
    }

    fn save_destinations(&self) {
        let (file, json) = (self.destinations_file.clone(), self.destinations.to_json());
        if let Err(error) = write_private(&file, &json) {
            tracing::warn!(%error, "could not keep where an annotation was pasted");
        }
    }

    fn send(&mut self, event: Event, cx: &mut Context<Self>) {
        for effect in self.core.dispatch(event) {
            self.carry_out(effect, cx);
        }
    }

    fn work(&self, work: impl Future<Output = Message> + Send + 'static) {
        let messages = self.messages.clone();
        let work = self.runtime.spawn(work);
        self.runtime.spawn(async move {
            match work.await {
                Ok(message) => {
                    let _ = messages.unbounded_send(message);
                }
                Err(error) => tracing::error!(%error, "a step of an annotation"),
            }
        });
    }

    /// Does a step of an annotation. It always answers, whatever happens.
    fn step<T: Send + 'static>(
        &self,
        step: Step,
        work: impl Future<Output = Result<T, String>> + Send + 'static,
        then: impl FnOnce(T) -> Event + Send + 'static,
    ) {
        let work = self.runtime.spawn(work);
        self.work(async move {
            let done = work.await.unwrap_or_else(|error| Err(error.to_string()));
            Message::Core(match done {
                Ok(done) => then(done),
                Err(error) => Event::StepFailed {
                    step,
                    failure: Failure::of(&error),
                },
            })
        });
    }

    fn carry_out(&mut self, effect: Effect, cx: &mut Context<Self>) {
        let outside = self.outside.clone();
        match effect {
            Effect::Phase(phase) => {
                self.phase = phase;
                self.hold_keys();
                cx.notify();
            }
            Effect::ProbeScreenRecording { step } => {
                self.step(step, outside.screen_access(), move |access| {
                    Event::ScreenRecording { step, access }
                });
            }
            Effect::RequestScreenRecording { step } => {
                let asked = async move {
                    outside.ask_for_screen().await?;
                    outside.screen_access().await
                };
                self.step(step, asked, move |access| Event::ScreenRecording {
                    step,
                    access,
                });
            }
            Effect::CheckMicrophone { step } => {
                let heard = async move { Ok(outside.may_hear().await) };
                self.step(step, heard, move |allowed| Event::Microphone {
                    step,
                    allowed,
                });
            }
            Effect::Start { step, narrate } => self.start(step, narrate, cx),
            Effect::Cancel => {
                self.runtime.spawn(async move {
                    if let Err(error) = outside.cancel().await {
                        tracing::warn!(error, "an annotation was not cancelled");
                    }
                });
            }
            Effect::Stop { step } => self.step(step, outside.stop(), move |it| Event::Stopped {
                step,
                stopped: stopped(it),
            }),
            Effect::ImportVideo { step, video } => {
                let video = VideoImport {
                    path: video.path,
                    clicks: video
                        .clicks
                        .into_iter()
                        .map(|click| engine::ImportedClick {
                            t_ms: click.t_ms,
                            x: click.x,
                            y: click.y,
                        })
                        .collect(),
                };
                self.step(step, outside.import(video), move |it| Event::Stopped {
                    step,
                    stopped: stopped(it),
                });
            }
            Effect::Transcribe { step, audio_path } => self.transcribe(step, audio_path),
            Effect::Finalize {
                step,
                id,
                transcript,
            } => {
                let done = outside.finalize(id, transcript.map(transcript_input));
                self.step(step, done, move |it| Event::Finalized {
                    step,
                    finalized: finalized(it),
                });
            }
            Effect::Copy { step, text } => {
                self.step(step, outside.copy(text), move |()| Event::Copied { step });
            }
            Effect::Status { step } => {
                let status = engine_status(outside.status());
                self.send(Event::Status { step, status }, cx);
            }
            Effect::Latest { step } => {
                self.step(step, outside.latest(), move |it| Event::Latest {
                    step,
                    finalized: it.map(finalized),
                });
            }
            Effect::Insert { step, text } => {
                self.step(step, outside.insert(text), move |()| Event::Inserted {
                    step,
                });
            }
            Effect::Wait { step, ms } => cx
                .spawn(async move |this, cx| {
                    let wait = Duration::from_millis(ms);
                    cx.background_executor().timer(wait).await;
                    let _ = this.update(cx, |this, cx| this.send(Event::Waited { step }, cx));
                })
                .detach(),
            Effect::SetRecording(recording) => outside.hold(Hold::Recording(recording)),
            Effect::HoldModel => {
                let _runtime = self.runtime.enter();
                let db = self.db.clone();
                let find = async move { store::local_annotate_speech(&db).await.ok().flatten() };
                self.warm = Some(self.here.warm_speech(For::Annotate, find));
            }
            Effect::ReleaseModel => self.warm = None,
            Effect::SetInk(on) => say_refused(outside.set_ink(on)),
            Effect::TogglePen => say_refused(outside.toggle_pen()),
            Effect::Ready { finalized, asked } => {
                let source = self.sources.get(&finalized.id).filter(|_| !asked);
                let now = chrono::Utc::now().timestamp_millis();
                let last = source.and_then(|source| self.destinations.suggest(source, now));
                let toast = words::ready(finalized.clone(), last.cloned());
                cx.emit(Annotated::Made {
                    meeting: self.meetings.remove(&finalized.id),
                    id: finalized.id,
                });
                cx.emit(Annotated::Notice(toast));
            }
            Effect::Pasted(finalized) => {
                let exclusions = self.choices.as_ref().map(|it| it.exclusions.clone());
                let place = outside.place_in_front(exclusions.flatten());
                let messages = self.messages.clone();
                self.runtime.spawn(async move {
                    if let Some(place) = place.await.filter(Place::can_come_back) {
                        let id = finalized.id;
                        let _ = messages.unbounded_send(Message::WentTo { id, place });
                    }
                });
            }
            Effect::Notify(notice) => cx.emit(Annotated::Notice(words::notice(notice))),
            Effect::ShowRequest(request) => cx.emit(Annotated::Asked(request)),
            Effect::HideRequest { request } => cx.emit(Annotated::NotAsked(request)),
            Effect::Report { request, state } => cx.emit(Annotated::Reported { request, state }),
        }
    }

    fn start(&self, step: Step, narrate: bool, cx: &App) {
        let Some(choices) = self.choices.clone() else {
            return;
        };
        // Looked at before the area is picked, and never what the screen waits for.
        let place = self
            .runtime
            .spawn(self.outside.place_in_front(choices.exclusions.clone()));
        let started = self.outside.start(Recording {
            choices,
            narrate,
            labels: words::labels(),
        });
        let (messages, meeting) = (self.messages.clone(), meeting_now(cx));
        let started = async move {
            let started = started.await?;
            let id = started.id.clone();
            let _ = messages.unbounded_send(Message::Began {
                id: id.clone(),
                meeting,
            });
            tokio::spawn(async move {
                if let Ok(Some(place)) = place.await {
                    let source = place.key;
                    let _ = messages.unbounded_send(Message::Source { id, source });
                }
            });
            Ok(started.narration)
        };
        self.step(step, started, move |narration| Event::Started {
            step,
            narration,
        });
    }

    fn transcribe(&self, step: Step, audio_path: String) {
        let (db, keys, here, messages) = (
            self.db.clone(),
            self.keys_of_providers.clone(),
            self.here.clone(),
            self.messages.clone(),
        );
        let heard = async move {
            let speech = store::load_annotate_speech(&db, &keys)
                .await
                .map_err(|error| error.to_string())?;
            let id = format!("annotate-{}", uuid::Uuid::new_v4());
            transcriber::hear_narration(&here, &id, &audio_path, &speech, |text| {
                let _ = messages.unbounded_send(Message::Say(Toast {
                    text,
                    failed: false,
                    act: None,
                }));
            })
            .await
        };
        self.step(step, heard, move |transcript| Event::Transcribed {
            step,
            transcript,
        });
    }
}

/// The note of the meeting that is being recorded.
fn meeting_now(cx: &App) -> Option<String> {
    let recorder = recorder(cx).read(cx);
    if recorder.phase() == recorder::Phase::Idle {
        return None;
    }
    recorder.note().map(str::to_owned)
}

fn say_refused(done: Result<(), String>) {
    if let Err(error) = done {
        tracing::warn!(error, "the ink of an annotation");
    }
}

fn stopped(stopped: engine::Stopped) -> core::Stopped {
    core::Stopped {
        id: stopped.id,
        audio_path: stopped.audio_path,
    }
}

fn finalized(finalized: engine::Finalized) -> Finalized {
    Finalized {
        id: finalized.id,
        summary: finalized.summary,
        contact_sheet: finalized.contact_sheet,
    }
}

fn engine_status(status: engine::Status) -> core::EngineStatus {
    core::EngineStatus {
        phase: match status.phase {
            engine::Phase::Idle => core::EnginePhase::Idle,
            engine::Phase::Starting => core::EnginePhase::Starting,
            engine::Phase::Recording => core::EnginePhase::Recording,
            engine::Phase::Finishing => core::EnginePhase::Finishing,
        },
        stopped: status.stopped.map(stopped),
    }
}

fn transcript_input(transcript: Transcript) -> TranscriptInput {
    TranscriptInput {
        provider: transcript.provider,
        model: transcript.model,
        text: transcript.text,
        words: transcript
            .words
            .into_iter()
            .map(|word| WordInput {
                start_ms: word.start_ms,
                end_ms: word.end_ms,
                text: word.text,
            })
            .collect(),
    }
}

/// The names of windows are nobody else's business.
fn write_private(file: &Path, text: &str) -> std::io::Result<()> {
    let folder = file.parent().unwrap_or(Path::new("."));
    let mut new = tempfile::NamedTempFile::new_in(folder)?;
    new.write_all(text.as_bytes())?;
    new.persist(file)?;
    Ok(())
}
