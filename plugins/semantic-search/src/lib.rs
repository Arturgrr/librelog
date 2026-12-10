//! Search by meaning on this computer: downloads the sentence model when
//! asked, indexes meetings in the background while the "Search by meaning"
//! setting is on, and answers searches.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use anlg_model_downloader::{
    DownloadStatus, DownloadableModel, ModelDownloadManager, ModelDownloaderRuntime,
};
use anlg_text_embedding::{Embedder, MULTILINGUAL_E5_SMALL as MODEL, ModelFile};
use tauri::{Manager, Wry};
use tauri_specta::Event;

mod commands;
mod worker;

pub use anlg_agent_access::{SemanticIndexStatus, SemanticSearchInput, SemanticSearchPage};

const PLUGIN_NAME: &str = "semantic-search";

/// One file of the model, downloaded on its own.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ModelPart(usize);

impl ModelPart {
    pub(crate) fn all() -> impl Iterator<Item = Self> {
        (0..MODEL.files.len()).map(Self)
    }

    fn file(self) -> &'static ModelFile {
        &MODEL.files[self.0]
    }
}

impl DownloadableModel for ModelPart {
    fn download_key(&self) -> String {
        format!("semantic:{}/{}", MODEL.id, self.file().name)
    }

    fn download_url(&self) -> Option<String> {
        Some(self.file().url.to_string())
    }

    fn download_sha256(&self) -> Option<String> {
        Some(self.file().sha256.to_string())
    }

    fn download_size(&self) -> Option<u64> {
        Some(self.file().size_bytes)
    }

    fn download_destination(&self, models_base: &Path) -> PathBuf {
        MODEL.dir(models_base).join(self.file().name)
    }

    fn is_downloaded(&self, models_base: &Path) -> Result<bool, anlg_model_downloader::Error> {
        Ok(std::fs::metadata(self.download_destination(models_base))
            .is_ok_and(|meta| meta.is_file() && meta.len() == self.file().size_bytes))
    }

    fn finalize_download(
        &self,
        _downloaded_path: &Path,
        _models_base: &Path,
    ) -> Result<(), anlg_model_downloader::Error> {
        Ok(())
    }

    fn delete_downloaded(&self, models_base: &Path) -> Result<(), anlg_model_downloader::Error> {
        std::fs::remove_file(self.download_destination(models_base))
            .map_err(|error| anlg_model_downloader::Error::DeleteFailed(error.to_string()))
    }
}

/// The model download as one progress, its files weighted by size.
#[derive(Debug, Clone, serde::Serialize, specta::Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct SemanticDownloadProgress {
    pub status: DownloadStatus,
}

#[derive(Debug, Clone, serde::Serialize, specta::Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct SemanticIndexProgress {
    pub indexing: bool,
    pub index: SemanticIndexStatus,
}

#[derive(Debug, Clone, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SemanticStatus {
    pub model_name: String,
    pub model_size_bytes: u64,
    pub downloaded: bool,
    pub downloading: bool,
    pub indexing: bool,
    pub index: SemanticIndexStatus,
}

pub(crate) struct State {
    db: Arc<anlg_db_core::Db>,
    models_base: PathBuf,
    downloader: ModelDownloadManager<ModelPart>,
    embedder: SharedEmbedder,
    wake: Arc<tokio::sync::Notify>,
    indexing: Arc<AtomicBool>,
    /// Held while vectors are stored and while the model and index are
    /// deleted, so a meeting embedded meanwhile adds none after the delete.
    index_lock: tokio::sync::Mutex<()>,
}

/// Loaded on first use and dropped after a while unused, since it holds
/// the model in memory.
#[derive(Clone)]
pub(crate) struct SharedEmbedder {
    models_base: PathBuf,
    inner: Arc<Mutex<(Option<Embedder>, Instant)>>,
}

impl SharedEmbedder {
    fn new(models_base: PathBuf) -> Self {
        Self {
            models_base,
            inner: Arc::new(Mutex::new((None, Instant::now()))),
        }
    }

    /// Runs on a blocking thread, so a search waits at most for one batch
    /// of indexing.
    pub(crate) async fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Embedder) -> anlg_text_embedding::Result<T> + Send + 'static,
    ) -> Result<T, String> {
        let this = self.clone();
        tokio::task::spawn_blocking(move || {
            let mut guard = this.inner.lock().unwrap_or_else(PoisonError::into_inner);
            let (embedder, last_used) = &mut *guard;
            *last_used = Instant::now();
            let embedder = match embedder {
                Some(embedder) => embedder,
                empty => empty.insert(Embedder::load(&MODEL, &this.models_base)?),
            };
            work(embedder)
        })
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| format!("The search by meaning model could not run: {error}"))
    }

    pub(crate) fn unload_if_idle(&self, idle: std::time::Duration) {
        let mut guard = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        if guard.1.elapsed() >= idle {
            guard.0 = None;
        }
    }
}

struct DownloadRuntime<R: tauri::Runtime> {
    app: tauri::AppHandle<R>,
    models_base: PathBuf,
    progress: Mutex<Vec<u8>>,
    wake: Arc<tokio::sync::Notify>,
}

impl<R: tauri::Runtime> ModelDownloaderRuntime<ModelPart> for DownloadRuntime<R> {
    fn models_base(&self) -> Result<PathBuf, anlg_model_downloader::Error> {
        Ok(self.models_base.clone())
    }

    fn emit_progress(&self, part: &ModelPart, status: DownloadStatus) {
        let status = {
            let mut progress = self.progress.lock().unwrap_or_else(PoisonError::into_inner);
            match status {
                DownloadStatus::Downloading(percent) => progress[part.0] = percent,
                DownloadStatus::Completed => progress[part.0] = 100,
                DownloadStatus::Failed(_) => progress[part.0] = 0,
            }
            match status {
                DownloadStatus::Failed(message) => DownloadStatus::Failed(message),
                _ if MODEL.is_downloaded(&self.models_base) => {
                    self.wake.notify_one();
                    DownloadStatus::Completed
                }
                _ => {
                    let done = ModelPart::all()
                        .map(|part| part.file().size_bytes * u64::from(progress[part.0]))
                        .sum::<u64>();
                    DownloadStatus::Downloading((done / MODEL.size_bytes().max(1)) as u8)
                }
            }
        };
        let _ = SemanticDownloadProgress { status }.emit(&self.app);
    }
}

fn make_specta_builder<R: tauri::Runtime>() -> tauri_specta::Builder<R> {
    tauri_specta::Builder::<R>::new()
        .plugin_name(PLUGIN_NAME)
        .commands(tauri_specta::collect_commands![
            commands::status::<Wry>,
            commands::download_model::<Wry>,
            commands::cancel_download::<Wry>,
            commands::delete_model::<Wry>,
            commands::search::<Wry>,
        ])
        .events(tauri_specta::collect_events![
            SemanticDownloadProgress,
            SemanticIndexProgress,
        ])
        .error_handling(tauri_specta::ErrorHandlingMode::Result)
}

/// `models_base` is the `models` folder beside the database, where the CLI
/// also finds the model.
pub fn init<R: tauri::Runtime>(
    db: Arc<anlg_db_core::Db>,
    models_base: PathBuf,
) -> tauri::plugin::TauriPlugin<R> {
    let specta_builder = make_specta_builder();

    tauri::plugin::Builder::new(PLUGIN_NAME)
        .invoke_handler(specta_builder.invoke_handler())
        .setup(move |app, _api| {
            specta_builder.mount_events(app);
            let wake = Arc::new(tokio::sync::Notify::new());
            let downloader = ModelDownloadManager::new(Arc::new(DownloadRuntime {
                app: app.clone(),
                models_base: models_base.clone(),
                progress: Mutex::new(vec![0; MODEL.files.len()]),
                wake: wake.clone(),
            }));
            app.manage(State {
                db,
                embedder: SharedEmbedder::new(models_base.clone()),
                models_base,
                downloader,
                wake,
                indexing: Arc::default(),
                index_lock: tokio::sync::Mutex::new(()),
            });
            worker::spawn(app.clone());
            Ok(())
        })
        .build()
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn export_types() {
        const OUTPUT_FILE: &str = "./js/bindings.gen.ts";

        make_specta_builder::<tauri::Wry>()
            .export(
                specta_typescript::Typescript::default()
                    .formatter(specta_typescript::formatter::prettier)
                    .bigint(specta_typescript::BigIntExportBehavior::Number),
                OUTPUT_FILE,
            )
            .unwrap();

        let content = std::fs::read_to_string(OUTPUT_FILE).unwrap();
        std::fs::write(OUTPUT_FILE, format!("// @ts-nocheck\n{content}")).unwrap();
    }
}
