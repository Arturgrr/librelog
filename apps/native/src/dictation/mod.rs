//! Dictation: words said anywhere on the computer, typed where the person is.
//! What happens next is decided by `anlg_dictation_runtime`; this carries it
//! out, each dictation in a [`Job`] of its own.

mod actions;
mod answer;
mod audio_model;
mod changes;
mod check;
mod cleanup_only;
mod control;
mod desktop;
mod draft;
mod ear;
pub mod hud;
mod job;
mod layouts;
mod live;
mod refine;
mod scripts;
mod shortcuts;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
#[cfg(test)]
mod tests;
mod wake;
mod windows;
pub(crate) mod words;

use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::{Arc, Mutex, atomic::AtomicBool, atomic::Ordering},
    time::{Duration, Instant},
};

use anlg_audio::AudioProvider;
use anlg_dictation_core::{StopPhrase, voice_command::VoiceCommand};
use anlg_dictation_engine::{
    hud::{HudEvent, HudPosition},
    insertion, lid,
    preview::RecordingUpdate,
    recorder::Recorder,
    speech::set_vad_tuning,
};
use anlg_dictation_runtime::{
    self as core, DictationEffect as Effect, DictationEvent as Event, DictationKind,
    DictationOutcome, DictationPhase, DictationStatus, DictationStep, Press, StepFailure,
};
use anlg_dictation_sounds::DictationCue;
use anlg_global_shortcuts::{ShortcutEvent, ShortcutMode};
use anlg_hooks::user::HookTrigger;
use futures::{StreamExt as _, channel::mpsc};
use gpui::{App, AppContext as _, Context, Entity, EventEmitter, Global, SharedString, Task};
use tokio::{runtime::Runtime, sync::Notify, task::AbortHandle};

pub use actions::{Deed, To};
pub use check::{Gauge, Gauged, Tried};
pub use control::{Reply, failed};
pub use desktop::{Desktop, Insertion, ThisComputer, copy_picture, copy_text};
pub use ear::{Aim, Ear, Hears, Listening, Model, Tell, Words};
pub use refine::{Processed, Refined, process};
pub use shortcuts::{GlobalKeys, Hold, Keyboard};
pub use wake::WakeState;

use crate::{
    annotate,
    i18n::{fill, tr},
    identity::APP_ID,
    models,
    recorder::{Phase, recorder},
    store::{
        self, DictationChoices, DictationKeys, Keys, MicrophoneRules, SETTINGS_TABLES, SoundRules,
        Store, VOICE_CHAT, WakeWord,
    },
    voiceprints,
};
use actions::Last;
use anlg_known_voices::Voices;
use answer::{Answer, Question};
use draft::{Draft, Edit, Over};
use job::{Desk, Elsewhere, Job, Request, run_hook, watch_correction};
use layouts::Layouts;

/// The settings and the keys are looked at again this long after a change.
const SETTLE: Duration = Duration::from_millis(200);
/// The indicator shows a notice for three seconds, and a held key keeps its own.
const NOTICE_AGAIN: Duration = Duration::from_millis(2_500);
/// The sound of the end is not worth it right after the one of the stop.
const DONE_AFTER_STOP: Duration = Duration::from_secs(2);

pub enum Dictated {
    Say(SharedString),
    Failed(SharedString),
    /// What the model heard when a term of the Dictionary was said.
    Taught {
        term: String,
        text: String,
    },
}

/// What the parts that work on their own tell the one that decides.
pub enum Message {
    Core(Event),
    Shortcut(anlg_global_shortcuts::Event),
    /// The shortcuts work now, or why they don't.
    Held(Option<String>),
    Heard(String, RecordingUpdate),
    Show(HudEvent),
    Say(SharedString),
    Failed(SharedString),
    /// The text went somewhere else than an app.
    WentTo(SharedString),
    /// The key that sends waits, for the person to be able to stop it.
    Sending(bool),
    Choices(Arc<DictationChoices>),
    Stopped(Instant),
    /// What was heard, before anything is done with it.
    Said(String),
    /// What was typed and can be undone.
    Typed(Option<(String, Instant)>),
    /// An action is over, with how the indicator ends.
    Acted(Option<HudEvent>),
    /// A preset waits for its turn, or none does.
    Waits(Option<usize>),
    Command(VoiceCommand),
    Wakes(WakeState),
    /// The keyboard layout in use.
    Layout(String),
    /// The keys were given back, or taken again.
    LetGo(bool),
    /// The phrase that starts a dictation was said, or the one that ends it.
    Woke(bool),
    /// What the model heard for a term of the Dictionary.
    Taught(String, String),
    Ask(Box<Question>),
    Draft(Box<Edit>),
    /// Another instruction for the draft that is open.
    Change(String),
    /// It was in another language than the chosen one.
    Spoke(String),
}

/// Why a step of a dictation did not give anything.
#[derive(Debug)]
pub enum Trouble {
    /// The person stopped it.
    Stopped,
    NothingHeard,
    NothingToRewrite,
    EditFailed,
    Said(SharedString),
}

impl Trouble {
    fn from_engine(message: String) -> Self {
        tracing::warn!(message, "dictation has a problem");
        Self::Said(words::in_language(&message))
    }

    pub fn text(self) -> SharedString {
        match self {
            Self::Stopped => tr("Dictation cancelled."),
            Self::NothingHeard => tr("No speech detected. Please try again."),
            Self::NothingToRewrite => tr(
                "You only said your rewrite phrase, so there was nothing to rewrite and nothing was typed.",
            ),
            Self::EditFailed => {
                tr("Could not edit the selected text with your AI model. It was left unchanged.")
            }
            Self::Said(text) => text,
        }
    }
}

impl From<anyhow::Error> for Trouble {
    fn from(error: anyhow::Error) -> Self {
        Self::from_engine(error.to_string())
    }
}

pub struct Dictation {
    runtime: Runtime,
    desk: Arc<Desk>,
    keyboard: Arc<dyn Keyboard>,
    keys_of_providers: Keys,
    core: core::Runtime,
    executor: u32,
    status: DictationStatus,
    jobs: HashMap<String, Arc<Job>>,
    /// The one that is recording.
    live: Option<Arc<Job>>,
    choices: Option<Arc<DictationChoices>>,
    held: Option<DictationKeys>,
    microphone: MicrophoneRules,
    sounds: Option<SoundRules>,
    loading: Task<()>,
    /// When the shortcut went down, until a double tap locks it.
    down: Option<Instant>,
    sending: bool,
    stopped_at: Option<Instant>,
    /// What the indicator says instead of that it is done.
    label: Option<SharedString>,
    hint: Option<SharedString>,
    shows: bool,
    muted: Task<()>,
    last: Last,
    layouts: Layouts,
    /// The languages that were offered since the app started.
    offered: HashSet<String>,
    draft: Option<Entity<Draft>>,
    /// Waits for the phrase that starts a dictation.
    waking: Option<(WakeWord, AbortHandle)>,
    wake_state: WakeState,
    /// Who waits for the text of a dictation, by its id.
    prints: control::Prints,
    /// Whether the last command changed anything.
    changed: bool,
    /// Why the shortcuts or the last dictation don't work, once they were tried.
    ready: Option<Result<(), String>>,
    /// Waits to see how the person corrects the last text.
    correction: Option<AbortHandle>,
    _messages: Task<()>,
}

impl EventEmitter<Dictated> for Dictation {}

struct Dictating(Entity<Dictation>);

impl Global for Dictating {}

pub fn is_installed(cx: &App) -> bool {
    cx.has_global::<Dictating>()
}

pub fn dictation(cx: &App) -> Entity<Dictation> {
    cx.global::<Dictating>().0.clone()
}

/// Listens to the shortcuts of dictation while the settings have it on. Has to
/// come after the recorder of meetings.
pub fn install(
    audio: Arc<dyn AudioProvider>,
    keys: Keys,
    desktop: Arc<dyn Desktop>,
    keyboard: impl FnOnce(&tokio::runtime::Handle, mpsc::UnboundedSender<Message>) -> Arc<dyn Keyboard>,
    cx: &mut App,
) -> anyhow::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("librelog-dictation")
        .enable_all()
        .build()?;
    let store = cx.global::<Store>().clone();
    desktop::remember_in(store.profile().to_owned());
    let (messages, mut heard) = mpsc::unbounded();
    let desk = Arc::new(Desk {
        recorder: Recorder::new(runtime.handle().clone()),
        owner: format!("{APP_ID}-{}", uuid::Uuid::new_v4()),
        audio,
        desktop,
        meter: hud::meter(),
        db: store.db(),
        folder: store.profile().to_owned(),
        messages: messages.clone(),
        here: models::here(cx),
        meeting: AtomicBool::new(false),
        keys_let_go: AtomicBool::new(false),
        look_again: Notify::new(),
        silent_microphone: Mutex::new(None),
        teaching: Mutex::new(None),
        has_draft: AtomicBool::new(false),
        conversing: AtomicBool::new(false),
    });
    let keyboard = keyboard(runtime.handle(), messages);
    let mut core = core::Runtime::default();
    let executor = core.attach(desk.owner.clone()).executor;
    let status = core.snapshot().status;
    let dictation = cx.new(|cx| {
        cx.observe(&recorder(cx), |this: &mut Dictation, recorder, cx| {
            let meets = recorder.read(cx).phase() != Phase::Idle;
            if this.desk.meeting.swap(meets, Ordering::Relaxed) != meets {
                this.desk.look_again.notify_one();
            }
            this.stop_waiting(cx);
        })
        .detach();
        cx.on_app_quit(|this: &mut Dictation, _| {
            this.keyboard.let_go();
            async {}
        })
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
        let mut this = Dictation {
            runtime,
            desk,
            keyboard,
            keys_of_providers: keys,
            core,
            executor,
            status,
            jobs: HashMap::new(),
            live: None,
            choices: None,
            held: None,
            microphone: MicrophoneRules::default(),
            sounds: None,
            loading: Task::ready(()),
            down: None,
            sending: false,
            stopped_at: None,
            label: None,
            hint: None,
            shows: false,
            muted: Task::ready(()),
            last: Last::default(),
            layouts: Layouts::default(),
            offered: HashSet::new(),
            draft: None,
            waking: None,
            wake_state: WakeState::default(),
            correction: None,
            prints: control::Prints::default(),
            changed: false,
            ready: None,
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
    cx.set_global(Dictating(dictation));
    Ok(())
}

impl Dictation {
    pub fn status(&self) -> &DictationStatus {
        &self.status
    }

    /// An ear for a part of the app that hears the person too. It works with
    /// dictation off.
    pub fn ear(&self) -> Ear {
        let choices = self.choices.as_ref();
        Ear::new(
            self.desk.clone(),
            self.runtime.handle().clone(),
            self.keys_of_providers.clone(),
            choices.map_or_else(MicrophoneRules::default, |it| it.microphone.clone()),
        )
    }

    /// Reads the settings again, a moment after they change.
    fn load(&mut self, cx: &mut Context<Self>) {
        let (desk, keys) = (self.desk.clone(), self.keys_of_providers.clone());
        let runtime = self.runtime.handle().clone();
        let wait = if self.choices.is_some() {
            SETTLE
        } else {
            Duration::ZERO
        };
        self.loading = cx.spawn(async move |_, cx| {
            cx.background_executor().timer(wait).await;
            let of = desk.clone();
            let loaded = runtime.spawn(async move { DictationChoices::load(&of.db, &keys).await });
            match loaded.await {
                Ok(Ok(choices)) => desk.tell(Message::Choices(Arc::new(choices))),
                Ok(Err(error)) => tracing::error!(%error, "could not read how to dictate"),
                Err(error) => tracing::error!(%error, "could not read how to dictate"),
            }
        });
    }

    fn choose(&mut self, choices: Arc<DictationChoices>, cx: &mut Context<Self>) {
        let mut keys = choices.keys.clone();
        if !choices.on {
            keys = DictationKeys {
                actions: keys
                    .actions
                    .into_iter()
                    .filter(|it| it.id == VOICE_CHAT)
                    .collect(),
                ..DictationKeys::default()
            };
        }
        if self.held.as_ref().is_none_or(|held| *held != keys) {
            // The keys that end it may be other ones now.
            if self.held.is_some() {
                self.send(Event::CancelCapture, cx);
            }
            self.keyboard.hold(Hold::Keys(keys.clone()));
            self.held = Some(keys);
        }
        if !choices.on && self.choices.as_ref().is_some_and(|before| before.on) {
            self.send(Event::CancelAll, cx);
        }
        insertion::set_options(choices.insertion.clone());
        set_vad_tuning(choices.detector.0, choices.detector.1);
        self.wait_for_phrase(&choices);
        self.follow_layouts(choices.layouts.clone().filter(|_| choices.on), cx);
        self.set_microphone(&choices, voiceprints::voices(cx));
        if self.sounds.as_ref() != Some(&choices.sounds) {
            self.sounds = Some(choices.sounds.clone());
            let sounds = choices.sounds.clone();
            self.runtime.spawn_blocking(move || set_sounds(&sounds));
        }
        self.choices = Some(choices);
    }

    fn set_microphone(&mut self, choices: &Arc<DictationChoices>, voices: Option<Voices>) {
        let rules = if choices.on {
            let mut rules = choices.microphone.clone();
            rules.stays_open |= self.wake_state.listens();
            rules
        } else {
            MicrophoneRules::default()
        };
        if self.microphone == rules {
            return;
        }
        self.microphone = rules.clone();
        let (desk, choices) = (self.desk.clone(), choices.clone());
        self.runtime.spawn(async move {
            lid::set_clamshell_microphone(rules.with_lid_closed.clone());
            anlg_audio_actual::set_input_channels(rules.channels.clone());
            let chosen = if rules.stays_open {
                desk.microphone(&choices.microphone).await
            } else {
                None
            };
            let only_mine = match voices.filter(|_| rules.only_mine) {
                Some(voices) => voiceprints::know_mine(&voices, &desk.db).await,
                None => false,
            };
            let done = tokio::task::spawn_blocking(move || {
                desk.recorder.set_microphone_options(
                    Some(rules.open_after),
                    rules.voice_isolation,
                    rules.noise_reduction,
                    only_mine,
                )?;
                desk.recorder.set_warm_microphone(
                    desk.audio.clone(),
                    chosen,
                    rules.avoid_bluetooth,
                    rules.stays_open,
                )
            });
            if let Ok(Err(error)) = done.await {
                tracing::warn!(%error, "the microphone is not as the settings say");
            }
        });
    }

    fn wait_for_phrase(&mut self, choices: &DictationChoices) {
        let wake = choices.wake.clone().filter(|_| choices.on);
        if self.waking.as_ref().map(|(wake, _)| wake) == wake.as_ref() {
            return;
        }
        if let Some((_, before)) = self.waking.take() {
            before.abort();
            self.wake_state = WakeState::Off;
        }
        if let Some(wake) = wake {
            self.wake_state = WakeState::Starting;
            let work = self
                .runtime
                .spawn(wake::wait(self.desk.clone(), wake.clone()));
            self.waking = Some((wake, work.abort_handle()));
        }
    }

    /// How it goes with the phrase that starts a dictation.
    pub fn wake_state(&self) -> &WakeState {
        &self.wake_state
    }

    fn woke(&mut self, starts: bool, cx: &mut Context<Self>) {
        let Some((wake, _)) = &self.waking else {
            return;
        };
        match (starts, self.status.capture.clone()) {
            (true, None) => self.press(DictationKind::Dictation, ShortcutMode::Tap, false, cx),
            (false, Some(capture)) => {
                let phrase = StopPhrase {
                    phrase: wake.phrases.stop.clone(),
                    languages: wake.phrases.languages.clone(),
                    heard: true,
                };
                self.send(
                    Event::EndHeard {
                        capture,
                        phrase: Some(phrase),
                    },
                    cx,
                );
            }
            _ => {}
        }
    }

    fn take(&mut self, message: Message, cx: &mut Context<Self>) {
        match message {
            Message::Core(event) => self.send(event, cx),
            Message::Shortcut(anlg_global_shortcuts::Event::Dictation(event)) => {
                self.shortcut(event, cx);
            }
            Message::Shortcut(anlg_global_shortcuts::Event::Mute { muted }) => {
                self.mute(muted, cx);
            }
            Message::Shortcut(event) => self.act(event, cx),
            Message::Held(None) => {
                tracing::info!("the shortcuts of dictation are set");
                self.ready = Some(Ok(()));
            }
            Message::Held(Some(problem)) => {
                tracing::warn!(problem, "the shortcuts of dictation are not available");
                self.ready = Some(Err(problem.clone()));
                cx.emit(Dictated::Failed(words::in_language(&problem)));
            }
            Message::Heard(id, update) => self.heard(&id, update, cx),
            Message::Show(mut event) => {
                // The capsule of an annotation has the top of the screen.
                if let HudEvent::Started { position, .. } = &mut event
                    && matches!(position, HudPosition::Top | HudPosition::Notch)
                    && annotate::annotating(cx)
                {
                    *position = HudPosition::Bottom;
                }
                self.shows |= matches!(event, HudEvent::Started { .. });
                self.show(event, cx);
            }
            Message::Say(text) => cx.emit(Dictated::Say(text)),
            Message::Failed(text) => cx.emit(Dictated::Failed(text)),
            Message::WentTo(label) => {
                // The indicator is the next one's while it records.
                if self.status.capture.is_some() {
                    self.notice(label, cx);
                } else {
                    self.label = Some(label);
                }
            }
            Message::Sending(waits) => {
                self.sending = waits;
                if waits {
                    self.notice(tr("Sending in 2 seconds. Press Escape to cancel."), cx);
                }
                if self.status.capture.is_none() {
                    self.keyboard.hold(Hold::Active(waits, false));
                }
            }
            Message::Choices(choices) => self.choose(choices, cx),
            Message::Stopped(at) => self.stopped_at = Some(at),
            Message::Said(text) => self.last.heard = text,
            Message::Typed(typed) => self.last.typed = typed,
            Message::Acted(shown) => self.acted(shown, cx),
            Message::Waits(at) => self.waits(at, cx),
            Message::Wakes(state) => {
                // One that was stopped may still tell something.
                if self.waking.is_some() && self.wake_state != state {
                    self.wake_state = state;
                    if let Some(choices) = self.choices.clone() {
                        self.set_microphone(&choices, voiceprints::voices(cx));
                    }
                    cx.notify();
                }
            }
            Message::Layout(id) => self.layout_changed(id, cx),
            Message::LetGo(on) => {
                self.desk.keys_let_go.store(on, Ordering::Relaxed);
                self.desk.look_again.notify_one();
            }
            Message::Woke(starts) => self.woke(starts, cx),
            Message::Taught(term, text) => {
                cx.emit(Dictated::Taught { term, text });
                cx.notify();
            }
            Message::Command(command) => self.command(command, cx),
            Message::Ask(question) => self.ask(*question, cx),
            Message::Draft(edit) => self.open_draft(*edit, cx),
            Message::Change(instruction) => {
                if let Some(draft) = &self.draft {
                    draft.update(cx, |draft, cx| draft.change(&instruction, cx));
                }
            }
            Message::Spoke(language) => self.offer_language(language, cx),
        }
    }

    fn ask(&mut self, question: Question, cx: &mut Context<Self>) {
        let (desk, runtime) = (self.desk.clone(), self.runtime.handle().clone());
        let answer = cx.new(|cx| Answer::new(desk, &runtime, question, cx));
        cx.defer(move |cx| windows::show_answer(answer, cx));
    }

    /// Opens each of its windows, for the pictures.
    #[cfg(feature = "test-support")]
    pub fn open_windows(&mut self, cx: &mut Context<Self>) {
        let answer = cx.new(|_| {
            Answer::given(
                "O que quer dizer este erro?",
                "O arquivo **não existe** nesse caminho.\n\n- Confira o nome\n- Rode `ls` na pasta",
            )
        });
        cx.defer(move |cx| windows::show_answer(answer, cx));
        let choices = self.choices.clone().expect("dictation is on");
        self.open_draft(
            Edit {
                draft: "Você poderia me mandar o texto até sexta, por favor?".into(),
                instruction: "deixa mais educado".into(),
                field: Some(Arc::new(insertion::field::DictationField {
                    selection: Some("me manda o texto até sexta".into()),
                    ..Default::default()
                })),
                refining: choices.refining_in(None, None),
                writers: choices.writers.clone(),
                exclusions: None,
                return_to: None,
            },
            cx,
        );
        cx.defer(windows::toggle_scratchpad);
        self.offered.clear();
        self.offer_language("en".into(), cx);
        let db = self.desk.db.clone();
        cx.defer(move |cx| windows::pick(db, None, cx));
    }

    #[cfg(feature = "test-support")]
    pub fn windows(cx: &mut App) -> Vec<(&'static str, gpui::AnyWindowHandle)> {
        windows::all(cx)
    }

    fn open_draft(&mut self, edit: Edit, cx: &mut Context<Self>) {
        let (desk, runtime) = (self.desk.clone(), self.runtime.handle().clone());
        let draft = cx.new(|_| Draft::new(desk, runtime, edit));
        cx.subscribe(&draft, |this, over, _: &Over, cx| {
            if this.draft.as_ref() == Some(&over) {
                this.draft = None;
                this.desk.has_draft.store(false, Ordering::Relaxed);
                cx.defer(windows::close_draft);
            }
        })
        .detach();
        self.draft = Some(draft.clone());
        self.desk.has_draft.store(true, Ordering::Relaxed);
        cx.defer(move |cx| windows::show_draft(draft, cx));
    }

    fn show(&self, event: HudEvent, cx: &mut Context<Self>) {
        if self.shows {
            cx.defer(move |cx| hud::send(event, cx));
        }
    }

    fn notice(&self, text: SharedString, cx: &mut Context<Self>) {
        self.show(HudEvent::Notice { text: text.into() }, cx);
    }

    fn shortcut(&mut self, event: ShortcutEvent, cx: &mut Context<Self>) {
        // While nothing records, the shortcuts are only held to keep the key that
        // sends from being pressed. A new dictation keeps it too.
        if self.sending {
            let ends = matches!(
                event,
                ShortcutEvent::Released | ShortcutEvent::ReleasedToSend
            );
            let presses = matches!(event, ShortcutEvent::Pressed { .. });
            if self.status.capture.is_none() && !ends && !presses {
                if event != ShortcutEvent::CancelAsked {
                    self.cancel_send();
                }
                return;
            }
            if presses || event == ShortcutEvent::Cancelled {
                self.cancel_send();
            }
        }
        match event {
            ShortcutEvent::Pressed { source } => {
                let held = self.held.as_ref();
                let at = source as usize;
                let kind = held.and_then(|held| held.kinds.get(at).copied());
                let mode = held.and_then(|held| Some(held.shortcuts.get(at)?.mode));
                self.down = Some(Instant::now());
                self.press(kind.unwrap_or_default(), mode.unwrap_or_default(), true, cx);
            }
            ShortcutEvent::Released => {
                let held = self.down.map(|at| at.elapsed());
                self.release(|request| request.held = held, cx);
            }
            ShortcutEvent::ReleasedToSend => self.release(|request| request.send = true, cx),
            ShortcutEvent::HandsFree => {
                self.down = None;
                self.send(Event::HandsFree, cx);
            }
            ShortcutEvent::CancelAsked => {
                self.notice(tr("Press again to discard this dictation"), cx);
            }
            ShortcutEvent::Discarded => self.send(Event::CancelCapture, cx),
            ShortcutEvent::Cancelled => self.send(Event::CancelLast, cx),
        }
    }

    fn cancel_send(&mut self) {
        self.sending = false;
        self.desk.desktop.cancel_send();
    }

    /// Starts a dictation without a shortcut, or ends the one that records.
    pub fn toggle(&mut self, cx: &mut Context<Self>) {
        self.press(DictationKind::default(), ShortcutMode::Tap, false, cx);
    }

    fn press(
        &mut self,
        kind: DictationKind,
        mode: ShortcutMode,
        by_shortcut: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(choices) = self.choices.clone().filter(|choices| choices.on) else {
            return;
        };
        let hands_free = matches!(mode, ShortcutMode::Tap | ShortcutMode::DoubleTap);
        let press = new_press(kind, hands_free, by_shortcut);
        self.begin(press.clone(), mode, Elsewhere::default(), choices);
        let id = press.id.clone();
        self.send(Event::Press { press }, cx);
        self.forget_unless_begun(&id);
    }

    /// Looks at the app in front before anything else can come there.
    fn begin(
        &mut self,
        press: Press,
        mode: ShortcutMode,
        elsewhere: Elsewhere,
        choices: Arc<DictationChoices>,
    ) {
        let request = Request {
            mode,
            held: None,
            send: false,
        };
        let _runtime = self.runtime.enter();
        let id = press.id.clone();
        let job = Job::new(&self.desk, press, request, elsewhere, choices);
        self.jobs.insert(id, Arc::new(job));
    }

    /// One that ends another, or that is one too many, is no dictation.
    fn forget_unless_begun(&mut self, id: &String) {
        if self.status.capture.as_ref() != Some(id) && !self.status.jobs.contains(id) {
            self.jobs.remove(id);
        }
    }

    fn release(&mut self, change: impl FnOnce(&mut Request), cx: &mut Context<Self>) {
        let capture = self.status.capture.as_ref();
        if let Some(job) = capture.and_then(|id| self.jobs.get(id)) {
            job.change_request(change);
        }
        self.send(Event::Release, cx);
    }

    fn mute(&mut self, muted: bool, cx: &mut Context<Self>) {
        if self.status.capture.is_none() {
            return;
        }
        self.desk.recorder.set_muted(muted);
        if !muted {
            self.muted = Task::ready(());
            self.notice("".into(), cx);
            return;
        }
        self.muted = cx.spawn(async move |this, cx| {
            loop {
                let shown = this.update(cx, |this, cx| this.notice(tr("Microphone muted"), cx));
                if shown.is_err() {
                    return;
                }
                cx.background_executor().timer(NOTICE_AGAIN).await;
            }
        });
    }

    fn heard(&mut self, id: &str, update: RecordingUpdate, cx: &mut Context<Self>) {
        let Some(job) = self.jobs.get(id).cloned() else {
            return;
        };
        if let RecordingUpdate::Ended = update {
            let cue = if job.was_stopped() {
                DictationCue::Stop
            } else if job.abort.is_cancelled() {
                DictationCue::Cancel
            } else {
                return;
            };
            let desk = self.desk.clone();
            self.runtime.spawn(async move {
                if let Some(at) = desk.play(&job.choices, cue).await
                    && cue == DictationCue::Stop
                {
                    desk.tell(Message::Stopped(at));
                }
            });
            return;
        }
        if self.live.as_ref().is_none_or(|live| live.press.id != id) || job.abort.is_cancelled() {
            return;
        }
        if let (Some(live), RecordingUpdate::Transcript { text, partial }) = (&job.live, &update) {
            live.type_words(text, partial);
        }
        let end = |phrase| Event::EndHeard {
            capture: id.to_owned(),
            phrase,
        };
        match update {
            RecordingUpdate::Transcript { text, partial } if job.choices.shows_live_words => {
                let tentative = if text.is_empty() || partial.is_empty() {
                    partial
                } else {
                    format!(" {partial}")
                };
                self.show(
                    HudEvent::Preview {
                        stable: text,
                        tentative,
                    },
                    cx,
                );
            }
            RecordingUpdate::Interrupted => self.send(Event::Release, cx),
            RecordingUpdate::StopPhrase => self.send(end(job.choices.stop_phrase.clone()), cx),
            RecordingUpdate::Silence => self.send(end(None), cx),
            RecordingUpdate::EndingSoon { seconds_left } => {
                let minutes = (seconds_left + 30) / 60;
                let text = tr("Recording stops in {minutes} min");
                let text = fill(text, "minutes", &minutes.max(1).to_string());
                self.notice(text, cx);
            }
            RecordingUpdate::TimeLimit => {
                cx.emit(Dictated::Say(tr(
                    "This dictation reached the time limit and was stopped.",
                )));
                self.send(Event::Release, cx);
            }
            _ => {}
        }
    }

    fn send(&mut self, event: Event, cx: &mut Context<Self>) {
        let effects = self.core.dispatch(self.executor, vec![event]);
        for effect in effects.unwrap_or_default() {
            self.carry_out(effect, cx);
        }
    }

    /// Does a step of a dictation. It always answers, whatever happens.
    fn step<F>(&self, job: &str, work: impl FnOnce(Arc<Desk>, Arc<Job>) -> F)
    where
        F: Future<Output = Result<Event, Trouble>> + Send + 'static,
    {
        let id = job.to_owned();
        let Some(job) = self.jobs.get(job).cloned() else {
            let message = tr("Voice recording is not active.").into();
            self.desk.tell(Message::Core(Event::StepFailed {
                job: id,
                failure: StepFailure::Error { message },
            }));
            return;
        };
        let desk = self.desk.clone();
        let work = self.runtime.spawn(work(desk.clone(), job.clone()));
        self.runtime.spawn(async move {
            let done = work
                .await
                .unwrap_or_else(|error| Err(anyhow::Error::from(error).into()));
            desk.tell(Message::Core(done.unwrap_or_else(|trouble| {
                Event::StepFailed {
                    job: id,
                    failure: job.failure(trouble),
                }
            })));
        });
    }

    /// Does what only has to end, and says `then`.
    fn after(&self, work: impl Future<Output = anyhow::Result<()>> + Send + 'static, then: Event) {
        let desk = self.desk.clone();
        let work = self.runtime.spawn(work);
        self.runtime.spawn(async move {
            match work.await {
                Ok(Ok(())) => {}
                Ok(Err(error)) => tracing::error!(%error, "a dictation was not cleaned up"),
                Err(error) => tracing::error!(%error, "a dictation was not cleaned up"),
            }
            desk.tell(Message::Core(then));
        });
    }

    fn carry_out(&mut self, effect: Effect, cx: &mut Context<Self>) {
        match effect {
            Effect::Status { status } => self.set_status(status, cx),
            Effect::Start { press } => self.start(press.id, cx),
            Effect::AbortStart { capture } | Effect::AbortJob { job: capture } => {
                if let Some(job) = self.jobs.get(&capture) {
                    job.abort.cancel();
                }
            }
            Effect::CancelRecording { capture } => {
                self.live = None;
                let then = Event::CaptureCancelled {
                    capture: capture.clone(),
                };
                if let Some(job) = self.jobs.get(&capture).cloned() {
                    job.abort.cancel();
                    let desk = self.desk.clone();
                    self.after(
                        async move {
                            job.stop_typing().await;
                            job.cancel_recording(&desk).await
                        },
                        then,
                    );
                } else {
                    self.desk.tell(Message::Core(then));
                }
                self.pause_insertions(cx);
            }
            Effect::Stop { job, phrase } => {
                self.live = None;
                self.stopped_at = None;
                if let Some(job) = self.jobs.get(&job) {
                    job.stopped(phrase);
                }
                self.step(&job.clone(), |desk, it| async move {
                    let recording = it.finish_recording(&desk).await?;
                    Ok(Event::Recorded { job, recording })
                });
                self.pause_insertions(cx);
            }
            Effect::CaptureDropped { capture } => self.prints.dropped(&capture),
            Effect::Answer { changed, .. } => self.changed = changed,
            Effect::TooManyPending => cx.emit(Dictated::Failed(tr(
                "Too many dictations are waiting to be transcribed. Try again when one finishes.",
            ))),
            Effect::ReportError { message, .. } => cx.emit(Dictated::Failed(message.into())),
            Effect::Processing { cancellable } => {
                self.keyboard.hold(Hold::Processing(cancellable));
            }
            Effect::Transcribe { job, recording } => {
                self.step(&job.clone(), |desk, it| async move {
                    let since = Instant::now();
                    let transcript = it.transcribe(&desk, &recording).await?;
                    Ok(Event::Transcribed {
                        job,
                        transcript,
                        ms: Some(milliseconds(since)),
                    })
                });
            }
            Effect::Refine { job, text, raw } => {
                self.step(&job.clone(), move |desk, it| async move {
                    let since = Instant::now();
                    let (text, edit) = if raw {
                        (it.as_heard(&text), false)
                    } else {
                        it.refine(&desk, &text).await?
                    };
                    Ok(Event::Refined {
                        job,
                        text,
                        edit,
                        ms: (!raw).then(|| milliseconds(since)),
                    })
                });
            }
            Effect::Insert { job, text, edit } => {
                self.label = None;
                self.step(&job.clone(), move |desk, it| async move {
                    let (typed, label) = it.insert(&desk, text.clone(), edit).await?;
                    if let Some(label) = label {
                        desk.tell(Message::WentTo(label));
                    }
                    Ok(Event::Inserted {
                        job,
                        text: (typed != text).then_some(typed),
                    })
                });
            }
            Effect::Finish { dictation } => self.finish(dictation, cx),
            Effect::Discard { job, file_path } => {
                let desk = self.desk.clone();
                self.after(
                    async move { Ok(desk.recorder.discard(file_path)?) },
                    Event::Discarded { job },
                );
            }
        }
    }

    fn start(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(job) = self.jobs.get(&id).cloned() else {
            return;
        };
        self.live = Some(job.clone());
        self.pause_insertions(cx);
        let desk = self.desk.clone();
        let work = self.runtime.spawn({
            let (desk, job) = (desk.clone(), job.clone());
            async move { job.start(&desk).await }
        });
        self.runtime.spawn(async move {
            let done = work
                .await
                .unwrap_or_else(|error| Err(anyhow::Error::from(error).into()));
            desk.tell(Message::Core(match done {
                Ok(()) => Event::Started { capture: id },
                Err(trouble) => Event::StartFailed {
                    capture: id,
                    message: trouble.text().into(),
                },
            }));
        });
    }

    /// What is typed while another dictation takes note of what is copied would
    /// count as copied, and would come between the words that are typed live.
    fn pause_insertions(&mut self, cx: &mut Context<Self>) {
        let alone = |job: &Arc<Job>| job.watches_copies || job.live.is_some();
        let paused = self.live.as_ref().is_some_and(alone);
        self.send(Event::InsertionsPaused { paused }, cx);
    }

    fn finish(&mut self, done: core::FinishedDictation, cx: &mut Context<Self>) {
        let id = done.id.clone();
        let state = self.control_state();
        self.prints.finished(&done, state);
        let Some(job) = self.jobs.get(&id).cloned() else {
            self.desk.tell(Message::Core(Event::Finished {
                job: id,
                claimed_audio: false,
            }));
            return;
        };
        self.hint = None;
        if self.status.capture.is_none() && job.was_only_tapped(&done) {
            self.hint = Some(tr("Hold the shortcut while you speak"));
            let (db, shown) = (self.desk.db.clone(), job.choices.hold_hints + 1.);
            self.runtime.spawn(async move {
                store::set_setting(&db, "dictation_hold_hints_shown", shown.into()).await
            });
        }
        let cue = if done.cancelled {
            Some(DictationCue::Cancel)
        } else if done.inserted && !job.elsewhere.prints {
            // The microphone of the next one would hear it.
            let late = self
                .stopped_at
                .is_some_and(|at| at.elapsed() >= DONE_AFTER_STOP);
            (late && self.status.capture.is_none()).then_some(DictationCue::Done)
        } else {
            done.error.is_some().then_some(DictationCue::Error)
        };
        if done.inserted && !job.elsewhere.prints {
            self.last.text = done.final_text.clone();
            self.learn(&job, &done.final_text);
            let heard = &done.raw_text;
            if job.choices.tells_changes
                && job.was_typed()
                && let Some(text) = changes::told(heard, &done.final_text)
            {
                windows::tell(tr("What cleanup changed"), text, cx);
            }
        }
        if done.error.is_none() && !done.cancelled && !done.final_text.is_empty() {
            let (db, job, text) = (self.desk.db.clone(), job.clone(), done.final_text.clone());
            self.runtime.spawn(async move {
                if !job.failed_edit() {
                    let app = job.app_name().await;
                    run_hook(db, HookTrigger::AfterDictation, app, Some(text)).await;
                }
            });
        }
        let desk = self.desk.clone();
        self.runtime.spawn(async move {
            job.stop_typing().await;
            if let Some(cue) = cue {
                let (desk, choices) = (desk.clone(), job.choices.clone());
                tokio::spawn(async move { desk.play(&choices, cue).await });
            }
            let record = {
                let desk = desk.clone();
                tokio::spawn(async move { job.record(&desk, done).await })
            };
            let kept = record.await.map_err(anyhow::Error::from).flatten();
            let claimed_audio = kept.unwrap_or_else(|error| {
                tracing::error!(%error, "a dictation is not in the history");
                desk.tell(Message::Say(tr(
                    "Could not save this dictation to your history.",
                )));
                false
            });
            desk.tell(Message::Core(Event::Finished {
                job: id,
                claimed_audio,
            }));
        });
    }

    /// Counts the terms that it used, and looks later at how it is corrected.
    fn learn(&mut self, job: &Arc<Job>, text: &str) {
        if !job.choices.learns {
            return;
        }
        let (desk, job, text) = (self.desk.clone(), job.clone(), text.to_owned());
        self.runtime.spawn({
            let (db, text) = (desk.db.clone(), text.clone());
            async move {
                if let Err(error) = store::learn_used_terms(&db, &text).await {
                    tracing::warn!(%error, "the terms of a dictation were not counted");
                }
            }
        });
        // The next one may go in the same field.
        if job.was_typed() {
            let watch = self.runtime.spawn(watch_correction(desk, job, text));
            if let Some(before) = self.correction.replace(watch.abort_handle()) {
                before.abort();
            }
        }
    }

    fn set_status(&mut self, next: DictationStatus, cx: &mut Context<Self>) {
        let before = std::mem::replace(&mut self.status, next.clone());
        let records = next.capture.is_some();
        if before.phase == DictationPhase::Starting
            && !records
            && next.outcome == DictationOutcome::Failed
            && let Some(choices) = self.choices.clone()
        {
            let desk = self.desk.clone();
            self.runtime
                .spawn(async move { desk.play(&choices, DictationCue::Error).await });
        }
        if next.phase != before.phase {
            match next.phase {
                DictationPhase::Transcribing => self.show(HudEvent::Processing, cx),
                DictationPhase::Idle => {
                    let last = self.last_look(&next);
                    self.show(last, cx);
                    self.shows = false;
                }
                DictationPhase::Starting | DictationPhase::Recording => {}
            }
        }
        if records != before.capture.is_some() {
            self.muted = Task::ready(());
            let leaves_meeting = self
                .choices
                .as_ref()
                .is_some_and(|choices| choices.leave_out_of_meetings);
            anlg_listener_core::actors::set_mic_excluded_for_dictation(records && leaves_meeting);
            self.keyboard
                .hold(Hold::Active(records || self.sending, next.by_shortcut));
        }
        self.jobs
            .retain(|id, _| next.capture.as_ref() == Some(id) || next.jobs.contains(id));
        self.stop_waiting(cx);
        cx.notify();
    }

    /// How the indicator ends.
    fn last_look(&mut self, status: &DictationStatus) -> HudEvent {
        let (hint, label) = (self.hint.take(), self.label.take());
        match status.outcome {
            DictationOutcome::Cancelled => match hint {
                Some(text) => HudEvent::Hint { text: text.into() },
                None => HudEvent::Cancelled,
            },
            DictationOutcome::Completed => match label {
                Some(label) => HudEvent::Copied {
                    label: label.into(),
                },
                None => HudEvent::Completed,
            },
            DictationOutcome::Failed => HudEvent::Failed {
                reason: status.failure.as_ref().map(|failure| {
                    let own = self.jobs.get(&failure.id).and_then(|job| job.why());
                    own.unwrap_or_else(|| match failure.step {
                        DictationStep::Start => tr("Couldn't start recording"),
                        DictationStep::Transcribe => tr("Couldn't transcribe"),
                        DictationStep::Refine => tr("Couldn't process the text"),
                        DictationStep::Insert => tr("Couldn't type the text"),
                    })
                    .into()
                }),
            },
        }
    }
}

fn new_press(kind: DictationKind, hands_free: bool, by_shortcut: bool) -> Press {
    Press {
        id: uuid::Uuid::new_v4().to_string(),
        created_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        kind,
        hands_free,
        by_shortcut,
    }
}

fn milliseconds(since: Instant) -> u32 {
    since.elapsed().as_millis().min(u32::MAX.into()) as u32
}

fn set_sounds(rules: &SoundRules) {
    anlg_dictation_sounds::set_output(rules.output.clone());
    for (name, cue) in [
        ("start", DictationCue::Start),
        ("stop", DictationCue::Stop),
        ("done", DictationCue::Done),
        ("error", DictationCue::Error),
        ("cancel", DictationCue::Cancel),
    ] {
        let file = rules.own.get(name).map(Path::new);
        if let Err(error) = anlg_dictation_sounds::set_custom_sound(cue, file) {
            tracing::warn!(error, name, "a sound of dictation can't be played");
        }
    }
}
