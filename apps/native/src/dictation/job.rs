use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant, SystemTime},
};

use anlg_audio::AudioProvider;
use anlg_db_core::Db;
use anlg_dictation_core::{
    ExtraContext, StopPhrase, assistant_question, credits::drop_ghost_text, modes::ModeRule,
    voice_command::parse_voice_command,
};
use anlg_dictation_engine::{
    environment::RecordingEnvironment,
    hud::HudEvent,
    insertion::{
        InsertMode, SendAfterInsert,
        field::{DictationField, FieldRequest},
    },
    language::dictation_language,
    microphone,
    preview::{PreviewConfig, RecordingUpdate, Updates},
    recorder::{Feedback, Meter, Recorder},
    return_to_app::ReturnTarget,
    speech::Speech,
    target_app::TargetApp,
};
use anlg_dictation_runtime::{
    DictationEvent, DictationKind, DictationRecording, DictationTarget, DictationTranscript,
    FinishedDictation, Press, StepFailure,
};
use anlg_dictation_sounds::{DictationCue, SoundSet};
use anlg_global_shortcuts::ShortcutMode;
use anlg_hooks::user::{HookContext, HookTrigger};
use futures::{
    FutureExt as _,
    channel::mpsc::UnboundedSender,
    future::{BoxFuture, Shared},
};
use gpui::SharedString;
use owhisper_interface::ListenParams;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

use super::{
    Message, Trouble,
    answer::Question,
    audio_model,
    desktop::{Desktop, Insertion},
    draft::Edit,
    live::LiveTyper,
    refine::{self, Moment},
    scripts,
};
use crate::{
    i18n::{fill, language_code, tr},
    models::{For, Here, Warm},
    store::{self, Destination, DictationChoices, MicrophoneRules, Mode, Refining},
    transcriber,
};

/// How long the start sound plays. Quieting the other sounds waits for it.
const START_SOUND: Duration = Duration::from_millis(350);
/// How long the key that sends waits after the phrase that asks for it, so that
/// the person can still keep it from being pressed.
const SEND_WAIT: Duration = Duration::from_secs(2);
/// A cancelled dictation that is shorter is not kept.
const SHORTEST_KEPT: u64 = 1_000;
const MOST_SCREEN_TERMS: usize = 24;
const RECENT: chrono::Duration = chrono::Duration::minutes(5);
const MOST_RECENT: usize = 5;
/// When it is read what the person kept of a dictation.
const KEPT_AFTER: Duration = Duration::from_secs(20);
const COPIES_EVERY: Duration = Duration::from_millis(400);
const MOST_COPIES: usize = 10;
const LONGEST_COPY: usize = 5_000;
/// Stands for the apps and websites that are kept out of the context.
const LEFT_OUT: &str = "excluded";

/// A thing that is found out while the person speaks, for whoever needs it.
type Later<T> = Shared<BoxFuture<'static, Option<T>>>;

fn later<T: Clone + Send + Sync + 'static>(
    work: impl Future<Output = Option<T>> + Send + 'static,
) -> Later<T> {
    let work = tokio::spawn(work);
    async move { work.await.ok().flatten() }.boxed().shared()
}

/// How the person asked for a dictation.
#[derive(Clone, Copy, Debug)]
pub struct Request {
    pub mode: ShortcutMode,
    /// How long its shortcut was down, unless a double tap locked it.
    pub held: Option<Duration>,
    /// The key that sends was pressed with the shortcut that ended it.
    pub send: bool,
}

/// What another program asked for with the dictation it began.
#[derive(Clone, Debug, Default)]
pub struct Elsewhere {
    /// It gets the text, which then goes into no app.
    pub prints: bool,
    /// For this dictation only.
    pub microphone: Option<String>,
}

/// What every dictation works with.
pub struct Desk {
    pub recorder: Recorder,
    /// The recorder's name for this app.
    pub owner: String,
    pub audio: Arc<dyn AudioProvider>,
    pub desktop: Arc<dyn Desktop>,
    pub meter: Meter,
    pub db: Arc<Db>,
    pub folder: PathBuf,
    pub messages: UnboundedSender<Message>,
    pub here: Here,
    /// A meeting is being recorded.
    pub meeting: AtomicBool,
    /// The shortcuts are paused, or one is being recorded.
    pub keys_let_go: AtomicBool,
    /// What keeps the phrase from being listened to may have changed.
    pub look_again: Notify,
    /// A chosen microphone that heard nothing, passed over until another one is
    /// chosen.
    pub silent_microphone: Mutex<Option<String>>,
    /// The term of the Dictionary that the next dictation says.
    pub teaching: Mutex<Option<String>>,
    /// An edit by voice waits in its window.
    pub has_draft: AtomicBool,
    /// The person talks with the chat.
    pub conversing: AtomicBool,
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Desk {
    pub fn tell(&self, message: Message) {
        let _ = self.messages.unbounded_send(message);
    }

    fn show(&self, event: HudEvent) {
        self.tell(Message::Show(event));
    }

    /// Plays a sound and says when it started. Never during a meeting, which
    /// would record it.
    pub async fn play(&self, choices: &DictationChoices, cue: DictationCue) -> Option<Instant> {
        if !choices.sounds.on || self.meeting.load(Ordering::Relaxed) {
            return None;
        }
        let set = serde_json::from_value(choices.sounds.set.as_str().into())
            .unwrap_or(SoundSet::Librelog);
        let plays = self.desktop.play(set, cue, choices.sounds.volume);
        plays.await.then(Instant::now)
    }

    /// The microphone that comes first of the connected ones, or nothing for the
    /// one of the system.
    pub async fn microphone(&self, rules: &MicrophoneRules) -> Option<String> {
        let rules = rules.clone();
        let audio = self.audio.clone();
        let silent = lock(&self.silent_microphone).clone();
        let found = tokio::task::spawn_blocking(move || {
            let connected = if rules.order.is_empty() {
                Vec::new()
            } else {
                audio.list_mic_devices()
            };
            let chosen = rules
                .order
                .into_iter()
                .find(|name| connected.contains(name))
                .or(rules.chosen)
                .filter(|name| silent.as_ref() != Some(name));
            microphone::choose(audio.as_ref(), chosen, rules.avoid_bluetooth).device
        });
        found.await.ok().flatten()
    }
}

#[derive(Default)]
struct Progress {
    /// What ended it by voice, to be left out of its text.
    ending: Option<StopPhrase>,
    /// It ended with the phrase that sends it.
    sends: bool,
    stopped: bool,
    /// The detector is sure that someone spoke.
    surely_spoken: bool,
    copied: Vec<String>,
    /// A model wrote its text from the recording, which needs no cleaning up.
    written: bool,
    /// The model that wrote it live.
    live: Option<(String, String, Option<String>)>,
    /// What was done instead of typing it, for the indicator.
    instead: Option<SharedString>,
    /// The text went somewhere else than an app.
    kept_apart: bool,
    /// What was said to change the selection.
    instruction: String,
    /// What was said was an instruction that could not be followed.
    failed_edit: bool,
    why: Option<SharedString>,
}

/// One dictation, from the press of the shortcut to its text.
pub struct Job {
    pub press: Press,
    pub choices: Arc<DictationChoices>,
    pub abort: CancellationToken,
    request: Mutex<Request>,
    pub elsewhere: Elsewhere,
    progress: Mutex<Progress>,
    began: SystemTime,
    /// It goes into an app, and not to a file, a note or the clipboard.
    typed: bool,
    pub watches_copies: bool,
    pub live: Option<LiveTyper>,
    app: Later<TargetApp>,
    mode: Later<Mode>,
    refining: Later<Refining>,
    field: Later<Arc<DictationField>>,
    extra: Later<ExtraContext>,
    return_to: Later<ReturnTarget>,
    /// Keeps the model loaded while the person talks.
    _warm: Option<Warm>,
}

impl Job {
    /// Looks at what is in front as the shortcut is pressed. Has to be called in
    /// the runtime of dictation.
    pub fn new(
        desk: &Arc<Desk>,
        press: Press,
        request: Request,
        elsewhere: Elsewhere,
        choices: Arc<DictationChoices>,
    ) -> Self {
        let desktop = &desk.desktop;
        let memo = press.kind == DictationKind::Memo;
        let prints = elsewhere.prints;
        let typed = !memo && !prints && choices.destination == Destination::App;

        let app = later({
            let (desk, capture) = (desk.clone(), press.id.clone());
            async move {
                let app = desk.desktop.app_in_front().await;
                desk.tell(Message::Core(DictationEvent::Targeted {
                    capture,
                    app: app.clone().map(|app| DictationTarget {
                        name: app.name,
                        id: app.id,
                    }),
                }));
                app
            }
        });
        let return_to = later({
            let place = (typed && choices.return_to_app).then(|| desktop.place_in_front());
            async move { place?.await }
        });
        let mode = later({
            let rules = choices.rules_of_modes();
            let found = (!rules.is_empty()).then(|| desktop.mode(rules));
            let choices = choices.clone();
            async move {
                let id = found?.await?;
                choices.modes.iter().find(|mode| mode.id == id).cloned()
            }
        });
        let refining = later({
            let (app, mode, choices) = (app.clone(), mode.clone(), choices.clone());
            let kind = press.kind;
            async move {
                let (app, mode) = (app.await, mode.await);
                let mut refining = choices.refining_in(mode.as_ref(), app.as_ref());
                refining.cleanup |= kind == DictationKind::Cleanup;
                refining.voice_edit &= kind != DictationKind::Memo && !prints;
                Some(refining)
            }
        });
        let field = later({
            let (own, more) = (&choices.refining, choices.more);
            let context = own.context || choices.reads_screen_terms;
            let reads = !memo && (own.voice_edit || context || more.selection || choices.learns);
            let read = reads.then(|| {
                desktop.read_field(FieldRequest {
                    operation_id: press.id.clone(),
                    context,
                    selection: own.voice_edit,
                    exclusions: choices.exclusions.clone(),
                    selected_text: more.selection,
                    ocr: choices.reads_pictures,
                    languages: choices.screen_languages.clone(),
                })
            });
            async move { Some(Arc::new(read?.await)) }
        });
        let extra = later({
            let (desk, choices) = (desk.clone(), choices.clone());
            let (refining, field) = (refining.clone(), field.clone());
            let used = !memo && !prints && press.kind != DictationKind::Raw;
            async move {
                let refining = refining.await?;
                if !used || !(refining.cleanup || refining.voice_edit) {
                    return None;
                }
                let selection = field.await.and_then(|field| field.selected_text.clone());
                let (clipboard, recent) = more_context(&desk, &choices).await;
                let some = clipboard.is_some() || selection.is_some() || !recent.is_empty();
                some.then_some(ExtraContext {
                    clipboard,
                    selection,
                    recent,
                })
            }
        });
        let speech = choices.speech.as_ref().ok();
        let warm = speech
            .and_then(|speech| speech.model.local.clone())
            .map(|local| {
                let find = std::future::ready(Some(local));
                desk.here.warm_speech(For::Dictation, find)
            });
        let cleanup = choices.writers.cleanup.as_ref();
        if let Some(model) = cleanup.and_then(|model| model.local)
            && (choices.refining.cleanup || !choices.translate_to.is_empty())
            && press.kind != DictationKind::Raw
            && !prints
        {
            desk.here.warm_text(model);
        }
        Self {
            _warm: warm,
            abort: CancellationToken::new(),
            request: Mutex::new(request),
            elsewhere,
            progress: Mutex::default(),
            began: SystemTime::now(),
            typed,
            watches_copies: choices.add_copied && !memo && !prints,
            live: (typed && choices.types_live)
                .then(|| LiveTyper::new(press.id.clone(), desktop.clone())),
            press,
            choices,
            app,
            mode,
            refining,
            field,
            extra,
            return_to,
        }
    }

    pub fn request(&self) -> Request {
        *lock(&self.request)
    }

    pub fn change_request(&self, change: impl FnOnce(&mut Request)) {
        change(&mut lock(&self.request));
    }

    /// It is a dictation now, and no more a recording that goes on.
    pub fn stopped(&self, phrase: Option<StopPhrase>) {
        let mut progress = lock(&self.progress);
        progress.stopped = true;
        progress.ending = phrase;
    }

    pub fn was_stopped(&self) -> bool {
        lock(&self.progress).stopped
    }

    pub async fn app_name(&self) -> Option<String> {
        Some(self.app.clone().await?.name)
    }

    /// It was typed in an app.
    pub fn was_typed(&self) -> bool {
        let progress = lock(&self.progress);
        self.typed && !progress.kept_apart && !progress.failed_edit
    }

    pub fn failed_edit(&self) -> bool {
        lock(&self.progress).failed_edit
    }

    /// A few words on what went wrong, for the indicator.
    pub fn why(&self) -> Option<SharedString> {
        lock(&self.progress).why.clone()
    }

    /// Opens the microphone.
    pub async fn start(self: &Arc<Self>, desk: &Arc<Desk>) -> Result<(), Trouble> {
        let choices = &self.choices;
        tokio::spawn({
            let (job, db) = (self.clone(), desk.db.clone());
            async move {
                let app = job.app_name().await;
                run_hook(db, HookTrigger::BeforeDictation, app, None).await;
            }
        });
        let started = {
            let (desk, choices) = (desk.clone(), choices.clone());
            tokio::spawn(async move { desk.play(&choices, DictationCue::Start).await })
        };
        if self.typed {
            self.unless_stopped(desk.desktop.can_insert())
                .await?
                .map_err(Trouble::from_engine)?;
        }
        let own_model = !choices.modes.iter().all(|mode| mode.preset_id.is_empty())
            && self
                .unless_stopped(self.mode.clone())
                .await?
                .is_some_and(|mode| !mode.preset_id.is_empty());
        let started = self
            .unless_stopped(started)
            .await?
            .ok()
            .flatten()
            .map(|at| SystemTime::now() - at.elapsed());
        let environment = (!desk.meeting.load(Ordering::Relaxed)).then(|| RecordingEnvironment {
            config: choices.other_sound,
            delay_ms: started.map_or(0, |at| {
                let left = START_SOUND.saturating_sub(at.elapsed().unwrap_or_default());
                left.as_millis() as u32
            }),
        });
        let microphone = match &self.elsewhere.microphone {
            Some(name) => Some(name.clone()),
            None => {
                self.unless_stopped(desk.microphone(&choices.microphone))
                    .await?
            }
        };
        desk.show(choices.hud.clone());
        let preview = self.preview(own_model);
        desk.recorder
            .start_with_feedback(
                desk.audio.clone(),
                microphone.clone(),
                desk.owner.clone(),
                Feedback {
                    preview,
                    updates: Some(self.updates(desk, microphone)),
                    meter: Some(desk.meter.clone()),
                    environment,
                    pressed_at: Some(self.began),
                    start_cue: started.map(|at| (at, at + START_SOUND)),
                    silence_stop: choices.silence,
                    ..Default::default()
                },
            )
            .map_err(|error| Trouble::from_engine(error.to_string()))?;
        if self.watches_copies {
            tokio::spawn(watch_copies(self.clone(), desk.desktop.clone()));
        }
        Ok(())
    }

    async fn unless_stopped<T>(&self, work: impl Future<Output = T>) -> Result<T, Trouble> {
        tokio::select! {
            biased;
            _ = self.abort.cancelled() => Err(Trouble::Stopped),
            done = work => Ok(done),
        }
    }

    /// The model that writes it while it is said.
    fn preview(&self, own_model: bool) -> Option<PreviewConfig> {
        let choices = &self.choices;
        let live = choices.live.as_ref().filter(|_| !own_model)?;
        let speech = choices.speech.as_ref().ok()?;
        let languages = &live.model.languages;
        // One that leaves languages out only shows what it hears.
        if !live.main_language_only {
            let codes: Vec<_> = languages.iter().map(|it| it.bcp47_code()).collect();
            lock(&self.progress).live = Some((
                live.provider.clone(),
                live.model.model.clone(),
                (!codes.is_empty()).then(|| codes.join(",")),
            ));
        }
        Some(PreviewConfig {
            provider: live.provider.clone(),
            base_url: live.model.address.clone(),
            api_key: live.model.key.clone(),
            params: ListenParams {
                model: Some(live.model.model.clone()),
                channels: 1,
                sample_rate: 16_000,
                languages: languages.clone(),
                keywords: speech.keywords.clone(),
                keyword_boost: speech.keyword_boost,
                num_speakers: Some(1),
                ..Default::default()
            },
            stop_phrase: (self.request().mode != ShortcutMode::Hold)
                .then(|| choices.stop_phrase.clone())
                .flatten(),
            faster: choices.live_words_faster,
        })
    }

    fn updates(self: &Arc<Self>, desk: &Arc<Desk>, microphone: Option<String>) -> Updates {
        let (job, desk) = (self.clone(), desk.clone());
        Arc::new(move |update| {
            if let RecordingUpdate::MicrophoneSilent = update {
                job.heard_nothing(&desk, microphone.as_deref());
            } else {
                desk.tell(Message::Heard(job.press.id.clone(), update));
            }
            !job.abort.is_cancelled()
        })
    }

    fn heard_nothing(&self, desk: &Desk, microphone: Option<&str>) {
        let rules = &self.choices.microphone;
        let chosen = microphone.filter(|name| {
            rules.chosen.as_deref() == Some(name) || rules.order.iter().any(|it| it == name)
        });
        let text = if let Some(name) = chosen {
            *lock(&desk.silent_microphone) = Some(name.to_owned());
            fill(
                tr(
                    "{microphone} seems muted. Your next dictations use the system default microphone.",
                ),
                "microphone",
                name,
            )
        } else {
            tr("Your microphone seems muted. Check its mute switch or input volume.")
        };
        desk.show(HudEvent::Notice { text: text.into() });
    }

    /// Ends its recording.
    pub async fn finish_recording(&self, desk: &Desk) -> Result<DictationRecording, Trouble> {
        let recorded = desk
            .recorder
            .stop(&desk.owner)
            .await
            .map_err(|error| Trouble::from_engine(error.to_string()))?;
        if recorded.interrupted {
            desk.tell(Message::Say(tr(
                "The microphone stopped. Transcribing what was recorded.",
            )));
        }
        let spoken = recorded.speech == Speech::Detected;
        let live = {
            let mut progress = lock(&self.progress);
            progress.surely_spoken = spoken;
            progress.live.clone()
        };
        // It only heard the terms that were known as it began.
        let transcript = match (recorded.transcript, live) {
            (Some(text), Some((provider, model, language)))
                if self.screen_terms().await.is_empty() =>
            {
                Some(DictationTranscript {
                    text: drop_ghost_text(&text, spoken),
                    provider: Some(provider),
                    model: Some(model),
                    language,
                })
            }
            _ => None,
        };
        Ok(DictationRecording {
            file_path: recorded.file_path,
            duration_ms: recorded.duration_ms.min(u32::MAX.into()) as u32,
            transcript,
            silent: recorded.speech == Speech::None,
        })
    }

    async fn screen_terms(&self) -> Vec<String> {
        if !self.choices.reads_screen_terms {
            return Vec::new();
        }
        let field = self.field.clone().await;
        let mut terms = field
            .and_then(|field| Some(field.context.as_ref()?.terms.clone()))
            .unwrap_or_default();
        terms.truncate(MOST_SCREEN_TERMS);
        terms
    }

    /// Lets go of the microphone, keeping what was said when the person wants to.
    pub async fn cancel_recording(&self, desk: &Desk) -> anyhow::Result<()> {
        let keep = self.choices.keep_cancelled;
        let Some(kept) = desk.recorder.cancel_keeping(&desk.owner, keep).await? else {
            return Ok(());
        };
        let long = kept.duration_ms >= SHORTEST_KEPT;
        let taken = long
            && self
                .record_cancelled(desk, &kept.file_path, kept.duration_ms)
                .await;
        if !taken {
            desk.recorder.discard(kept.file_path)?;
        }
        Ok(())
    }

    async fn record_cancelled(&self, desk: &Desk, audio: &str, length: u64) -> bool {
        let entry = store::FinishedDictation {
            id: self.press.id.clone(),
            created_at: self.press.created_at.clone(),
            duration_ms: length,
            app: self.app.clone().await,
            provider: None,
            model: None,
            language: None,
            raw_text: String::new(),
            final_text: String::new(),
            inserted: false,
            audio: Some(audio.into()),
            raw: false,
            cancelled: true,
            transcribe_ms: None,
            refine_ms: None,
        };
        store::record_dictation(&desk.db, &desk.folder, entry)
            .await
            .unwrap_or_else(|error| {
                tracing::error!(%error, "a cancelled dictation was not kept");
                false
            })
    }

    pub async fn transcribe(
        &self,
        desk: &Desk,
        recording: &DictationRecording,
    ) -> Result<DictationTranscript, Trouble> {
        let own = match self.mode.clone().await {
            Some(mode) => self.choices.speech_of(&mode).await,
            None => None,
        };
        if own.is_none()
            && let Some(written) = self.write_at_once(recording).await?
        {
            return Ok(written);
        }
        let mut speech = match own {
            Some(speech) => speech.map_err(Arc::new),
            None => self.choices.speech.clone(),
        }
        .map_err(|error| Trouble::Said(transcriber::setup_text(&error)))?;
        let terms = self.screen_terms().await;
        if !terms.is_empty() {
            speech.keywords = anlg_dictation_core::rank_terms(&self.choices.heard_with(terms));
        }
        // Shorter to send, and without a long silence for the model to fill in.
        let shorter = desk
            .recorder
            .skip_long_pauses(&recording.file_path)
            .inspect_err(|error| tracing::warn!(%error, "the pauses of a dictation stay"))
            .ok()
            .flatten();
        let path = shorter.as_deref().unwrap_or(&recording.file_path);
        let say = |text| desk.tell(Message::Say(text));
        let heard = tokio::select! {
            biased;
            _ = self.abort.cancelled() => Err(Trouble::Stopped),
            heard = transcriber::hear_dictation(&desk.here, &self.press.id, path, &speech, say) => {
                heard.map_err(|text| text.map_or(Trouble::NothingHeard, Trouble::Said))
            }
        };
        if let Some(shorter) = shorter
            && let Err(error) = desk.recorder.discard(shorter)
        {
            tracing::warn!(%error, "a temporary recording stays");
        }
        let (model, text) = heard?;
        self.tell_language(desk, &text);
        let codes: Vec<_> = model.languages.iter().map(|it| it.bcp47_code()).collect();
        Ok(DictationTranscript {
            text: drop_ghost_text(&text, lock(&self.progress).surely_spoken),
            provider: Some(model.provider.to_string()),
            model: Some(model.model),
            language: (!codes.is_empty()).then(|| codes.join(",")),
        })
    }

    /// What an audio model makes of the recording, when one was chosen. The usual
    /// way takes over when it fails.
    async fn write_at_once(
        &self,
        recording: &DictationRecording,
    ) -> Result<Option<DictationTranscript>, Trouble> {
        let choices = &self.choices;
        let spoken = matches!(
            self.press.kind,
            DictationKind::Dictation | DictationKind::Cleanup
        );
        let Some(writer) = choices.writers.audio.as_ref().filter(|_| spoken) else {
            return Ok(None);
        };
        let field = self.field.clone().await;
        let edits = choices.refining.voice_edit
            && field.is_some_and(|field| field.selection.as_ref().is_some_and(|it| !it.is_empty()));
        if edits {
            return Ok(None);
        }
        let terms = anlg_dictation_core::rank_terms(&choices.heard_with(self.screen_terms().await));
        let prompt = choices.prompt_in(self.mode.clone().await.as_ref());
        let writing = audio_model::write(
            writer,
            &recording.file_path,
            &choices.refining.spoken.languages,
            &terms,
            prompt.as_deref(),
        );
        let text = match self.unless_stopped(writing).await? {
            Ok(text) if !text.is_empty() => text,
            Ok(_) => return Ok(None),
            Err(error) => {
                tracing::warn!(%error, "an audio model did not write a dictation");
                return Ok(None);
            }
        };
        lock(&self.progress).written = true;
        Ok(Some(DictationTranscript {
            text,
            provider: Some(writer.model.model.provider.clone()),
            model: Some(writer.model.model.model.clone()),
            language: None,
        }))
    }

    /// Offers another language when it was not the chosen one that was spoken.
    fn tell_language(&self, desk: &Desk, text: &str) {
        let candidates = self.choices.languages_to_tell();
        let Some(chosen) = candidates.first().filter(|_| candidates.len() > 1) else {
            return;
        };
        let Some(spoken) = dictation_language(text, &candidates) else {
            return;
        };
        let is_like = |other: &String| language_code(other) == language_code(&spoken);
        if !is_like(chosen) && !self.choices.languages_told().iter().any(is_like) {
            desk.tell(Message::Spoke(spoken));
        }
    }

    /// The text without the phrases that ended it. The one that stops is said
    /// last, so it goes first.
    pub fn as_heard(&self, text: &str) -> String {
        let mut progress = lock(&self.progress);
        let text = match &progress.ending {
            Some(phrase) => phrase.strip(text),
            None => text.to_owned(),
        };
        let phrase = self.choices.send_phrase.as_ref().filter(|_| self.typed);
        match phrase.and_then(|phrase| phrase.strip(&text)) {
            Some(stripped) => {
                progress.sends = true;
                stripped
            }
            None => text,
        }
    }

    pub async fn refine(&self, desk: &Desk, heard: &str) -> Result<(String, bool), Trouble> {
        let text = self.as_heard(heard);
        let choices = &self.choices;
        let memo = self.press.kind == DictationKind::Memo;
        let prints = self.elsewhere.prints;
        if !prints {
            desk.tell(Message::Said(text.clone()));
        }
        if !memo
            && !prints
            && let Some(label) = self.do_instead(desk, &text).await
        {
            lock(&self.progress).instead = Some(label);
            return Ok((text, false));
        }
        let (field, extra) = (self.field.clone().await, self.extra.clone().await);
        let mut refining = self
            .refining
            .clone()
            .await
            .unwrap_or_else(|| choices.refining.clone());
        let mut mode = self.mode.clone().await;
        let mut words = text;
        if !memo
            && !prints
            && let Some((said, rest)) = choices.mode_said(&words)
        {
            said.change(&mut refining);
            mode = Some(said.clone());
            words = rest;
        }
        if lock(&self.progress).written {
            (refining.cleanup, refining.voice_edit) = (false, false);
        }
        let deadline = refining.deadline;
        let refined = refine::refine(
            &desk.here,
            &choices.writers,
            refining,
            Moment {
                operation: self.press.id.clone(),
                text: words,
                terms: anlg_dictation_core::rank_terms(&choices.terms),
                field: field.as_deref(),
                extra,
                prompt: choices.prompt_in(mode.as_ref()).filter(|_| !memo),
                before: None,
            },
            &self.abort,
        )
        .await?;
        if let Some(notice) = refined.notice {
            desk.tell(Message::Say(notice));
        }
        if refined.edit {
            lock(&self.progress).instruction = heard.trim().to_owned();
        }
        if refined.edit || memo {
            return Ok((refined.text, refined.edit));
        }
        let (text, notice) = refine::translate(
            &desk.here,
            &choices.writers,
            refined.text,
            &choices.translate_to,
            deadline,
            &self.abort,
        )
        .await;
        if let Some(notice) = notice {
            desk.tell(Message::Say(notice));
        }
        let text = scripts::run(desk, choices, text, self.app.clone().await).await;
        let text = refine::finish(desk.desktop.as_ref(), text, &choices.output).await;
        Ok((self.with_copies(desk, text).await, false))
    }

    /// What was said may be a command, a change of the draft that is open or a
    /// question, and then it is not typed.
    async fn do_instead(&self, desk: &Desk, text: &str) -> Option<SharedString> {
        let choices = &self.choices;
        let taught = lock(&desk.teaching).take();
        if let Some(term) = taught {
            desk.tell(Message::Taught(term, text.to_owned()));
            return Some(tr("Pronunciation learned"));
        }
        if let Some(word) = &choices.command_word {
            let word = Some(&**word).filter(|word| !word.is_empty());
            if let Some(command) = parse_voice_command(text, word) {
                desk.tell(Message::Command(command));
                return Some(tr("Voice command"));
            }
        }
        if choices.previews_edits && desk.has_draft.load(Ordering::Relaxed) {
            desk.tell(Message::Change(text.to_owned()));
            return Some(tr("Draft changed"));
        }
        if !choices.answers {
            return None;
        }
        let question = assistant_question(text, &choices.refining.assistant_name)?;
        let (field, extra) = (self.field.clone().await, self.extra.clone().await);
        desk.tell(Message::Ask(Box::new(Question {
            text: question,
            selection: field.and_then(|field| field.selected_text.clone()),
            clipboard: extra.and_then(|extra| extra.clipboard),
            writers: choices.writers.clone(),
        })));
        Some(tr("Answered in a panel"))
    }

    /// Shows an edit of the selection as a draft instead of typing it.
    async fn open_draft(&self, desk: &Desk, draft: String) {
        let return_to = match self.return_to.clone().await {
            Some(place) => Some(place),
            None => desk.desktop.place_in_front().await,
        };
        let instruction = lock(&self.progress).instruction.clone();
        let refining = self.refining.clone().await;
        desk.tell(Message::Draft(Box::new(Edit {
            draft,
            instruction,
            field: self.field.clone().await,
            refining: refining.unwrap_or_else(|| self.choices.refining.clone()),
            writers: self.choices.writers.clone(),
            exclusions: self.choices.exclusions.clone(),
            return_to,
        })));
    }

    /// The text and what was copied while it was said, unless the app in front
    /// is kept out.
    async fn with_copies(&self, desk: &Desk, text: String) -> String {
        let copied = lock(&self.progress).copied.clone();
        if copied.is_empty() || left_out(desk, &self.choices).await {
            return text;
        }
        std::iter::once(text.trim_end().to_owned())
            .chain(copied)
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    /// Puts the text where it goes. Says what was typed, and what the indicator
    /// shows when it went somewhere else.
    pub async fn insert(
        &self,
        desk: &Desk,
        text: String,
        edit: bool,
    ) -> Result<(String, Option<SharedString>), Trouble> {
        let apart = |label| {
            lock(&self.progress).kept_apart = true;
            Ok((text.clone(), Some(label)))
        };
        let instead = lock(&self.progress).instead.clone();
        if instead.is_some() || edit {
            self.stop_typing().await;
        }
        if let Some(label) = instead {
            return apart(label);
        }
        if edit && self.choices.previews_edits {
            self.open_draft(desk, text.clone()).await;
            return apart(tr("Draft in a panel"));
        }
        if self.press.kind == DictationKind::Memo {
            store::dictation_note(&desk.db, &text).await?;
            return apart(tr("Saved as a note"));
        }
        if self.elsewhere.prints {
            lock(&self.progress).kept_apart = true;
            return Ok((text, None));
        }
        match &self.choices.destination {
            Destination::File(path) => {
                let (path, entry) = (PathBuf::from(path), file_entry(&text));
                tokio::task::spawn_blocking(move || append(&path, &entry))
                    .await
                    .map_err(anyhow::Error::from)?
                    .map_err(anyhow::Error::from)?;
                return apart(tr("Saved to file"));
            }
            Destination::Clipboard => {
                desk.desktop.copy(text.clone()).await?;
                return apart(tr("Copied"));
            }
            Destination::App => {}
        }
        let fingerprint = match self.field.clone().await {
            Some(field) if edit => field.fingerprint.clone(),
            _ => None,
        };
        let asked = self.request().send;
        let by_voice = lock(&self.progress).sends && !edit && !asked;
        let send = if edit {
            None
        } else if by_voice {
            Some(SendAfterInsert {
                delay_ms: SEND_WAIT.as_millis() as u32,
                ..Default::default()
            })
        } else {
            self.choices.sends(asked)
        };
        let mut left = text.clone();
        if let Some(live) = &self.live
            && let Some(ended) = live.finish(send.is_none().then(|| text.clone())).await
        {
            if ended.placed {
                desk.tell(Message::Typed(Some((text.clone(), Instant::now()))));
                return Ok((text, None));
            }
            // Words that were typed live stay when the person wrote after them.
            if let Some(rest) = ended.rest.filter(|rest| *rest != text) {
                if rest.trim().is_empty() {
                    desk.tell(Message::Typed(None));
                    return Ok((text, None));
                }
                left = rest;
            }
        }
        let is_whole = left == text;
        if by_voice {
            desk.tell(Message::Sending(true));
        }
        let inserted = desk
            .desktop
            .insert(Insertion {
                text: left,
                mode: fingerprint.map_or(InsertMode::Fit, |fingerprint| {
                    InsertMode::ReplaceSelection { fingerprint }
                }),
                exclusions: self.choices.exclusions.clone(),
                send,
                return_to: self.return_to.clone().await,
            })
            .await;
        if by_voice {
            desk.tell(Message::Sending(false));
        }
        let no_field = inserted.as_ref().is_ok_and(|inserted| inserted.no_field);
        if no_field || self.choices.keep_on_clipboard {
            let copied = desk.desktop.copy(text.clone()).await;
            if no_field {
                desk.tell(Message::Typed(None));
                copied?;
                return apart(tr("No text field, so it was copied to the clipboard"));
            }
            if let Err(error) = copied {
                tracing::warn!(%error, "a dictation is not on the clipboard");
            }
        }
        let typed = inserted.map_err(Trouble::from_engine)?.text;
        // Erasing it would not bring back what was selected.
        desk.tell(Message::Typed(
            (!edit && is_whole).then(|| (typed.clone(), Instant::now())),
        ));
        Ok((if is_whole { typed } else { text }, None))
    }

    /// Takes away the words that were typed while they were said, unless they
    /// became its text.
    pub async fn stop_typing(&self) {
        if let Some(live) = &self.live {
            live.finish(None).await;
        }
    }

    /// Keeps it in the history, and says whether that took its recording.
    pub async fn record(&self, desk: &Desk, done: FinishedDictation) -> anyhow::Result<bool> {
        let audio = done.audio_path.clone();
        if done.cancelled {
            return Ok(match audio {
                Some(audio) if self.choices.keep_cancelled || done.keep_audio => {
                    self.record_cancelled(desk, &audio, done.duration_ms.into())
                        .await
                }
                _ => false,
            });
        }
        let app = if self.press.kind == DictationKind::Memo {
            Some(TargetApp {
                name: tr("Voice memo").into(),
                id: None,
            })
        } else {
            self.app.clone().await
        };
        let failed_edit = lock(&self.progress).failed_edit;
        let entry = store::FinishedDictation {
            id: done.id,
            created_at: done.created_at,
            duration_ms: done.duration_ms.into(),
            app,
            provider: done.provider,
            model: done.model,
            language: done.language,
            raw_text: done.raw_text,
            final_text: if failed_edit {
                String::new()
            } else {
                done.final_text
            },
            inserted: done.inserted && !self.elsewhere.prints,
            audio: audio.map(PathBuf::from),
            raw: done.raw,
            cancelled: false,
            transcribe_ms: done.transcribe_ms,
            refine_ms: done.refine_ms,
        };
        store::record_dictation(&desk.db, &desk.folder, entry).await
    }

    /// What the core is told of a step that went wrong.
    pub fn failure(&self, trouble: Trouble) -> StepFailure {
        let mut progress = lock(&self.progress);
        progress.failed_edit |= matches!(trouble, Trouble::EditFailed);
        progress.why = match &trouble {
            Trouble::EditFailed => Some(tr("Couldn't edit the selection")),
            Trouble::NothingToRewrite => Some(tr("Nothing to rewrite")),
            _ => None,
        };
        match trouble {
            Trouble::NothingHeard => StepFailure::NothingHeard,
            trouble => StepFailure::Error {
                message: trouble.text().into(),
            },
        }
    }

    /// Whether it heard nothing because its shortcut was tapped where it has to
    /// be held.
    pub fn was_only_tapped(&self, done: &FinishedDictation) -> bool {
        const TAP: Duration = Duration::from_millis(500);
        const MOST_HINTS: f64 = 3.;
        let request = self.request();
        !done.inserted
            && !done.cancelled
            && done.error.is_none()
            && matches!(
                request.mode,
                ShortcutMode::Hold | ShortcutMode::HoldOrDoubleTap
            )
            && request.held.is_some_and(|held| held < TAP)
            && self.choices.hold_hints < MOST_HINTS
    }
}

/// Runs what the person set to be run before or after a dictation.
pub async fn run_hook(
    db: Arc<Db>,
    trigger: HookTrigger,
    app: Option<String>,
    text: Option<String>,
) {
    let context = HookContext {
        app,
        text,
        ..Default::default()
    };
    anlg_hooks::user::run_hook(db.pool(), trigger, context).await;
}

/// Looks a while later at what the person kept of a text that was typed.
pub async fn watch_correction(desk: Arc<Desk>, job: Arc<Job>, typed: String) {
    let before = job.field.clone().await;
    let Some(before) = before.as_ref().and_then(|field| field.text.as_ref()) else {
        return;
    };
    tokio::time::sleep(KEPT_AFTER).await;
    let now = desk.desktop.read_field(FieldRequest {
        operation_id: uuid::Uuid::new_v4().to_string(),
        context: false,
        selection: false,
        exclusions: job.choices.exclusions.clone(),
        selected_text: false,
        ocr: false,
        languages: Vec::new(),
    });
    if let Some(now) = now.await.text
        && let Err(error) = store::learn_from_correction(&desk.db, before, &now, &typed).await
    {
        tracing::warn!(%error, "nothing was learned from a correction");
    }
}

/// Whether the app or the website in front is one that is kept out of context,
/// or it can't be told.
async fn left_out(desk: &Desk, choices: &DictationChoices) -> bool {
    let Some(exclusions) = &choices.exclusions else {
        return true;
    };
    if exclusions.apps.is_empty() && exclusions.websites.is_empty() {
        return false;
    }
    let rule = ModeRule {
        id: LEFT_OUT.into(),
        apps: exclusions.apps.clone(),
        websites: exclusions.websites.clone(),
    };
    desk.desktop.mode(vec![rule]).await.as_deref() == Some(LEFT_OUT)
}

/// What is copied and what was dictated a moment ago, when the person lets the
/// model read them.
async fn more_context(desk: &Desk, choices: &DictationChoices) -> (Option<String>, Vec<String>) {
    let more = choices.more;
    if !(more.clipboard || more.recent) || left_out(desk, choices).await {
        return (None, Vec::new());
    }
    let copied = if more.clipboard {
        desk.desktop.copied_text().await
    } else {
        None
    };
    let recent = if more.recent {
        let since = chrono::Utc::now() - RECENT;
        store::recent_dictations(&desk.db, Some(since), MOST_RECENT)
            .await
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    (
        copied.filter(|text| !text.trim().is_empty()),
        // The oldest first.
        recent.into_iter().rev().map(|entry| entry.text).collect(),
    )
}

/// Takes note of what is copied until the recording ends. What was copied before
/// it is left out.
async fn watch_copies(job: Arc<Job>, desktop: Arc<dyn Desktop>) {
    let mut last = desktop.copied_text().await;
    while !job.was_stopped() && !job.abort.is_cancelled() {
        tokio::time::sleep(COPIES_EVERY).await;
        let now = desktop.copied_text().await;
        if now.is_none() || now == last {
            continue;
        }
        last = now;
        let mut progress = lock(&job.progress);
        let text: String = last
            .iter()
            .flat_map(|text| text.trim().chars())
            .take(LONGEST_COPY)
            .collect();
        if !progress.stopped
            && !text.is_empty()
            && progress.copied.len() < MOST_COPIES
            && !progress.copied.contains(&text)
        {
            progress.copied.push(text);
        }
    }
}

fn file_entry(text: &str) -> String {
    let now = chrono::Local::now().format("%Y-%m-%d %H:%M");
    format!("[{now}] {}\n", text.trim())
}

fn append(path: &std::path::Path, entry: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(entry.as_bytes())
}
