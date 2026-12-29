use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use anlg_db_core::Db;
use anlg_dictation_engine::wake::Recognize;
use anlg_file::ProxyMode;
use anlg_local_llm::{Endpoint, LlmError, LlmModel, LocalLlm, ServerState};
use anlg_local_stt_engine::{CustomSttModelInfo, FoundSttModel, LocalModel, LocalStt};
use anlg_model_downloader::DownloadStatus;
use futures::{channel::mpsc::UnboundedSender, future::BoxFuture};
use tokio::{runtime::Handle, sync::RwLock};

use super::here::{
    Catalog, Computer, For, LocalSpeech, Model, News, Served, SpeechEntry, TextEntry,
};
use crate::{launch::CURRENT_APPS, store::Settings};

/// The folders where the current app keeps its models, besides the ones of its
/// data.
const OTHER_FOLDERS: &[&str] = &["librelog", "com.arturgrr.librelog.nightly"];

/// The models of the current app, by its channels.
pub fn models_of_current_apps(data: &Path) -> Vec<PathBuf> {
    OTHER_FOLDERS
        .iter()
        .chain(CURRENT_APPS)
        .map(|app| data.join(app).join("models"))
        .collect()
}

struct Host {
    base: PathBuf,
    shared: Vec<PathBuf>,
    db: Arc<Db>,
    news: UnboundedSender<News>,
    meeting: Arc<AtomicBool>,
}

impl Host {
    async fn is_on(&self, setting: &str) -> anyhow::Result<bool> {
        Ok(Settings::load(&self.db).await?.is_on(setting))
    }
}

impl anlg_local_stt_engine::Host for Host {
    fn models_base(&self) -> PathBuf {
        self.base.clone()
    }

    fn shared_models_bases(&self) -> Vec<PathBuf> {
        self.shared.clone()
    }

    fn shares_system_models(&self) -> bool {
        true
    }

    fn progress(&self, model: &LocalModel, status: DownloadStatus) {
        let news = News::Download(Model::Speech(model.clone()), status);
        let _ = self.news.unbounded_send(news);
    }

    fn stored_device(&self) -> BoxFuture<'_, Option<String>> {
        Box::pin(async {
            anlg_db_app::get_app_setting_json(self.db.pool(), "local_stt_device")
                .await
                .inspect_err(|error| tracing::warn!(%error, "could not read local_stt_device"))
                .ok()
                .flatten()
        })
    }
}

impl anlg_local_llm::Host for Host {
    fn progress(&self, model: LlmModel, status: DownloadStatus) {
        let news = News::Download(Model::Text(model), status);
        let _ = self.news.unbounded_send(news);
    }

    fn server_changed(&self, state: &ServerState) {
        let _ = self.news.unbounded_send(News::Server(state.clone()));
    }

    fn capture_active(&self) -> BoxFuture<'_, bool> {
        let active = self.meeting.load(Ordering::Relaxed);
        Box::pin(async move { active })
    }

    fn intelligence_disabled(&self) -> BoxFuture<'_, Result<bool, String>> {
        Box::pin(async {
            let off = self.is_on("intelligence_disabled").await;
            off.map_err(|error| error.to_string())
        })
    }

    fn speculative(&self) -> BoxFuture<'_, bool> {
        Box::pin(async { self.is_on("local_llm_speculative").await.unwrap_or(false) })
    }
}

/// The computer the app runs on.
#[derive(Clone)]
pub struct ThisComputer {
    speech: LocalStt,
    text: LocalLlm,
    /// Taken to read by who uses a server, and to write to put another model in
    /// it: one for each of `For`.
    servers: Arc<[Arc<RwLock<()>>; 3]>,
    /// Whether the speech models were started.
    ready: Arc<tokio::sync::OnceCell<()>>,
    runtime: Handle,
}

impl ThisComputer {
    /// `profile` is the folder of this app, and `data` the one that has the
    /// folders of the current app. `meeting` says whether one is recorded.
    pub fn new(
        profile: &Path,
        data: Option<&Path>,
        db: Arc<Db>,
        meeting: Arc<AtomicBool>,
        news: UnboundedSender<News>,
        runtime: Handle,
    ) -> Self {
        let base = profile.join("models");
        let shared = data.map(models_of_current_apps).unwrap_or_default();
        anlg_local_stt_engine::configure(Some(profile), env!("CARGO_PKG_VERSION"));
        let host = Arc::new(Host {
            base: base.clone(),
            shared: shared.clone(),
            db,
            news,
            meeting,
        });
        let config = anlg_local_llm::Config {
            models_base: base,
            shared_models_bases: shared,
            state_dir: profile.join("local-llm"),
        };
        let this = Self {
            speech: LocalStt::new(host.clone()),
            text: LocalLlm::new(config, host),
            servers: Arc::default(),
            ready: Arc::default(),
            runtime: runtime.clone(),
        };
        let text = this.text.clone();
        runtime.spawn(async move { text.clean_up().await });
        this
    }

    /// Runs in the runtime of the models, whose servers outlive whoever asked.
    fn run<T: Send + 'static>(
        &self,
        work: impl Future<Output = T> + Send + 'static,
    ) -> BoxFuture<'static, Result<T, String>> {
        let work = self.runtime.spawn(work);
        Box::pin(async move { work.await.map_err(|error| error.to_string()) })
    }

    async fn start(&self) -> Result<(), String> {
        self.ready
            .get_or_try_init(|| async {
                let started = self.speech.start(None).await;
                started.map_err(|error| error.to_string())
            })
            .await
            .map(|_| ())
    }

    /// The server that has the speech model now, whoever it was started for.
    async fn serving(&self, speech: &LocalSpeech) -> Option<Served> {
        let LocalSpeech::Model(model) = speech else {
            return None;
        };
        for (at, lock) in self.servers.iter().enumerate() {
            let used = lock.clone().try_read_owned().ok()?;
            let whose = [For::Notes, For::Dictation, For::Annotate][at];
            if let Some(address) = self.speech.address_in(whose.server(), model).await {
                return Some(Served {
                    address,
                    _used: Some(used),
                });
            }
        }
        None
    }

    async fn serve(&self, whose: For, speech: LocalSpeech) -> Result<Served, String> {
        self.start().await?;
        if let Some(served) = self.serving(&speech).await {
            return Ok(served);
        }
        let lock = &self.servers[whose as usize];
        let free = lock.clone().write_owned().await;
        // One that was started meanwhile for someone else stays.
        let started = match &speech {
            LocalSpeech::File(path) => {
                let path = path.to_string_lossy();
                self.speech.serve_file(whose.server(), &path).await
            }
            LocalSpeech::Model(model) => self.speech.serve(whose.server(), model.clone()).await,
        };
        let address = started.map_err(|error| error.to_string())?;
        Ok(Served {
            address,
            _used: Some(free.downgrade()),
        })
    }
}

impl Computer for ThisComputer {
    fn catalog(&self) -> BoxFuture<'static, Catalog> {
        let this = self.clone();
        let read = self.run(async move {
            let mut speech = Vec::new();
            for info in this.speech.supported_models().await {
                let downloaded = this.speech.is_model_downloaded(&info.key).await;
                speech.push(SpeechEntry {
                    downloaded: downloaded.unwrap_or(false),
                    shared: this.speech.is_shared(&info.key),
                    info: Arc::new(info),
                });
            }
            let models = this.text.list_models().await.into_iter();
            let devices = this.speech.list_stt_devices().await;
            Catalog {
                speech,
                devices: devices
                    .inspect_err(|error| tracing::warn!(%error, "could not look for the GPUs"))
                    .unwrap_or_default(),
                text: models
                    .map(|info| TextEntry {
                        shared: this.text.is_shared(info.id),
                        info: Arc::new(info),
                    })
                    .collect(),
                text_runtime: Some(this.text.runtime_status()),
            }
        });
        Box::pin(async move { read.await.unwrap_or_default() })
    }

    fn download(&self, model: Model) -> BoxFuture<'static, Result<(), String>> {
        let this = self.clone();
        let work = self.run(async move {
            match model {
                Model::Speech(model) => {
                    let begun = this.speech.download_model(model).await;
                    begun.map_err(|error| error.to_string())
                }
                Model::Text(model) => {
                    let begun = this.text.download_model(model).await;
                    begun.map_err(|error| super::text_trouble(&error).into())
                }
            }
        });
        Box::pin(async move { work.await? })
    }

    fn cancel(&self, model: Model) -> BoxFuture<'static, Result<(), String>> {
        let this = self.clone();
        let work = self.run(async move {
            match model {
                Model::Speech(model) => {
                    let ended = this.speech.cancel_download(model).await;
                    ended.map(|_| ()).map_err(|error| error.to_string())
                }
                Model::Text(model) => {
                    let ended = this.text.cancel_download(model).await;
                    ended.map(|_| ()).map_err(|error| error.to_string())
                }
            }
        });
        Box::pin(async move { work.await? })
    }

    fn delete(&self, model: Model) -> BoxFuture<'static, Result<(), String>> {
        let this = self.clone();
        let work = self.run(async move {
            match model {
                Model::Speech(model) => {
                    this.start().await?;
                    let deleted = this.speech.delete_model(&model).await;
                    deleted.map_err(|error| error.to_string())
                }
                Model::Text(model) => {
                    let deleted = this.text.delete_model(model).await;
                    deleted.map_err(|error| error.to_string())
                }
            }
        });
        Box::pin(async move { work.await? })
    }

    fn serve_speech(
        &self,
        whose: For,
        speech: LocalSpeech,
    ) -> BoxFuture<'static, Result<Served, String>> {
        let this = self.clone();
        let work = self.run(async move { this.serve(whose, speech).await });
        Box::pin(async move { work.await? })
    }

    fn listener(
        &self,
        model: String,
        languages: Vec<String>,
    ) -> BoxFuture<'static, Result<Option<Recognize>, String>> {
        let this = self.clone();
        let work = self.run(async move {
            match this.speech.load_listener(&model, languages).await {
                Ok(recognize) => Ok(Some(Box::new(recognize) as Recognize)),
                Err(anlg_local_stt_engine::Error::ModelNotDownloaded) => Ok(None),
                Err(error) => Err(error.to_string()),
            }
        });
        Box::pin(async move { work.await? })
    }

    fn hold(&self, speech: LocalSpeech, time: Duration) -> BoxFuture<'static, Option<String>> {
        let this = self.clone();
        let work = self.run(async move {
            let model = match speech {
                LocalSpeech::Model(model) => Some(model),
                LocalSpeech::File(_) => None,
            };
            let held = this.speech.hold_model(model, time).await;
            held.inspect_err(|error| tracing::warn!(%error, "could not hold a speech model"))
                .ok()
                .flatten()
        });
        Box::pin(async move { work.await.ok().flatten() })
    }

    fn let_go(&self, hold: String) {
        let speech = self.speech.clone();
        self.runtime
            .spawn(async move { speech.release_model_hold(&hold) });
    }

    fn restart_speech(&self) -> BoxFuture<'static, ()> {
        let this = self.clone();
        let work = self.run(async move {
            if !this.ready.initialized() {
                return;
            }
            for whose in [For::Notes, For::Dictation, For::Annotate] {
                let _free = this.servers[whose as usize].write().await;
                if let Err(error) = this.speech.stop_server(Some(whose.server())).await {
                    tracing::warn!(%error, "could not stop a speech model");
                }
            }
        });
        Box::pin(async move {
            let _ = work.await;
        })
    }

    fn serve_text(&self, model: LlmModel) -> BoxFuture<'static, Result<Endpoint, LlmError>> {
        let text = self.text.clone();
        let work = self.run(async move { text.ensure_server(model).await });
        Box::pin(async move { work.await.map_err(LlmError::other)? })
    }

    fn stop_text(&self) -> BoxFuture<'static, ()> {
        let text = self.text.clone();
        let work = self.run(async move { text.stop_server().await });
        Box::pin(async move {
            let _ = work.await;
        })
    }

    fn unload_after(&self, time: Option<Duration>) {
        anlg_local_stt_engine::set_idle_unload(time);
    }

    fn use_proxy(&self, mode: ProxyMode) {
        if let Err(error) = anlg_file::set_proxy_mode(mode) {
            tracing::warn!(%error, "downloads do not use the proxy");
        }
    }

    fn forgive_devices(&self) {
        self.speech.forget_stt_gpu_failures();
    }

    fn found(&self) -> BoxFuture<'static, Vec<FoundSttModel>> {
        let speech = self.speech.clone();
        let work = self.run(async move { speech.find_cached_models().await });
        Box::pin(async move { work.await.ok().and_then(Result::ok).unwrap_or_default() })
    }

    fn adopt(&self, found: FoundSttModel) -> BoxFuture<'static, Result<(), String>> {
        let speech = self.speech.clone();
        let work = self.run(async move {
            let model = found.model.ok_or("not a model of the catalog")?;
            let adopted = speech.use_cached_model(&found.path, model).await;
            adopted.map_err(|error| error.to_string())
        });
        Box::pin(async move { work.await? })
    }

    fn inspect(&self, file: PathBuf) -> BoxFuture<'static, Result<CustomSttModelInfo, String>> {
        let speech = self.speech.clone();
        let work = self.runtime.spawn_blocking(move || {
            let read = speech.inspect_custom_model_path(&file.to_string_lossy());
            read.map_err(|error| error.to_string())
        });
        Box::pin(async move { work.await.map_err(|error| error.to_string())? })
    }

    fn close(&self) {
        self.text.shutdown_blocking();
    }
}
