use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anlg_model_downloader::{
    DownloadStatus, DownloadableModel, ModelDownloadManager, ModelDownloaderRuntime,
};
use futures_util::future::BoxFuture;

use crate::{
    Admission, Endpoint, LaunchRequest, LlmError, LlmErrorKind, LlmModel, ServerConfig,
    ServerManager, ServerState, admission, binary,
};

/// A partial model download untouched this long is deleted at start.
const STALE_PART_AGE: Duration = Duration::from_secs(7 * 24 * 60 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum UnavailableReason {
    /// Built-in models ship only in the macOS Apple silicon build outside
    /// the App Store and the Linux and Windows x86-64 builds.
    UnsupportedPlatform,
    /// The Linux and Windows server needs AVX2, FMA, F16C and BMI2.
    UnsupportedCpu,
    /// The build has no llama-server next to the app.
    MissingBinary,
}

#[derive(Debug, Clone, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeStatus {
    pub available: bool,
    pub reason: Option<UnavailableReason>,
    pub total_memory_bytes: u64,
}

#[derive(Debug, Clone, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LlmModelLicense {
    pub name: String,
    pub url: String,
    pub attribution: String,
}

#[derive(Debug, Clone, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LlmModelEntry {
    pub id: LlmModel,
    pub display_name: String,
    pub size_bytes: u64,
    /// The context length the model declares.
    pub context_length: u32,
    pub license: LlmModelLicense,
    pub source_url: String,
    pub downloaded: bool,
    pub downloading: bool,
    /// Whether it fits this computer, and the context it would run with.
    pub admission: Admission,
    /// The model Settings recommends for this computer's memory.
    pub best: bool,
    /// The model onboarding offers.
    pub default: bool,
}

/// The app around the models: what they may do now and who hears of them.
pub trait Host: Send + Sync + 'static {
    fn progress(&self, model: LlmModel, status: DownloadStatus);

    fn server_changed(&self, state: &ServerState);

    /// Whether a meeting is being recorded, or its recording transcribed;
    /// small-memory Macs do not load a model then.
    fn capture_active(&self) -> BoxFuture<'_, bool>;

    /// Whether the person or an administrator turned intelligence off.
    fn intelligence_disabled(&self) -> BoxFuture<'_, Result<bool, String>>;

    /// Settings › Intelligence's experimental `local_llm_speculative`; off
    /// when unset or unreadable, since it changes how the server runs.
    fn speculative(&self) -> BoxFuture<'_, bool>;
}

/// Where the models and the server keep their files.
pub struct Config {
    pub models_base: PathBuf,
    /// The folders of other apps' models: used, and never changed.
    pub shared_models_bases: Vec<PathBuf>,
    pub state_dir: PathBuf,
}

struct Downloads {
    host: Arc<dyn Host>,
    models_base: PathBuf,
}

impl ModelDownloaderRuntime<LlmModel> for Downloads {
    fn models_base(&self) -> Result<PathBuf, anlg_model_downloader::Error> {
        Ok(self.models_base.clone())
    }

    fn emit_progress(&self, model: &LlmModel, status: DownloadStatus) {
        self.host.progress(*model, status);
    }
}

/// The language models that run on this computer: their downloads and the
/// server that runs one of them.
#[derive(Clone)]
pub struct LocalLlm {
    host: Arc<dyn Host>,
    config: Arc<Config>,
    downloader: ModelDownloadManager<LlmModel>,
    server: Result<ServerManager, UnavailableReason>,
}

impl LocalLlm {
    pub fn new(config: Config, host: Arc<dyn Host>) -> Self {
        let server = binary::resolve().map(|binary| {
            let mut server = ServerConfig::new(binary, config.state_dir.clone());
            // Linux and Windows GPUs run through Vulkan, whose drivers
            // vary; Metal is part of macOS.
            server.cpu_fallback = cfg!(any(target_os = "linux", target_os = "windows"));
            server.cpu_only = !binary::vulkan_loader_present();
            let host = host.clone();
            ServerManager::new(server, move |state| host.server_changed(state))
        });
        if let Err(reason) = &server {
            tracing::info!(?reason, "built_in_models_unavailable");
        }
        Self {
            downloader: ModelDownloadManager::new(Arc::new(Downloads {
                host: host.clone(),
                models_base: config.models_base.clone(),
            })),
            host,
            config: Arc::new(config),
            server,
        }
    }

    /// Clears what an earlier run left behind: its server and the downloads
    /// that were abandoned. Has to come before the first download.
    pub async fn clean_up(&self) {
        let parts = self.models_dir();
        let parts = tokio::task::spawn_blocking(move || {
            anlg_model_downloader::remove_stale_parts(&parts, STALE_PART_AGE)
        });
        if let Ok(server) = &self.server {
            server.reap_stale().await;
        }
        let _ = parts.await;
    }

    /// Stops the server as the app closes.
    pub fn shutdown_blocking(&self) {
        if let Ok(server) = &self.server {
            server.shutdown_blocking();
        }
    }

    fn server(&self) -> Result<ServerManager, LlmError> {
        self.server.clone().map_err(|_| {
            LlmError::new(
                LlmErrorKind::Unavailable,
                "Built-in models are not available in this build.",
            )
        })
    }

    pub fn runtime_status(&self) -> RuntimeStatus {
        let reason = self.server.as_ref().err().copied();
        RuntimeStatus {
            available: reason.is_none(),
            reason,
            total_memory_bytes: admission::total_memory_bytes(),
        }
    }

    pub fn models_dir(&self) -> PathBuf {
        self.models_base().join("llm")
    }

    /// The models as a computer with this memory sees them, before looking at
    /// which ones are there.
    pub fn entries(total_memory: u64) -> Vec<LlmModelEntry> {
        let best = admission::best_for(total_memory);
        let entry = |model: LlmModel| {
            let info = model.info();
            LlmModelEntry {
                id: model,
                display_name: info.display_name.to_string(),
                size_bytes: info.artifact.bytes,
                context_length: info.context_length,
                license: LlmModelLicense {
                    name: info.license.name.to_string(),
                    url: info.license.url.to_string(),
                    attribution: info.license.attribution.to_string(),
                },
                source_url: info.artifact.source_url(),
                downloaded: false,
                downloading: false,
                admission: admission::admit(model, total_memory),
                best: best == Some(model),
                default: model == LlmModel::DEFAULT,
            }
        };
        LlmModel::ALL.iter().copied().map(entry).collect()
    }

    pub async fn list_models(&self) -> Vec<LlmModelEntry> {
        let mut entries = Self::entries(admission::total_memory_bytes());
        for entry in &mut entries {
            entry.downloaded = self.is_downloaded(entry.id).await;
            entry.downloading = self.downloader.is_downloading(&entry.id).await;
        }
        entries
    }

    fn models_base(&self) -> &Path {
        &self.config.models_base
    }

    fn shared_file(&self, model: LlmModel) -> Option<PathBuf> {
        let bases = self.config.shared_models_bases.iter();
        bases
            .filter(|base| model.is_downloaded(base).unwrap_or(false))
            .map(|base| base.join(model.relative_path()))
            .next()
    }

    /// Whether the only copy of `model` is another app's, which is used and
    /// can't be deleted from here.
    pub fn is_shared(&self, model: LlmModel) -> bool {
        !model.is_downloaded(self.models_base()).unwrap_or(false)
            && self.shared_file(model).is_some()
    }

    pub async fn is_downloaded(&self, model: LlmModel) -> bool {
        self.downloader.is_downloaded(&model).await.unwrap_or(false)
            || self.shared_file(model).is_some()
    }

    pub async fn download_model(&self, model: LlmModel) -> Result<(), LlmError> {
        self.server()?;
        self.ensure_intelligence_enabled().await?;
        Ok(self.downloader.download(&model).await?)
    }

    pub async fn cancel_download(&self, model: LlmModel) -> Result<bool, LlmError> {
        Ok(self.downloader.cancel_download(&model).await?)
    }

    pub async fn is_model_downloading(&self, model: LlmModel) -> bool {
        self.downloader.is_downloading(&model).await
    }

    pub async fn delete_model(&self, model: LlmModel) -> Result<(), LlmError> {
        if self.is_shared(model) {
            return Err(LlmError::other(
                "Another Librelog downloaded this model. Delete it there.",
            ));
        }
        if let Ok(server) = self.server()
            && server_model(&server.state()) == Some(model.as_str())
        {
            server.stop().await;
        }
        Ok(self.downloader.delete(&model).await?)
    }

    /// Starts the server with `model` unless it already runs it, after the
    /// checks a request must pass: the platform, the managed intelligence
    /// switch, the download, memory, and a recording (or its after-meeting
    /// transcription) on a small Mac.
    pub async fn ensure_server(&self, model: LlmModel) -> Result<Endpoint, LlmError> {
        let server = self.server()?;
        self.ensure_intelligence_enabled().await?;
        if !self.is_downloaded(model).await {
            return Err(LlmError::new(
                LlmErrorKind::NotDownloaded,
                format!("{} is not downloaded.", model.info().display_name),
            ));
        }

        let total_memory = admission::total_memory_bytes();
        let admission = admission::admit(model, total_memory);
        let Some(context) = admission.context else {
            return Err(LlmError::new(
                LlmErrorKind::TooLarge,
                format!(
                    "{} needs about {:.1} GB of memory; this computer has {:.1} GB.",
                    model.info().display_name,
                    admission.estimate_bytes as f64 / 1e9,
                    total_memory as f64 / 1e9
                ),
            ));
        };

        // A model already loaded keeps serving; only loading one waits for
        // the recording and its transcription to end.
        let loaded = matches!(
            server.state(),
            ServerState::Ready { model: ref running, context: ready } if running == model.as_str() && ready == context
        );
        if !loaded
            && total_memory <= admission::SMALL_MEMORY_BYTES
            && self.host.capture_active().await
        {
            return Err(LlmError::new(
                LlmErrorKind::CaptureActive,
                "This Mac needs its memory for transcription while it records and transcribes a meeting. The built-in model starts once that is done.",
            ));
        }

        let own = self.models_base().join(model.relative_path());
        let model_path = if own.is_file() {
            own
        } else {
            self.shared_file(model).unwrap_or(own)
        };
        let speculative = self.host.speculative().await;
        Ok(server
            .ensure(LaunchRequest {
                model: model.as_str().to_string(),
                model_path,
                context,
                speculative,
            })
            .await?)
    }

    pub async fn stop_server(&self) {
        if let Ok(server) = self.server() {
            server.stop().await;
        }
    }

    pub fn server_state(&self) -> ServerState {
        self.server()
            .map(|server| server.state())
            .unwrap_or(ServerState::Stopped)
    }

    async fn ensure_intelligence_enabled(&self) -> Result<(), LlmError> {
        let disabled = self.host.intelligence_disabled().await.map_err(|error| {
            LlmError::other(format!("Could not read the intelligence setting: {error}"))
        })?;
        if disabled {
            return Err(LlmError::new(
                LlmErrorKind::IntelligenceDisabled,
                "Intelligence is turned off by your organization.",
            ));
        }
        Ok(())
    }
}

fn server_model(state: &ServerState) -> Option<&str> {
    match state {
        ServerState::Starting { model }
        | ServerState::Ready { model, .. }
        | ServerState::Failed { model, .. } => Some(model),
        ServerState::Stopped => None,
    }
}
