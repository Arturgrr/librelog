//! Search by meaning on this computer: downloads the sentence model when
//! asked, indexes meetings in the background while the "Search by meaning"
//! setting is on, and answers searches.

mod part;
mod worker;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

pub use anlg_agent_access::{SemanticIndexStatus, SemanticSearchInput, SemanticSearchPage};
pub use anlg_model_downloader::DownloadStatus;
use anlg_model_downloader::{ModelDownloadManager, ModelDownloaderRuntime};
use anlg_text_embedding::Embedder;
pub use anlg_text_embedding::{MULTILINGUAL_E5_SMALL, ModelFile, ModelSpec};

use part::ModelPart;

/// What hears about the download and the index.
pub trait Host: Send + Sync + 'static {
    /// The download as one progress, its files weighted by size.
    fn download_progress(&self, status: DownloadStatus);
    fn index_progress(&self, indexing: bool, index: SemanticIndexStatus);
}

/// Makes the vectors of texts.
pub trait Embed: Send + 'static {
    fn query(&mut self, text: &str) -> Result<Vec<f32>, String>;
    fn passages(&mut self, texts: &[String]) -> Result<Vec<Vec<f32>>, String>;
}

impl Embed for Embedder {
    fn query(&mut self, text: &str) -> Result<Vec<f32>, String> {
        self.embed_query(text).map_err(|error| error.to_string())
    }

    fn passages(&mut self, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
        self.embed_passages(texts)
            .map_err(|error| error.to_string())
    }
}

/// Loads the model that is in a folder of models.
pub type Load =
    Arc<dyn Fn(&'static ModelSpec, &Path) -> Result<Box<dyn Embed>, String> + Send + Sync>;

pub fn load_model(spec: &'static ModelSpec, models_base: &Path) -> Result<Box<dyn Embed>, String> {
    Embedder::load(spec, models_base)
        .map(|embedder| Box::new(embedder) as Box<dyn Embed>)
        .map_err(|error| error.to_string())
}

pub struct Config {
    pub db: Arc<anlg_db_core::Db>,
    pub models_base: PathBuf,
    /// Folders of models of other apps, which are read and never changed.
    pub shared_models_bases: Vec<PathBuf>,
    pub model: &'static ModelSpec,
    pub load: Load,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub downloaded: bool,
    /// The model is of another app, and isn't deleted here.
    pub shared: bool,
    pub downloading: bool,
    pub indexing: bool,
    pub index: SemanticIndexStatus,
}

struct State {
    config: Config,
    host: Arc<dyn Host>,
    downloader: ModelDownloadManager<ModelPart>,
    /// Loaded on first use and dropped after a while unused, since it holds
    /// the model in memory.
    embedder: Mutex<(Option<Box<dyn Embed>>, Instant)>,
    wake: Arc<tokio::sync::Notify>,
    indexing: AtomicBool,
    /// Held while vectors are stored and while the model and index are
    /// deleted, so a meeting embedded meanwhile adds none after the delete.
    index_lock: tokio::sync::Mutex<()>,
}

#[derive(Clone)]
pub struct SemanticIndex(Arc<State>);

struct DownloadRuntime {
    models_base: PathBuf,
    model: &'static ModelSpec,
    progress: Mutex<Vec<u8>>,
    host: Arc<dyn Host>,
    wake: Arc<tokio::sync::Notify>,
}

impl ModelDownloaderRuntime<ModelPart> for DownloadRuntime {
    fn models_base(&self) -> Result<PathBuf, anlg_model_downloader::Error> {
        Ok(self.models_base.clone())
    }

    fn emit_progress(&self, part: &ModelPart, status: DownloadStatus) {
        let status = {
            let mut progress = self.progress.lock().unwrap_or_else(PoisonError::into_inner);
            progress[part.index] = match status {
                DownloadStatus::Downloading(percent) => percent,
                DownloadStatus::Completed => 100,
                DownloadStatus::Failed(_) => 0,
            };
            match status {
                DownloadStatus::Failed(message) => DownloadStatus::Failed(message),
                _ if self.model.is_downloaded(&self.models_base) => {
                    self.wake.notify_one();
                    DownloadStatus::Completed
                }
                _ => {
                    let done = ModelPart::all(self.model)
                        .map(|part| part.file().size_bytes * u64::from(progress[part.index]))
                        .sum::<u64>();
                    DownloadStatus::Downloading((done / self.model.size_bytes().max(1)) as u8)
                }
            }
        };
        self.host.download_progress(status);
    }
}

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

impl SemanticIndex {
    pub fn new(config: Config, host: Arc<dyn Host>) -> Self {
        let wake = Arc::new(tokio::sync::Notify::new());
        let downloader = ModelDownloadManager::new(Arc::new(DownloadRuntime {
            models_base: config.models_base.clone(),
            model: config.model,
            progress: Mutex::new(vec![0; config.model.files.len()]),
            host: host.clone(),
            wake: wake.clone(),
        }));
        Self(Arc::new(State {
            config,
            host,
            downloader,
            embedder: Mutex::new((None, Instant::now())),
            wake,
            indexing: AtomicBool::new(false),
            index_lock: tokio::sync::Mutex::new(()),
        }))
    }

    pub fn model(&self) -> &'static ModelSpec {
        self.0.config.model
    }

    fn pool(&self) -> &sqlx::SqlitePool {
        self.0.config.db.pool()
    }

    /// The folder of models that has all of this one.
    fn found_in(&self) -> Option<&Path> {
        let config = &self.0.config;
        std::iter::once(&config.models_base)
            .chain(&config.shared_models_bases)
            .find(|base| config.model.is_downloaded(base))
            .map(PathBuf::as_path)
    }

    pub fn is_downloaded(&self) -> bool {
        self.found_in().is_some()
    }

    async fn index_status(&self) -> Result<SemanticIndexStatus, String> {
        anlg_agent_access::semantic_index_status(self.pool(), self.model().id)
            .await
            .map_err(text)
    }

    pub async fn status(&self) -> Result<Status, String> {
        let mut downloading = false;
        for part in ModelPart::all(self.model()) {
            downloading |= self.0.downloader.is_downloading(&part).await;
        }
        let found = self.found_in();
        Ok(Status {
            downloaded: found.is_some(),
            shared: found.is_some_and(|base| base != self.0.config.models_base),
            downloading,
            indexing: self.0.indexing.load(Ordering::Relaxed),
            index: self.index_status().await?,
        })
    }

    pub async fn download(&self) -> Result<(), String> {
        let downloader = &self.0.downloader;
        for part in ModelPart::all(self.model()) {
            let downloaded = downloader.is_downloaded(&part).await.map_err(text)?;
            if !downloaded && !downloader.is_downloading(&part).await {
                downloader.download(&part).await.map_err(text)?;
            }
        }
        self.0.wake.notify_one();
        Ok(())
    }

    pub async fn cancel_download(&self) -> Result<(), String> {
        for part in ModelPart::all(self.model()) {
            let ended = self.0.downloader.cancel_download(&part).await;
            ended.map_err(text)?;
        }
        Ok(())
    }

    /// Removes the model and every stored vector.
    pub async fn delete(&self) -> Result<(), String> {
        let _indexing = self.0.index_lock.lock().await;
        self.unload_if_idle(Duration::ZERO);
        let downloader = &self.0.downloader;
        for part in ModelPart::all(self.model()) {
            downloader.cancel_download(&part).await.map_err(text)?;
            if downloader.is_downloaded(&part).await.map_err(text)? {
                downloader.delete(&part).await.map_err(text)?;
            }
        }
        anlg_agent_access::clear_semantic_index(self.pool())
            .await
            .map_err(text)
    }

    pub async fn search(&self, input: SemanticSearchInput) -> Result<SemanticSearchPage, String> {
        if !self.is_downloaded() {
            return Err("The search by meaning model is not downloaded".into());
        }
        let index = self.index_status().await?;
        let query = input.query.clone();
        let vector = self.embed(move |embedder| embedder.query(&query)).await?;
        let meetings =
            anlg_agent_access::semantic_search(self.pool(), self.model().id, &vector, &input)
                .await
                .map_err(text)?;
        Ok(SemanticSearchPage { meetings, index })
    }

    /// Runs on a blocking thread, so a search waits at most for one batch
    /// of indexing.
    async fn embed<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut dyn Embed) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        let this = self.clone();
        tokio::task::spawn_blocking(move || {
            let state = &this.0;
            let mut guard = state
                .embedder
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let (embedder, last_used) = &mut *guard;
            *last_used = Instant::now();
            let embedder = match embedder {
                Some(embedder) => embedder,
                empty => {
                    let base = this.found_in().ok_or("the model is not downloaded")?;
                    empty.insert((state.config.load)(state.config.model, base)?)
                }
            };
            work(embedder.as_mut())
        })
        .await
        .map_err(text)?
        .map_err(|error| format!("The search by meaning model could not run: {error}"))
    }

    fn unload_if_idle(&self, idle: Duration) {
        let mut guard = self
            .0
            .embedder
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if guard.1.elapsed() >= idle {
            guard.0 = None;
        }
    }
}
