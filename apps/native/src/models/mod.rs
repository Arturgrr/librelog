pub mod benchmarks;
mod computer;
mod here;
pub mod pick;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
#[cfg(test)]
mod tests;

use std::{
    collections::HashMap,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use anlg_local_llm::{LlmError, LlmErrorKind, LlmModel, ServerState};
use anlg_local_stt_engine::LocalModel;
use anlg_model_downloader::DownloadStatus;
use futures::{
    StreamExt as _,
    channel::mpsc::{UnboundedSender, unbounded},
};
use gpui::{App, AppContext as _, Context, Entity, EventEmitter, Global, SharedString, Task};
use serde_json::{Value, json};
use tokio::runtime::{Handle, Runtime};

use crate::{
    i18n::{fill, tr},
    library::Live,
    recorder::{self, recorder},
    store::{self, Keys, SETTINGS_TABLES, Store},
    transcriber::transcriber,
};

use pick::Spoken;

pub use computer::{ThisComputer, models_of_current_apps};
pub use here::{
    Catalog, Computer, For, Here, LocalSpeech, Model, News, Served, SpeechEntry, TextEntry, Warm,
};

/// How long a model loaded at the start of the app waits for its first use.
const LOADED_AHEAD: Duration = Duration::from_secs(60);

pub enum ModelsEvent {
    Downloaded(Model),
    Failed(Model, SharedString),
}

/// What the settings say about the models of this computer.
#[derive(Clone, Debug, Default, PartialEq)]
struct Rules {
    spoken: Spoken,
    /// The model changes with the languages.
    picks: bool,
    unload: String,
    device: String,
    proxy: (String, String),
    prewarm: bool,
    /// The model of the notes, when it runs here.
    speech: Option<LocalSpeech>,
}

/// The models that run on this computer: which there are, their downloads and
/// what loads them.
pub struct Models {
    computer: Option<Arc<dyn Computer>>,
    runtime: Option<Runtime>,
    catalog: Rc<Catalog>,
    loaded: bool,
    /// How much of each is here, in hundredths. Nothing while it waits to begin.
    downloads: HashMap<Model, Option<u8>>,
    failures: HashMap<Model, SharedString>,
    /// What becomes the chosen model once it is here.
    wanted_speech: Option<(LocalModel, For)>,
    wanted_text: Option<LlmModel>,
    server: ServerState,
    meeting: Arc<AtomicBool>,
    rules: Option<Rules>,
    _settings: Option<Entity<Live<Rules>>>,
    refresh: Task<()>,
    _news: Task<()>,
}

impl EventEmitter<ModelsEvent> for Models {}

struct Installed(Entity<Models>);

impl Global for Installed {}

/// The models of the app.
pub fn models(cx: &App) -> Entity<Models> {
    cx.global::<Installed>().0.clone()
}

/// What the other parts of the app run the models with. It has none where they
/// were not installed.
pub fn here(cx: &App) -> Here {
    let computer = cx
        .try_global::<Installed>()
        .and_then(|installed| installed.0.read(cx).computer.clone());
    Here { computer }
}

/// Starts looking after the models of the computer that `find` gives.
pub fn install(
    find: impl FnOnce(&Store, Arc<AtomicBool>, UnboundedSender<News>, Handle) -> Arc<dyn Computer>,
    cx: &mut App,
) -> anyhow::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("librelog-models")
        .enable_all()
        .build()?;
    let (sender, mut news) = unbounded();
    let meeting = Arc::new(AtomicBool::new(false));
    let store = cx.global::<Store>();
    let computer = find(store, meeting.clone(), sender, runtime.handle().clone());
    let rules = Live::new(
        SETTINGS_TABLES,
        |db| Box::pin(async move { read_rules(&db).await }),
        cx,
    );
    let models = cx.new(|cx| {
        cx.observe(&rules, |this: &mut Models, rules, cx| {
            let rules = rules.read(cx);
            if rules.loaded() {
                this.follow((*rules.value()).clone(), cx);
            }
        })
        .detach();
        let mut models = Models {
            computer: Some(computer),
            runtime: Some(runtime),
            meeting,
            _settings: Some(rules),
            _news: cx.spawn(async move |this, cx| {
                while let Some(news) = news.next().await {
                    if this.update(cx, |this, cx| this.heard(news, cx)).is_err() {
                        return;
                    }
                }
            }),
            ..Models::nothing()
        };
        models.reload(cx);
        models
    });
    // Before the runtime goes, which runs what is stopped.
    cx.on_app_quit({
        let computer = here_of(&models, cx);
        move |_| {
            let computer = computer.clone();
            async move {
                if let Some(computer) = computer {
                    computer.close();
                }
            }
        }
    })
    .detach();
    cx.set_global(Installed(models));
    Ok(())
}

fn here_of(models: &Entity<Models>, cx: &App) -> Option<Arc<dyn Computer>> {
    models.read(cx).computer.clone()
}

/// The computer the app runs on, for [`install`].
pub fn this_computer(
    store: &Store,
    meeting: Arc<AtomicBool>,
    news: UnboundedSender<News>,
    runtime: Handle,
) -> Arc<dyn Computer> {
    let data = dirs::data_dir();
    Arc::new(ThisComputer::new(
        store.profile(),
        data.as_deref(),
        store.db(),
        meeting,
        news,
        runtime,
    ))
}

/// Keeps the memory for the transcription while a meeting is recorded or
/// transcribed, and has the model of the summary ready for when it ends.
pub fn follow_meetings(keys: Keys, cx: &mut App) {
    let Some(models) = cx
        .try_global::<Installed>()
        .map(|installed| installed.0.clone())
    else {
        return;
    };
    let busy = |models: &Entity<Models>, cx: &mut App| {
        let recording = recorder(cx).read(cx).phase() != recorder::Phase::Idle;
        let busy = recording || transcriber(cx).read(cx).is_working();
        let was_busy = models.read(cx).meeting.swap(busy, Ordering::Relaxed);
        if was_busy && !busy {
            models.update(cx, |models, cx| models.pick_for_languages(cx));
        }
    };
    let mut before = recorder::Phase::Idle;
    let of = models.downgrade();
    cx.observe(&recorder(cx), move |recorder, cx| {
        let Some(models) = of.upgrade() else { return };
        busy(&models, cx);
        let now = recorder.read(cx).phase();
        if now != before && matches!(now, recorder::Phase::Recording | recorder::Phase::Saving) {
            models.read(cx).warm_summary(keys.clone(), cx);
        }
        before = now;
    })
    .detach();
    cx.observe(&transcriber(cx), move |_, cx| busy(&models, cx))
        .detach();
}

async fn read_rules(db: &anlg_db_core::Db) -> anyhow::Result<Rules> {
    let settings = store::Settings::load(db).await?;
    let chosen = |of: &str| {
        (
            settings.text(&format!("{of}_provider")),
            settings.text(&format!("{of}_model")),
        )
    };
    let notes = chosen("current_stt");
    let speech = store::local_speech(&settings, &notes.0, &notes.1);
    Ok(Rules {
        spoken: Spoken {
            notes,
            dictation: chosen("dictation_stt"),
            dictation_language: settings.text("dictation_language"),
            dictation_preset: !settings.text("dictation_preset_active").is_empty(),
            languages: store::spoken_codes(&settings),
        },
        picks: settings.is_on("stt_auto_model_per_language"),
        unload: settings.text("local_model_unload"),
        device: settings.text("local_stt_device"),
        proxy: (
            settings.text("network_proxy"),
            settings.text("network_proxy_url"),
        ),
        prewarm: settings.is_on("local_model_prewarm"),
        speech,
    })
}

fn proxy_of((mode, url): &(String, String)) -> anlg_file::ProxyMode {
    match mode.as_str() {
        "direct" => anlg_file::ProxyMode::Direct,
        "custom" if !url.is_empty() => anlg_file::ProxyMode::Custom(url.clone()),
        _ => anlg_file::ProxyMode::System,
    }
}

/// Why a text model that runs here can't, in the person's words.
pub fn text_trouble(error: &LlmError) -> SharedString {
    match error.kind {
        LlmErrorKind::Unavailable => {
            tr("Built-in models aren’t available in this version of Librelog.")
        }
        LlmErrorKind::IntelligenceDisabled => {
            tr("Intelligence is turned off by your organization.")
        }
        LlmErrorKind::NotDownloaded => {
            tr("This built-in model isn’t downloaded. Download it in Settings › Intelligence.")
        }
        LlmErrorKind::TooLarge => tr(
            "This model needs more memory than this computer has. Choose a smaller built-in model.",
        ),
        LlmErrorKind::CaptureActive => tr(
            "This computer needs its memory for transcription while it records and transcribes a meeting. The built-in model starts once that is done.",
        ),
        LlmErrorKind::GaveUp => tr(
            "The built-in model failed to start three times in a row. Open Settings › Intelligence to try again.",
        ),
        LlmErrorKind::StartFailed => fill(
            tr("The built-in model couldn’t start: {0}"),
            "0",
            &error.message,
        ),
        LlmErrorKind::DiskSpace => tr("There isn’t enough free disk space for this model."),
        LlmErrorKind::Download | LlmErrorKind::Other => error.message.clone().into(),
    }
}

/// The settings that choose the speech model of each part of the app.
pub fn choice_of(whose: For) -> &'static str {
    match whose {
        For::Notes => "current_stt",
        For::Dictation => "dictation_stt",
        For::Annotate => "annotate_stt",
    }
}

impl Model {
    /// The provider and the model, as the settings name them.
    pub fn names(&self) -> (&'static str, String) {
        match self {
            Self::Speech(model) => (
                match model {
                    LocalModel::Soniqo(_) => "soniqo",
                    LocalModel::AppleSpeech(_) => "apple_speech",
                    LocalModel::Whisper(_) | LocalModel::Gguf(_) => "gguf",
                },
                name(model),
            ),
            Self::Text(model) => ("builtin", name(model)),
        }
    }
}

fn name(model: &impl serde::Serialize) -> String {
    serde_json::to_value(model)
        .ok()
        .and_then(|name| Some(name.as_str()?.to_owned()))
        .unwrap_or_default()
}

impl Models {
    fn nothing() -> Self {
        Self {
            computer: None,
            runtime: None,
            catalog: Rc::default(),
            loaded: false,
            downloads: HashMap::new(),
            failures: HashMap::new(),
            wanted_speech: None,
            wanted_text: None,
            server: ServerState::Stopped,
            meeting: Arc::default(),
            rules: None,
            _settings: None,
            refresh: Task::ready(()),
            _news: Task::ready(()),
        }
    }

    pub fn catalog(&self) -> Rc<Catalog> {
        self.catalog.clone()
    }

    pub fn loaded(&self) -> bool {
        self.loaded
    }

    /// How much of the model is here, in hundredths, while it is downloaded.
    pub fn progress(&self, model: &Model) -> Option<u8> {
        self.downloads.get(model).map(|done| done.unwrap_or(0))
    }

    pub fn failure(&self, model: &Model) -> Option<&SharedString> {
        self.failures.get(model)
    }

    /// Whether the model will be the chosen one of `whose` once it is here.
    pub fn is_wanted(&self, model: &Model, whose: For) -> bool {
        match model {
            Model::Speech(model) => self.wanted_speech.as_ref() == Some(&(model.clone(), whose)),
            Model::Text(model) => self.wanted_text == Some(*model),
        }
    }

    /// What runs the text models does now.
    pub fn server(&self) -> &ServerState {
        &self.server
    }

    pub fn display_name(&self, model: &Model) -> SharedString {
        let known = match model {
            Model::Speech(model) => self
                .catalog
                .speech
                .iter()
                .find(|entry| entry.info.key == *model)
                .map(|entry| entry.info.display_name.clone())
                .or_else(|| Some(model.display_name())),
            Model::Text(model) => self
                .catalog
                .text
                .iter()
                .find(|entry| entry.info.id == *model)
                .map(|entry| entry.info.display_name.clone()),
        };
        known.unwrap_or_else(|| model.names().1).into()
    }

    /// Whether a speech model can run on this computer.
    pub fn offers(&self, model: &Model) -> bool {
        let Model::Speech(model) = model else {
            return false;
        };
        let known = &self.catalog.speech;
        known.iter().any(|entry| entry.info.key == *model)
    }

    pub fn is_here(&self, model: &Model) -> bool {
        match model {
            Model::Speech(model) => self
                .catalog
                .speech
                .iter()
                .any(|entry| entry.downloaded && entry.info.key == *model),
            Model::Text(model) => self
                .catalog
                .text
                .iter()
                .any(|entry| entry.info.downloaded && entry.info.id == *model),
        }
    }

    pub fn computer(&self) -> Option<Arc<dyn Computer>> {
        self.computer.clone()
    }

    /// Looks again at which models there are.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let Some(computer) = &self.computer else {
            return;
        };
        let read = computer.catalog();
        self.refresh = cx.spawn(async move |this, cx| {
            let catalog = read.await;
            let _ = this.update(cx, |this, cx| {
                this.catalog = Rc::new(catalog);
                this.loaded = true;
                this.pick_for_languages(cx);
                cx.notify();
            });
        });
    }

    /// Downloads a model, which `whose` uses as soon as it is here.
    pub fn download(&mut self, model: Model, whose: For, cx: &mut Context<Self>) {
        if self.computer.is_none() || self.downloads.contains_key(&model) {
            return;
        }
        match &model {
            Model::Speech(model) => self.wanted_speech = Some((model.clone(), whose)),
            Model::Text(model) => self.wanted_text = Some(*model),
        }
        self.fetch(model, cx);
    }

    /// Downloads a model without choosing it for anything.
    pub fn fetch(&mut self, model: Model, cx: &mut Context<Self>) {
        let Some(computer) = &self.computer else {
            return;
        };
        if self.downloads.contains_key(&model) {
            return;
        }
        self.failures.remove(&model);
        self.downloads.insert(model.clone(), None);
        let begun = computer.download(model.clone());
        cx.spawn(async move |this, cx| {
            if let Err(why) = begun.await {
                let _ = this.update(cx, |this, cx| this.failed(model, why.into(), cx));
            }
        })
        .detach();
        cx.notify();
    }

    pub fn cancel(&mut self, model: Model, cx: &mut Context<Self>) {
        let Some(computer) = &self.computer else {
            return;
        };
        let ended = computer.cancel(model.clone());
        self.downloads.remove(&model);
        self.not_wanted(&model);
        cx.notify();
        cx.spawn(async move |this, cx| {
            if let Err(error) = ended.await {
                tracing::warn!(error, "could not stop a download");
            }
            let _ = this.update(cx, |this, cx| this.reload(cx));
        })
        .detach();
    }

    /// Deletes a model of this app.
    pub fn delete(&mut self, model: Model, cx: &mut Context<Self>) {
        let Some(computer) = &self.computer else {
            return;
        };
        let deleted = computer.delete(model.clone());
        cx.spawn(async move |this, cx| {
            let outcome = deleted.await;
            let _ = this.update(cx, |this, cx| {
                if let Err(why) = outcome {
                    tracing::warn!(why, "could not delete a model");
                    this.failures.insert(model, why.into());
                }
                this.reload(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Lets the text model go, which starts again when it is needed.
    pub fn stop_text(&self, cx: &mut Context<Self>) {
        if let Some(computer) = &self.computer {
            let stopped = computer.stop_text();
            cx.spawn(async move |this, cx| {
                stopped.await;
                let _ = this.update(cx, |this, cx| this.reload(cx));
            })
            .detach();
        }
    }

    /// Forgets the model that would be chosen once it is here.
    pub fn keep_choice(&mut self, speech: bool, cx: &mut Context<Self>) {
        if speech {
            self.wanted_speech = None;
        } else {
            self.wanted_text = None;
        }
        cx.notify();
    }

    /// Uses again the GPUs that were set aside after a failure.
    pub fn try_gpus_again(&mut self, cx: &mut Context<Self>) {
        if let (Some(computer), Some(runtime)) = (&self.computer, &self.runtime) {
            computer.forgive_devices();
            runtime.spawn(computer.restart_speech());
        }
        self.reload(cx);
    }

    fn not_wanted(&mut self, model: &Model) {
        match model {
            Model::Speech(model) => {
                self.wanted_speech.take_if(|(wanted, _)| wanted == model);
            }
            Model::Text(model) => {
                self.wanted_text.take_if(|wanted| wanted == model);
            }
        }
    }

    fn failed(&mut self, model: Model, why: SharedString, cx: &mut Context<Self>) {
        self.downloads.remove(&model);
        self.not_wanted(&model);
        self.failures.insert(model.clone(), why.clone());
        cx.emit(ModelsEvent::Failed(model, why));
        cx.notify();
    }

    fn heard(&mut self, news: News, cx: &mut Context<Self>) {
        match news {
            News::Download(model, DownloadStatus::Downloading(done)) => {
                // One that was stopped may still tell how far it went.
                if let Some(progress) = self.downloads.get_mut(&model) {
                    *progress = Some(done.min(100));
                    cx.notify();
                }
            }
            News::Download(model, DownloadStatus::Completed) => {
                self.downloads.remove(&model);
                self.failures.remove(&model);
                self.choose_if_wanted(&model, cx);
                self.reload(cx);
                cx.emit(ModelsEvent::Downloaded(model));
                cx.notify();
            }
            News::Download(model, DownloadStatus::Failed(why)) => {
                if self.downloads.contains_key(&model) {
                    self.failed(model, why.into(), cx);
                }
            }
            News::Server(state) => {
                self.server = state;
                cx.notify();
            }
        }
    }

    fn choose_if_wanted(&mut self, model: &Model, cx: &mut Context<Self>) {
        let wanted = match model {
            Model::Speech(model) => self
                .wanted_speech
                .take_if(|(wanted, _)| wanted == model)
                .map(|(_, whose)| whose),
            Model::Text(model) => self
                .wanted_text
                .take_if(|wanted| wanted == model)
                .map(|_| For::Notes),
        };
        if let Some(whose) = wanted {
            choose(model, whose, cx);
        }
    }

    fn follow(&mut self, rules: Rules, cx: &mut Context<Self>) {
        let before = self.rules.replace(rules.clone());
        let first = before.is_none();
        let before = before.unwrap_or_default();
        let Some(computer) = self.computer.clone() else {
            return;
        };
        if first || rules.unload != before.unload {
            let after = anlg_local_stt_engine::parse_idle_unload(&rules.unload);
            computer.unload_after(after);
        }
        if first || rules.proxy != before.proxy {
            computer.use_proxy(proxy_of(&rules.proxy));
        }
        if !first && rules.device != before.device {
            if let Some(runtime) = &self.runtime {
                runtime.spawn(computer.restart_speech());
            }
            self.reload(cx);
        }
        self.pick_for_languages(cx);
        if first
            && rules.prewarm
            && let (Some(speech), Some(runtime)) = (rules.speech, &self.runtime)
        {
            runtime.spawn(async move {
                match computer.serve_speech(For::Notes, speech.clone()).await {
                    Ok(_served) => drop(computer.hold(speech, LOADED_AHEAD).await),
                    Err(error) => tracing::info!(error, "no speech model was loaded ahead"),
                }
            });
        }
    }

    /// Puts the best model that is here for the languages in place, when the
    /// person wants that and nothing is transcribed now.
    fn pick_for_languages(&self, cx: &mut Context<Self>) {
        let Some(rules) = self.rules.as_ref().filter(|rules| rules.picks) else {
            return;
        };
        if !self.loaded || self.meeting.load(Ordering::Relaxed) {
            return;
        }
        let here: Vec<_> = self
            .catalog
            .speech
            .iter()
            .filter(|entry| entry.downloaded && matches!(entry.info.key, LocalModel::Gguf(_)))
            .map(|entry| pick::Known::of(&entry.info))
            .collect();
        let settings = pick::settings_for(&here, &rules.spoken, self.on_cpu());
        if !settings.is_empty() {
            let settings = settings.into_iter();
            save(
                settings
                    .map(|(key, value)| (key.to_owned(), value.into()))
                    .collect(),
                cx,
            );
        }
    }

    /// Whether the speech models run on the CPU.
    pub fn on_cpu(&self) -> bool {
        let chosen = self.rules.as_ref().map_or("auto", |rules| &rules.device);
        pick::runs_on_cpu(self.loaded.then_some(&self.catalog.devices), chosen)
    }

    fn warm_summary(&self, keys: Keys, cx: &App) {
        let Some(runtime) = &self.runtime else { return };
        let here = Here {
            computer: self.computer.clone(),
        };
        let db = cx.global::<Store>().db();
        runtime.spawn(async move {
            if let Ok(writers) = store::load_writers(&db, &keys, None).await
                && let Some(model) = writers.model.local
            {
                here.warm_text(model);
            }
        });
    }
}

/// Makes a model the one that a part of the app uses.
pub fn choose(model: &Model, whose: For, cx: &mut App) {
    let (provider, name) = model.names();
    let settings: Vec<(String, Value)> = match model {
        Model::Speech(_) => return choose_speech(provider, &name, whose, cx),
        Model::Text(_) if store::is_cleanup_only(&name) => vec![
            ("dictation_cleanup_provider".into(), json!(provider)),
            ("dictation_cleanup_model".into(), json!(name)),
        ],
        Model::Text(_) => vec![
            ("current_llm_provider".into(), json!(provider)),
            ("current_llm_model".into(), json!(name)),
            ("current_llm_reasoning_effort".into(), json!("default")),
        ],
    };
    save(settings, cx);
}

/// Makes a speech model of any provider the one that a part of the app uses.
pub fn choose_speech(provider: &str, model: &str, whose: For, cx: &mut App) {
    let of = choice_of(whose);
    let mut settings = vec![
        (format!("{of}_provider"), json!(provider)),
        (format!("{of}_model"), json!(model)),
    ];
    if provider == "gguf" {
        // Or the automatic choice would take its place right away.
        settings.push(("stt_auto_model_per_language".into(), json!(false)));
    }
    save(settings, cx);
}

/// Writes settings in the database of the app.
pub fn save(settings: Vec<(String, Value)>, cx: &mut App) {
    drop(cx.global::<Store>().spawn(|db| async move {
        for (key, value) in settings {
            if let Err(error) = store::set_setting(&db, &key, value).await {
                tracing::error!(%error, key, "could not save a setting");
            }
        }
    }));
}
