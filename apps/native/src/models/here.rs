use std::{path::PathBuf, sync::Arc, time::Duration};

use anlg_dictation_engine::wake::Recognize;
use anlg_file::ProxyMode;
use anlg_local_llm::{Endpoint, LlmError, LlmModel, LlmModelEntry, RuntimeStatus, ServerState};
use anlg_local_stt_engine::{
    CustomSttModelInfo, FoundSttModel, LocalModel, ServerType, SttDevice, SttModelInfo,
};
use anlg_model_downloader::DownloadStatus;
use futures::future::BoxFuture;
use tokio::sync::OwnedRwLockReadGuard;
use tokio_util::sync::CancellationToken;

use crate::store::TextModel;

/// A hold ends by itself, so a longer recording takes it again before that.
const HOLD: Duration = Duration::from_secs(10 * 60);
const HOLD_AGAIN: Duration = Duration::from_secs(5 * 60);

/// A model of the catalogs, downloaded or not.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum Model {
    Speech(LocalModel),
    Text(LlmModel),
}

/// What transcribes on this computer.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LocalSpeech {
    Model(LocalModel),
    /// A file of the person's own.
    File(PathBuf),
}

/// For whom it transcribes. Each one keeps a model of its own loaded.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum For {
    Notes,
    Dictation,
    Annotate,
}

impl For {
    pub(super) fn server(self) -> ServerType {
        match self {
            Self::Notes => ServerType::Internal,
            Self::Dictation => ServerType::Dictation,
            Self::Annotate => ServerType::Annotate,
        }
    }
}

/// A speech model that is ready at an address. Another one takes its place only
/// once this is dropped.
pub struct Served {
    pub address: String,
    pub(super) _used: Option<OwnedRwLockReadGuard<()>>,
}

#[derive(Clone, Debug)]
pub struct SpeechEntry {
    pub info: Arc<SttModelInfo>,
    pub downloaded: bool,
    /// It is the current app's, which this one doesn't delete.
    pub shared: bool,
}

#[derive(Clone, Debug)]
pub struct TextEntry {
    pub info: Arc<LlmModelEntry>,
    pub shared: bool,
}

/// What can run here and what is there already.
#[derive(Clone, Debug, Default)]
pub struct Catalog {
    pub speech: Vec<SpeechEntry>,
    pub text: Vec<TextEntry>,
    /// Whether there is what runs the text models, or why not.
    pub text_runtime: Option<RuntimeStatus>,
    /// What the speech models can run on.
    pub devices: Vec<SttDevice>,
}

/// What the models tell while they work on their own.
pub enum News {
    Download(Model, DownloadStatus),
    Server(ServerState),
}

/// What downloads and runs the models: this computer, or a made up one.
pub trait Computer: Send + Sync + 'static {
    fn catalog(&self) -> BoxFuture<'static, Catalog>;
    /// Ends as the download begins, which then goes on by itself.
    fn download(&self, model: Model) -> BoxFuture<'static, Result<(), String>>;
    fn cancel(&self, model: Model) -> BoxFuture<'static, Result<(), String>>;
    fn delete(&self, model: Model) -> BoxFuture<'static, Result<(), String>>;

    fn serve_speech(
        &self,
        whose: For,
        speech: LocalSpeech,
    ) -> BoxFuture<'static, Result<Served, String>>;
    /// Loads a model that is served and keeps it, for a while at most.
    fn hold(&self, speech: LocalSpeech, time: Duration) -> BoxFuture<'static, Option<String>>;
    fn let_go(&self, hold: String);
    /// Loads a small model apart from the others, to hear phrases as they come.
    /// Nothing when it is not downloaded.
    fn listener(
        &self,
        model: String,
        languages: Vec<String>,
    ) -> BoxFuture<'static, Result<Option<Recognize>, String>>;
    /// Stops the speech models that nothing uses, which start again with the
    /// settings as they are then.
    fn restart_speech(&self) -> BoxFuture<'static, ()>;

    fn serve_text(&self, model: LlmModel) -> BoxFuture<'static, Result<Endpoint, LlmError>>;
    fn stop_text(&self) -> BoxFuture<'static, ()>;

    /// How long a speech model stays loaded without use, or for ever.
    fn unload_after(&self, time: Option<Duration>);
    /// Goes through this proxy to download.
    fn use_proxy(&self, mode: ProxyMode);
    /// Gives the GPUs that failed another chance.
    fn forgive_devices(&self);
    /// Speech models that other programs left on the computer.
    fn found(&self) -> BoxFuture<'static, Vec<FoundSttModel>>;
    fn adopt(&self, found: FoundSttModel) -> BoxFuture<'static, Result<(), String>>;
    fn inspect(&self, file: PathBuf) -> BoxFuture<'static, Result<CustomSttModelInfo, String>>;

    fn close(&self);
}

/// The models of this computer, for the parts of the app that use them.
#[derive(Clone)]
pub struct Here {
    pub(super) computer: Option<Arc<dyn Computer>>,
}

impl Here {
    /// Where no model runs.
    pub fn nothing() -> Self {
        Self { computer: None }
    }

    pub async fn speech(&self, whose: For, speech: &LocalSpeech) -> Result<Served, String> {
        match &self.computer {
            Some(computer) => computer.serve_speech(whose, speech.clone()).await,
            None => Err("no models run here".into()),
        }
    }

    pub async fn listener(
        &self,
        model: &str,
        languages: Vec<String>,
    ) -> Result<Option<Recognize>, String> {
        match &self.computer {
            Some(computer) => computer.listener(model.to_owned(), languages).await,
            None => Ok(None),
        }
    }

    pub async fn text(&self, model: LlmModel) -> Result<Endpoint, LlmError> {
        match &self.computer {
            Some(computer) => computer.serve_text(model).await,
            None => Err(LlmError::new(
                anlg_local_llm::LlmErrorKind::Unavailable,
                "no models run here",
            )),
        }
    }

    /// The text model as it answers now. The ones that are elsewhere stay as they
    /// are.
    pub async fn reach(&self, model: &TextModel) -> Result<TextModel, LlmError> {
        let mut model = model.clone();
        if let Some(local) = model.local {
            let endpoint = self.text(local).await?;
            model.model.address = endpoint.base_url;
            model.model.key = endpoint.api_key;
            model.context = model.context.min(endpoint.context as usize);
        }
        Ok(model)
    }

    /// Loads the speech model that is found while the person still talks, and
    /// keeps it until what this gives is dropped. Has to be called in a runtime.
    pub fn warm_speech(
        &self,
        whose: For,
        find: impl Future<Output = Option<LocalSpeech>> + Send + 'static,
    ) -> Warm {
        let until = CancellationToken::new();
        if let Some(computer) = self.computer.clone() {
            let until = until.clone();
            tokio::spawn(async move {
                let load = async {
                    let speech = find.await?;
                    let ready = computer.serve_speech(whose, speech.clone()).await;
                    ready
                        .inspect_err(|error| {
                            tracing::info!(error, "a speech model was not loaded ahead");
                        })
                        .ok()
                        .map(|_| speech)
                };
                let speech = tokio::select! {
                    _ = until.cancelled() => return,
                    speech = load => match speech {
                        Some(speech) => speech,
                        None => return,
                    },
                };
                let mut before: Option<String> = None;
                loop {
                    let hold = computer.hold(speech.clone(), HOLD).await;
                    if let Some(before) = before.take() {
                        computer.let_go(before);
                    }
                    before = hold;
                    tokio::select! {
                        _ = until.cancelled() => break,
                        _ = tokio::time::sleep(HOLD_AGAIN) => {}
                    }
                }
                if let Some(before) = before {
                    computer.let_go(before);
                }
            });
        }
        Warm(until)
    }

    /// Loads a text model ahead of its use. Has to be called in a runtime.
    pub fn warm_text(&self, model: LlmModel) {
        if let Some(computer) = self.computer.clone() {
            tokio::spawn(async move {
                if let Err(error) = computer.serve_text(model).await {
                    tracing::info!(%error, "a text model was not loaded ahead");
                }
            });
        }
    }
}

/// Keeps a speech model loaded until it is dropped.
pub struct Warm(CancellationToken);

impl Drop for Warm {
    fn drop(&mut self) {
        self.0.cancel();
    }
}
