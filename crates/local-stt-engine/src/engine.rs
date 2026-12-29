use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use anlg_model_downloader::{DownloadStatus, ModelDownloadManager, ModelDownloaderRuntime};
use futures_util::future::BoxFuture;
use ractor::{ActorCell, ActorProcessingErr};
#[cfg(feature = "gguf")]
use ractor::{ActorRef, call_t, registry};

#[cfg(feature = "gguf")]
use crate::server::internal;
use crate::{
    download_pollers::{DownloadPoller, DownloadPollers},
    hold::{HoldUpdate, Holds},
    model::LocalModel,
    server::{ServerInfo, ServerStatus, ServerType, supervisor},
};

/// The app around the engine: where its models are and who hears of them.
pub trait Host: Send + Sync + 'static {
    /// The folder of this app's models, `stt` among them.
    fn models_base(&self) -> PathBuf;

    /// The folders of other apps' models: used, and never changed.
    fn shared_models_bases(&self) -> Vec<PathBuf> {
        Vec::new()
    }

    /// Whether another app uses the models that Soniqo keeps for the whole
    /// computer, which are then not deleted from here.
    fn shares_system_models(&self) -> bool {
        false
    }

    fn progress(&self, model: &LocalModel, status: DownloadStatus);

    /// The `local_stt_device` setting as it is stored, in JSON.
    fn stored_device(&self) -> BoxFuture<'_, Option<String>>;
}

struct Downloads(Arc<dyn Host>);

impl ModelDownloaderRuntime<LocalModel> for Downloads {
    fn models_base(&self) -> Result<PathBuf, anlg_model_downloader::Error> {
        Ok(self.0.models_base())
    }

    fn emit_progress(&self, model: &LocalModel, status: DownloadStatus) {
        self.0.progress(model, status);
    }
}

/// Transcription on this computer: the models, their downloads and the servers
/// that run them.
#[derive(Clone)]
pub struct LocalStt {
    host: Arc<dyn Host>,
    downloader: ModelDownloadManager<LocalModel>,
    download_pollers: DownloadPollers,
    supervisor: Arc<Mutex<Option<supervisor::SupervisorRef>>>,
    holds: Arc<Mutex<Holds>>,
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

impl LocalStt {
    pub fn new(host: Arc<dyn Host>) -> Self {
        Self {
            downloader: ModelDownloadManager::new(Arc::new(Downloads(host.clone()))),
            host,
            download_pollers: DownloadPollers::default(),
            supervisor: Arc::default(),
            holds: Arc::default(),
        }
    }

    /// Gets ready to run servers, which stop with `parent`. Models can be
    /// listed and downloaded before.
    pub async fn start(&self, parent: Option<ActorCell>) -> Result<(), ActorProcessingErr> {
        let (supervisor, _) = supervisor::spawn_stt_supervisor(parent).await?;
        *lock(&self.supervisor) = Some(supervisor);
        Ok(())
    }

    fn ensure_stt_model(model: &LocalModel) -> Result<(), crate::Error> {
        if is_model_available(model) {
            Ok(())
        } else {
            Err(crate::Error::UnsupportedPlatform)
        }
    }

    /// Applies the `local_stt_device` setting (Settings › Speech engine) before
    /// a model loads, and says whether it changed. The app stores it in
    /// `app_settings` as a JSON string; no row means Auto.
    async fn apply_stored_device_preference(&self) -> bool {
        #[cfg(feature = "gguf")]
        {
            let (stored, gpu) = self.device_preference().await;
            let changed = anlg_transcribe_gguf::device_preference() != stored
                || anlg_transcribe_gguf::chosen_gpu() != gpu;
            anlg_transcribe_gguf::set_device_preference(stored);
            anlg_transcribe_gguf::set_chosen_gpu(gpu);
            changed
        }
        #[cfg(not(feature = "gguf"))]
        false
    }

    /// The models this build runs here, with the file each one downloads as.
    pub async fn supported_models(&self) -> Vec<crate::SttModelInfo> {
        self.prefer_lighter_models_on_cpu().await;
        let mut bases = vec![self.host.models_base()];
        bases.extend(self.host.shared_models_bases());
        crate::SUPPORTED_MODELS
            .iter()
            .filter(|model| is_model_available(model))
            .map(|model| {
                let mut info = crate::stt_model_info(model);
                if let LocalModel::Gguf(model) = model
                    && let Some(artifact) =
                        bases.iter().find_map(|base| model.installed_artifact(base))
                {
                    info.size_bytes = Some(artifact.bytes);
                    info.source_url = Some(artifact.source_url());
                    info.lighter = model.light_artifact() == Some(artifact);
                }
                info
            })
            .collect()
    }

    /// Downloads take the lighter Q4 files where transcription runs on the
    /// CPU. Only on x86_64: an ARM CPU reads Q8_0 faster than Q4_K_M.
    async fn prefer_lighter_models_on_cpu(&self) {
        #[cfg(all(feature = "gguf", target_arch = "x86_64"))]
        {
            let (preference, _) = self.device_preference().await;
            let light = match preference {
                crate::SttDevicePreference::Cpu => true,
                crate::SttDevicePreference::Gpu => false,
                crate::SttDevicePreference::Auto => {
                    self.list_stt_devices().await.is_ok_and(|devices| {
                        !devices.iter().any(|device| {
                            device.kind == crate::SttDeviceKind::Gpu && !device.failed
                        })
                    })
                }
            };
            anlg_gguf_model::set_prefer_light(light);
        }
    }

    /// Where a downloaded GGUF or whisper.cpp catalog model lives.
    fn model_file(&self, model: &LocalModel) -> Option<PathBuf> {
        model_file_in(&self.host.models_base(), model).or_else(|| self.shared_file(model))
    }

    fn shared_file(&self, model: &LocalModel) -> Option<PathBuf> {
        let bases = self.host.shared_models_bases();
        bases.iter().find_map(|base| model_file_in(base, model))
    }

    /// Whether the only copy of `model` is another app's, which is used and
    /// can't be deleted from here.
    pub fn is_shared(&self, model: &LocalModel) -> bool {
        match model {
            LocalModel::Soniqo(_) => self.host.shares_system_models(),
            LocalModel::AppleSpeech(_) => false,
            _ => {
                model_file_in(&self.host.models_base(), model).is_none()
                    && self.shared_file(model).is_some()
            }
        }
    }

    #[cfg(feature = "gguf")]
    async fn device_preference(&self) -> (crate::SttDevicePreference, Option<String>) {
        parse_device_preference(self.host.stored_device().await.as_deref())
    }

    pub fn models_dir(&self) -> PathBuf {
        self.host.models_base().join("stt")
    }

    pub async fn soniqo_model_dir(&self, model: &LocalModel) -> Result<PathBuf, crate::Error> {
        match model {
            LocalModel::Soniqo(model) => {
                let model = *model;
                run_soniqo_blocking(
                    move || anlg_transcribe_soniqo::model_cache_dir(model),
                    crate::Error::ServerStartFailed,
                )
                .await
            }
            _ => Err(crate::Error::UnsupportedModelType),
        }
    }

    fn supervisor(&self) -> Result<supervisor::SupervisorRef, crate::Error> {
        lock(&self.supervisor)
            .clone()
            .ok_or(crate::Error::SupervisorNotFound)
    }

    /// Starts loading `model` and keeps it loaded for `hold` at most (see
    /// [`crate::hold`]); the hold's id, or `None` when nothing is held.
    pub async fn hold_model(
        &self,
        model: Option<LocalModel>,
        hold: std::time::Duration,
    ) -> Result<Option<String>, crate::Error> {
        let held = match model {
            Some(LocalModel::Soniqo(model)) => {
                if soniqo_download_state(model).await?.status != "ready" {
                    return Ok(None);
                }
                crate::hold::Held::Soniqo(model)
            }
            Some(LocalModel::AppleSpeech(_)) => return Ok(None),
            #[cfg(feature = "gguf")]
            model => {
                let server_type = match &model {
                    Some(model) => serving(model).await.map(|(server_type, _)| server_type),
                    None => server_health(ServerType::Internal)
                        .await
                        .map(|_| ServerType::Internal),
                };
                let Some(server_type) = server_type else {
                    return Ok(None);
                };
                crate::hold::Held::Internal(server_type)
            }
            #[cfg(not(feature = "gguf"))]
            _ => return Ok(None),
        };
        let added = lock(&self.holds).add(held, hold, std::time::Instant::now());
        let Some((id, update)) = added else {
            return Ok(None);
        };
        apply_hold(update);
        Ok(Some(id))
    }

    /// Ends a hold from [`Self::hold_model`]; an unknown one is fine.
    pub fn release_model_hold(&self, id: &str) {
        let released = lock(&self.holds).remove(id, std::time::Instant::now());
        if let Some(update) = released {
            apply_hold(update);
        }
    }

    pub async fn is_model_downloaded(&self, model: &LocalModel) -> Result<bool, crate::Error> {
        Self::ensure_stt_model(model)?;

        if let LocalModel::Soniqo(model) = model {
            return Ok(soniqo_download_state(*model).await?.status == "ready");
        }

        if matches!(model, LocalModel::AppleSpeech(_)) {
            return Ok(apple_speech_download_state().await?.status == "ready");
        }

        Ok(self.downloader.is_downloaded(model).await? || self.shared_file(model).is_some())
    }

    fn ensure_custom_model_supported() -> Result<(), crate::Error> {
        if runs_model_files() {
            Ok(())
        } else {
            Err(crate::Error::UnsupportedPlatform)
        }
    }

    /// The speech model files in the Hugging Face hub cache.
    pub async fn find_cached_models(&self) -> Result<Vec<crate::FoundSttModel>, crate::Error> {
        Self::ensure_custom_model_supported()?;
        let hub = crate::found_models::hub_dir(|name| std::env::var_os(name), dirs::home_dir());
        tokio::task::spawn_blocking(move || {
            hub.map(|hub| crate::found_models::scan(&hub))
                .unwrap_or_default()
        })
        .await
        .map_err(|error| crate::Error::InvalidModelPath(error.to_string()))
    }

    /// Makes a found file the catalog `model`, once it matches its SHA-256.
    pub async fn use_cached_model(
        &self,
        path: &str,
        model: anlg_gguf_model::GgufModel,
    ) -> Result<(), crate::Error> {
        let local = LocalModel::Gguf(model);
        Self::ensure_stt_model(&local)?;
        let models_base = self.host.models_base();
        let source = PathBuf::from(path);
        tokio::task::spawn_blocking(move || {
            crate::found_models::import(&source, model, &models_base)
        })
        .await
        .map_err(|error| crate::Error::InvalidModelPath(error.to_string()))?
    }

    /// Loads `model` on the CPU, apart from the server, to transcribe short stretches of speech
    /// in `languages` as they come: what the wake word listens with.
    pub async fn load_listener(
        &self,
        model: &str,
        languages: Vec<String>,
    ) -> Result<impl FnMut(&[f32]) -> Result<String, String> + Send + use<>, crate::Error> {
        let model = LocalModel::Gguf(
            serde_json::from_value(model.into()).map_err(|_| crate::Error::UnsupportedModelType)?,
        );
        Self::ensure_stt_model(&model)?;
        let path = self
            .model_file(&model)
            .ok_or(crate::Error::UnsupportedModelType)?;
        if !path.is_file() {
            return Err(crate::Error::ModelNotDownloaded);
        }

        #[cfg(feature = "gguf")]
        {
            let LocalModel::Gguf(catalog) = model else {
                return Err(crate::Error::UnsupportedModelType);
            };
            let mut engine = tokio::task::spawn_blocking(move || {
                anlg_transcribe_gguf::Engine::load(
                    &path,
                    &anlg_transcribe_gguf::LoadOptions {
                        catalog: Some(catalog),
                        device: anlg_transcribe_gguf::DevicePreference::Cpu,
                    },
                )
            })
            .await
            .map_err(|error| crate::Error::ModelLoadFailed(error.to_string()))?
            .map_err(|error| crate::Error::ModelLoadFailed(error.to_string()))?;
            let request = anlg_transcribe_gguf::Request {
                languages,
                ..Default::default()
            };
            Ok(move |samples: &[f32]| {
                engine
                    .transcribe(samples, &request)
                    .map(|heard| heard.text)
                    .map_err(|error| error.to_string())
            })
        }

        #[cfg(not(feature = "gguf"))]
        {
            let _ = languages;
            Err::<fn(&[f32]) -> Result<String, String>, _>(crate::Error::UnsupportedPlatform)
        }
    }

    pub fn inspect_custom_model_path(
        &self,
        path: &str,
    ) -> Result<crate::CustomSttModelInfo, crate::Error> {
        Self::ensure_custom_model_supported()?;
        crate::custom_model::inspect_custom_model_path(path).map(|(_, info)| info)
    }

    #[tracing::instrument(skip_all)]
    pub async fn start_server_for_path(&self, path: &str) -> Result<String, crate::Error> {
        self.serve_file(ServerType::Internal, path).await
    }

    /// Serves a file of the person's own in the place of one feature, and gives
    /// its address.
    pub async fn serve_file(
        &self,
        server_type: ServerType,
        path: &str,
    ) -> Result<String, crate::Error> {
        #[cfg(not(feature = "gguf"))]
        let _ = server_type;
        Self::ensure_custom_model_supported()?;
        let (_model_path, _) = crate::custom_model::inspect_custom_model_path(path)?;
        let _device_changed = self.apply_stored_device_preference().await;

        #[cfg(feature = "gguf")]
        {
            let canonical_path = _model_path.to_string_lossy().into_owned();
            if let Some(info) = server_health(server_type).await
                && !_device_changed
                && info.custom_model_path.as_deref() == Some(canonical_path.as_str())
            {
                return info.url.ok_or_else(|| {
                    crate::Error::ServerStartFailed("missing_health_url".to_string())
                });
            }

            // Loading is the only full check of a picked file; the server
            // keeps the loaded model.
            let probe_path = _model_path.clone();
            let engine = tokio::task::spawn_blocking(move || {
                anlg_transcribe_gguf::Engine::load(
                    &probe_path,
                    &anlg_transcribe_gguf::LoadOptions {
                        catalog: None,
                        device: anlg_transcribe_gguf::device_preference(),
                    },
                )
                .map_err(|error| crate::Error::ModelLoadFailed(error.to_string()))
            })
            .await
            .map_err(|error| crate::Error::ModelLoadFailed(error.to_string()))??;

            let supervisor = self.supervisor()?;
            supervisor::stop_stt_server(&supervisor, server_type)
                .await
                .map_err(|error| crate::Error::ServerStopFailed(error.to_string()))?;

            start_internal_server(
                &supervisor,
                server_type,
                _model_path,
                None,
                Some(Box::new(engine)),
            )
            .await
        }

        #[cfg(not(feature = "gguf"))]
        Err(crate::Error::UnsupportedPlatform)
    }

    #[tracing::instrument(skip_all)]
    pub async fn start_server(&self, model: LocalModel) -> Result<String, crate::Error> {
        self.serve(ServerType::Internal, model).await
    }

    /// Serves `model` in the place of one feature, and gives its address.
    pub async fn serve(
        &self,
        server_type: ServerType,
        model: LocalModel,
    ) -> Result<String, crate::Error> {
        Self::ensure_stt_model(&model)?;

        if let LocalModel::Soniqo(soniqo_model) = model {
            if soniqo_download_state(soniqo_model).await?.status != "ready" {
                return Err(crate::Error::ModelNotDownloaded);
            }

            let supervisor = self.supervisor()?;
            supervisor::stop_stt_server(&supervisor, server_type)
                .await
                .map_err(|e| crate::Error::ServerStopFailed(e.to_string()))?;

            return Ok(anlg_transcribe_soniqo::LOCAL_BASE_URL.to_string());
        }

        // Apple Speech runs in a system daemon, so there is no server to spawn — only
        // the locale reservation macOS requires before a session can start.
        if matches!(model, LocalModel::AppleSpeech(_)) {
            if apple_speech_download_state().await?.status != "ready" {
                return Err(crate::Error::ModelNotDownloaded);
            }

            let supervisor = self.supervisor()?;
            supervisor::stop_stt_server(&supervisor, server_type)
                .await
                .map_err(|e| crate::Error::ServerStopFailed(e.to_string()))?;

            return Ok(anlg_transcribe_speechanalyzer::LOCAL_BASE_URL.to_string());
        }

        self.serve_model(server_type, model).await
    }

    /// The address of `server_type`, while it serves `model` on the device that
    /// is set.
    pub async fn address_in(&self, server_type: ServerType, model: &LocalModel) -> Option<String> {
        #[cfg(feature = "gguf")]
        {
            let (device, gpu) = self.device_preference().await;
            if anlg_transcribe_gguf::device_preference() != device
                || anlg_transcribe_gguf::chosen_gpu() != gpu
            {
                return None;
            }
            let info = server_health(server_type).await?;
            info.url.filter(|_| info.model.as_ref() == Some(model))
        }
        #[cfg(not(feature = "gguf"))]
        {
            let _ = (server_type, model);
            None
        }
    }

    /// Serves `model` to one feature, beside the model of the others: the
    /// engines that are part of the app or the system need no server, so only
    /// a model file starts one.
    #[tracing::instrument(skip_all)]
    pub async fn start_feature_server(
        &self,
        server_type: ServerType,
        model: LocalModel,
    ) -> Result<(), crate::Error> {
        Self::ensure_stt_model(&model)?;
        if matches!(model, LocalModel::Soniqo(_) | LocalModel::AppleSpeech(_)) {
            self.stop_server(Some(server_type)).await?;
            return Ok(());
        }
        self.serve_model(server_type, model).await.map(|_| ())
    }

    async fn serve_model(
        &self,
        server_type: ServerType,
        model: LocalModel,
    ) -> Result<String, crate::Error> {
        // GGUF files, and whisper.cpp files, which transcribe.cpp loads too.
        if !matches!(model, LocalModel::Whisper(_) | LocalModel::Gguf(_)) {
            return Err(crate::Error::UnsupportedModelType);
        }
        let Some(model_path) = self.model_file(&model) else {
            return Err(crate::Error::ModelNotDownloaded);
        };
        if !model_path.is_file() {
            return Err(crate::Error::ModelNotDownloaded);
        }
        let device_changed = self.apply_stored_device_preference().await;

        #[cfg(feature = "gguf")]
        let current_info = server_health(server_type).await;
        #[cfg(not(feature = "gguf"))]
        let current_info: Option<ServerInfo> = None;

        if let Some(info) = current_info.as_ref()
            && !device_changed
            && info.model.as_ref() == Some(&model)
        {
            if let Some(url) = info.url.clone() {
                return Ok(url);
            }

            return Err(crate::Error::ServerStartFailed(
                "missing_health_url".to_string(),
            ));
        }

        let supervisor = self.supervisor()?;

        supervisor::stop_stt_server(&supervisor, server_type)
            .await
            .map_err(|e| crate::Error::ServerStopFailed(e.to_string()))?;

        #[cfg(feature = "gguf")]
        {
            start_internal_server(&supervisor, server_type, model_path, Some(model), None).await
        }
        #[cfg(not(feature = "gguf"))]
        {
            let _ = model_path;
            Err(crate::Error::UnsupportedModelType)
        }
    }

    #[tracing::instrument(skip_all)]
    pub async fn stop_server(&self, server_type: Option<ServerType>) -> Result<bool, crate::Error> {
        let supervisor = self.supervisor()?;

        match server_type {
            Some(t) => {
                supervisor::stop_stt_server(&supervisor, t)
                    .await
                    .map_err(|e| crate::Error::ServerStopFailed(e.to_string()))?;
                Ok(true)
            }
            None => {
                supervisor::stop_all_stt_servers(&supervisor)
                    .await
                    .map_err(|e| crate::Error::ServerStopFailed(e.to_string()))?;
                Ok(true)
            }
        }
    }

    #[tracing::instrument(skip_all)]
    pub async fn get_server_for_model(
        &self,
        model: &LocalModel,
    ) -> Result<Option<ServerInfo>, crate::Error> {
        Self::ensure_stt_model(model)?;

        if let LocalModel::Soniqo(soniqo_model) = model {
            let state = soniqo_download_state(*soniqo_model).await?;
            let downloaded = state.status == "ready";
            let downloading = state.status == "downloading";

            return Ok(Some(ServerInfo {
                url: downloaded.then(|| anlg_transcribe_soniqo::LOCAL_BASE_URL.to_string()),
                status: if downloaded {
                    ServerStatus::Ready
                } else if downloading {
                    ServerStatus::Loading
                } else {
                    ServerStatus::Unreachable
                },
                model: Some(model.clone()),
                custom_model_path: None,
            }));
        }

        if matches!(model, LocalModel::AppleSpeech(_)) {
            let state = apple_speech_download_state().await?;
            let ready = state.status == "ready";

            return Ok(Some(ServerInfo {
                url: ready.then(|| anlg_transcribe_speechanalyzer::LOCAL_BASE_URL.to_string()),
                status: if ready {
                    ServerStatus::Ready
                } else if state.status == "downloading" {
                    ServerStatus::Loading
                } else {
                    ServerStatus::Unreachable
                },
                model: Some(model.clone()),
                custom_model_path: None,
            }));
        }

        if !matches!(model, LocalModel::Whisper(_) | LocalModel::Gguf(_)) {
            return Err(crate::Error::UnsupportedModelType);
        }

        #[cfg(feature = "gguf")]
        let info = serving(model).await.map(|(_, info)| info);
        #[cfg(not(feature = "gguf"))]
        let info = None;

        Ok(info)
    }

    #[tracing::instrument(skip_all)]
    pub async fn get_servers(&self) -> Result<HashMap<ServerType, ServerInfo>, crate::Error> {
        #[cfg(feature = "gguf")]
        let internal_info = server_health(ServerType::Internal)
            .await
            .unwrap_or(ServerInfo {
                url: None,
                status: ServerStatus::Unreachable,
                model: None,
                custom_model_path: None,
            });
        #[cfg(not(feature = "gguf"))]
        let internal_info = ServerInfo {
            url: None,
            status: ServerStatus::Unreachable,
            model: None,
            custom_model_path: None,
        };

        Ok([(ServerType::Internal, internal_info)]
            .into_iter()
            .collect())
    }

    #[tracing::instrument(skip_all)]
    pub async fn download_model(&self, model: LocalModel) -> Result<(), crate::Error> {
        Self::ensure_stt_model(&model)?;

        if let LocalModel::Soniqo(soniqo_model) = model.clone() {
            let Some(poller) = self.download_pollers.reserve(model.clone()) else {
                return Ok(());
            };
            let Some(native_job) = poller.acquire_native_job().await else {
                return Ok(());
            };

            run_soniqo_blocking_with_permit(
                native_job,
                move || anlg_transcribe_soniqo::start_model_download(soniqo_model),
                crate::Error::ServerStartFailed,
            )
            .await?;

            spawn_soniqo_progress_poller(self.host.clone(), model, soniqo_model, poller);
            return Ok(());
        }

        if matches!(model, LocalModel::AppleSpeech(_)) {
            let locale = apple_speech_settings_locale()?;
            let Some(poller) = self.download_pollers.reserve(model.clone()) else {
                return Ok(());
            };
            let Some(native_job) = poller.acquire_native_job().await else {
                return Ok(());
            };
            run_apple_speech_blocking_with_permit(
                native_job,
                {
                    let locale = locale.clone();
                    move || anlg_transcribe_speechanalyzer::start_model_download(&locale)
                },
                crate::Error::ServerStartFailed,
            )
            .await?;

            spawn_apple_speech_progress_poller(self.host.clone(), model, locale, poller);
            return Ok(());
        }

        self.prefer_lighter_models_on_cpu().await;
        self.downloader.download(&model).await?;
        Ok(())
    }

    #[tracing::instrument(skip_all)]
    pub async fn cancel_download(&self, model: LocalModel) -> Result<bool, crate::Error> {
        Self::ensure_stt_model(&model)?;

        // Native downloads run in a Swift task; resetting the model (Soniqo) or
        // releasing the locale (Apple Speech) cancels it. Only while it is
        // downloading, so a cancel never unloads a model that is in use.
        if let LocalModel::Soniqo(soniqo) = model {
            self.download_pollers.cancel(&model);
            if soniqo_download_state(soniqo).await?.status != "downloading" {
                return Ok(false);
            }
            run_soniqo_blocking(
                move || anlg_transcribe_soniqo::reset_model(soniqo),
                crate::Error::ServerStopFailed,
            )
            .await?;
            return Ok(true);
        }

        if matches!(model, LocalModel::AppleSpeech(_)) {
            self.download_pollers.cancel(&model);
            if apple_speech_download_state().await?.status != "downloading" {
                return Ok(false);
            }
            let locale = apple_speech_settings_locale()?;
            run_apple_speech_blocking(
                move || anlg_transcribe_speechanalyzer::release_locale(&locale),
                crate::Error::ServerStopFailed,
            )
            .await?;
            return Ok(true);
        }

        Ok(self.downloader.cancel_download(&model).await?)
    }

    #[tracing::instrument(skip_all)]
    pub async fn is_model_downloading(&self, model: &LocalModel) -> Result<bool, crate::Error> {
        Self::ensure_stt_model(model)?;

        if let LocalModel::Soniqo(model) = model {
            return Ok(soniqo_download_state(*model).await?.status == "downloading");
        }

        if matches!(model, LocalModel::AppleSpeech(_)) {
            return Ok(apple_speech_download_state().await?.status == "downloading");
        }

        Ok(self.downloader.is_downloading(model).await)
    }

    #[tracing::instrument(skip_all)]
    pub async fn delete_model(&self, model: &LocalModel) -> Result<(), crate::Error> {
        Self::ensure_stt_model(model)?;
        if self.is_shared(model) {
            return Err(crate::Error::SharedModel);
        }

        #[cfg(feature = "gguf")]
        let loaded = serving(model).await.map(|(server_type, _)| server_type);
        #[cfg(not(feature = "gguf"))]
        let loaded = None;
        let held = match model {
            LocalModel::Soniqo(model) => Some(crate::hold::Held::Soniqo(*model)),
            _ => loaded.map(crate::hold::Held::Internal),
        };
        if let Some(held) = held {
            let free = lock(&self.holds).start_delete(held, std::time::Instant::now());
            if !free {
                return Err(crate::Error::ModelInUse);
            }
        }
        let deleted = self.delete_unheld_model(model, loaded).await;
        if let Some(held) = held {
            lock(&self.holds).end_delete(held);
        }
        deleted
    }

    async fn delete_unheld_model(
        &self,
        model: &LocalModel,
        #[cfg_attr(not(feature = "gguf"), allow(unused_variables))] loaded: Option<ServerType>,
    ) -> Result<(), crate::Error> {
        if let LocalModel::Soniqo(model) = model {
            self.download_pollers.cancel(&LocalModel::Soniqo(*model));
            let model = *model;
            return run_soniqo_blocking(
                move || anlg_transcribe_soniqo::delete_model(model),
                crate::Error::ServerStopFailed,
            )
            .await;
        }

        if matches!(model, LocalModel::AppleSpeech(_)) {
            self.download_pollers.cancel(model);
            let locale = apple_speech_settings_locale()?;
            return run_apple_speech_blocking(
                move || anlg_transcribe_speechanalyzer::release_locale(&locale),
                crate::Error::ServerStopFailed,
            )
            .await;
        }

        // A loaded model file is memory-mapped, and Windows can't delete it
        // while it is.
        #[cfg(feature = "gguf")]
        if let Some(server_type) = loaded {
            self.stop_server(Some(server_type)).await?;
        }

        self.downloader.delete(model).await?;
        Ok(())
    }

    /// The devices on-device transcription can run on, GPUs first.
    pub async fn list_stt_devices(&self) -> Result<Vec<crate::SttDevice>, crate::Error> {
        #[cfg(feature = "gguf")]
        {
            tokio::task::spawn_blocking(anlg_transcribe_gguf::devices)
                .await
                .map_err(|error| crate::Error::ServerStartFailed(error.to_string()))?
                .map_err(|error| crate::Error::ServerStartFailed(error.to_string()))
        }
        #[cfg(not(feature = "gguf"))]
        Ok(Vec::new())
    }

    /// Forgets every GPU that failed, so Auto tries each one again.
    pub fn forget_stt_gpu_failures(&self) {
        #[cfg(feature = "gguf")]
        anlg_transcribe_gguf::forget_gpu_failures();
    }
}

async fn run_soniqo_blocking<T>(
    task: impl FnOnce() -> anlg_transcribe_soniqo::Result<T> + Send + 'static,
    map_error: fn(String) -> crate::Error,
) -> Result<T, crate::Error>
where
    T: Send + 'static,
{
    tokio::task::spawn_blocking(task)
        .await
        .map_err(|e| map_error(e.to_string()))?
        .map_err(|e| map_error(e.to_string()))
}

async fn run_soniqo_blocking_with_permit<T>(
    native_job: tokio::sync::OwnedSemaphorePermit,
    task: impl FnOnce() -> anlg_transcribe_soniqo::Result<T> + Send + 'static,
    map_error: fn(String) -> crate::Error,
) -> Result<T, crate::Error>
where
    T: Send + 'static,
{
    tokio::task::spawn_blocking(move || {
        let _native_job = native_job;
        task()
    })
    .await
    .map_err(|e| map_error(e.to_string()))?
    .map_err(|e| map_error(e.to_string()))
}

async fn soniqo_download_state(
    model: anlg_transcribe_soniqo::SoniqoModel,
) -> Result<anlg_transcribe_soniqo::ModelDownloadState, crate::Error> {
    run_soniqo_blocking(
        move || anlg_transcribe_soniqo::model_download_state(model),
        crate::Error::ServerStartFailed,
    )
    .await
}

async fn run_apple_speech_blocking<T>(
    task: impl FnOnce() -> anlg_transcribe_speechanalyzer::Result<T> + Send + 'static,
    map_error: fn(String) -> crate::Error,
) -> Result<T, crate::Error>
where
    T: Send + 'static,
{
    tokio::task::spawn_blocking(task)
        .await
        .map_err(|e| map_error(e.to_string()))?
        .map_err(|e| map_error(e.to_string()))
}

async fn run_apple_speech_blocking_with_permit<T>(
    native_job: tokio::sync::OwnedSemaphorePermit,
    task: impl FnOnce() -> anlg_transcribe_speechanalyzer::Result<T> + Send + 'static,
    map_error: fn(String) -> crate::Error,
) -> Result<T, crate::Error>
where
    T: Send + 'static,
{
    tokio::task::spawn_blocking(move || {
        let _native_job = native_job;
        task()
    })
    .await
    .map_err(|e| map_error(e.to_string()))?
    .map_err(|e| map_error(e.to_string()))
}

fn apple_speech_settings_locale() -> Result<String, crate::Error> {
    anlg_transcribe_speechanalyzer::settings_locale()
        .map_err(|error| crate::Error::ServerStartFailed(error.to_string()))
}

async fn apple_speech_download_state()
-> Result<anlg_transcribe_speechanalyzer::ModelDownloadState, crate::Error> {
    let locale = match anlg_transcribe_speechanalyzer::settings_locale() {
        Ok(locale) => locale,
        Err(anlg_transcribe_speechanalyzer::Error::NoSupportedSystemLanguage) => {
            return Ok(anlg_transcribe_speechanalyzer::ModelDownloadState {
                status: "error".to_string(),
                current_file: None,
                progress_percent: None,
                local_path: String::new(),
                error: Some(
                    anlg_transcribe_speechanalyzer::Error::NoSupportedSystemLanguage.to_string(),
                ),
            });
        }
        Err(anlg_transcribe_speechanalyzer::Error::UnsupportedPlatform) => {
            return Ok(anlg_transcribe_speechanalyzer::ModelDownloadState {
                status: "idle".to_string(),
                current_file: None,
                progress_percent: None,
                local_path: String::new(),
                error: None,
            });
        }
        Err(error) => return Err(crate::Error::ServerStartFailed(error.to_string())),
    };
    run_apple_speech_blocking(
        move || anlg_transcribe_speechanalyzer::model_download_state(&locale),
        crate::Error::ServerStartFailed,
    )
    .await
}

fn spawn_apple_speech_progress_poller(
    host: Arc<dyn Host>,
    model: LocalModel,
    locale: String,
    poller: DownloadPoller,
) {
    tokio::spawn(async move {
        for _ in 0..7200 {
            if poller.is_cancelled() {
                return;
            }

            let Some(native_job) = poller.acquire_native_job().await else {
                return;
            };
            let locale = locale.clone();
            let status = tokio::task::spawn_blocking(move || {
                let _native_job = native_job;
                anlg_transcribe_speechanalyzer::model_download_state(&locale)
            })
            .await;

            if poller.is_cancelled() {
                return;
            }

            let download_status = match status {
                Ok(Ok(state)) => match state.status.as_str() {
                    "ready" => DownloadStatus::Completed,
                    "error" => DownloadStatus::Failed(
                        state
                            .error
                            .unwrap_or_else(|| "Apple Speech asset install failed".to_string()),
                    ),
                    _ => DownloadStatus::Downloading(state.progress_percent.unwrap_or(0)),
                },
                Ok(Err(error)) => DownloadStatus::Failed(error.to_string()),
                Err(error) => DownloadStatus::Failed(error.to_string()),
            };

            let should_stop = matches!(
                download_status,
                DownloadStatus::Completed | DownloadStatus::Failed(_)
            );
            if let DownloadStatus::Failed(error) = &download_status {
                tracing::error!(error, "apple_speech_asset_install_failed");
            }
            host.progress(&model, download_status);

            if should_stop {
                return;
            }

            tokio::select! {
                _ = poller.cancelled() => return,
                _ = tokio::time::sleep(std::time::Duration::from_millis(250)) => {}
            }
        }

        tracing::error!("apple_speech_asset_install_timed_out");
        host.progress(
            &model,
            DownloadStatus::Failed("Apple Speech asset install timed out".to_string()),
        );
    });
}

fn spawn_soniqo_progress_poller(
    host: Arc<dyn Host>,
    model: LocalModel,
    soniqo_model: anlg_transcribe_soniqo::SoniqoModel,
    poller: DownloadPoller,
) {
    tokio::spawn(async move {
        for _ in 0..7200 {
            if poller.is_cancelled() {
                return;
            }

            let Some(native_job) = poller.acquire_native_job().await else {
                return;
            };
            let status = tokio::task::spawn_blocking(move || {
                let _native_job = native_job;
                anlg_transcribe_soniqo::model_download_state(soniqo_model)
            })
            .await;

            if poller.is_cancelled() {
                return;
            }

            let download_status = match status {
                Ok(Ok(state)) => match state.status.as_str() {
                    "ready" => DownloadStatus::Completed,
                    "error" => DownloadStatus::Failed(
                        state
                            .error
                            .unwrap_or_else(|| "Soniqo model download failed".to_string()),
                    ),
                    _ => DownloadStatus::Downloading(state.progress_percent.unwrap_or(0)),
                },
                Ok(Err(error)) => DownloadStatus::Failed(error.to_string()),
                Err(error) => DownloadStatus::Failed(error.to_string()),
            };

            let should_stop = matches!(
                download_status,
                DownloadStatus::Completed | DownloadStatus::Failed(_)
            );
            if let DownloadStatus::Failed(error) = &download_status {
                tracing::error!(
                    model = soniqo_model.as_str(),
                    error,
                    "soniqo_model_download_failed"
                );
            }
            host.progress(&model, download_status);

            if should_stop {
                return;
            }

            tokio::select! {
                _ = poller.cancelled() => return,
                _ = tokio::time::sleep(std::time::Duration::from_millis(250)) => {}
            }
        }

        tracing::error!(
            model = soniqo_model.as_str(),
            "soniqo_model_download_timed_out"
        );
        host.progress(
            &model,
            DownloadStatus::Failed("Soniqo model download timed out".to_string()),
        );
    });
}

/// Whether this build runs `model` here: its platform supports it and, for
/// GGUF and whisper.cpp files, the app was built with transcribe.cpp.
pub fn is_model_available(model: &LocalModel) -> bool {
    let runtime_built =
        cfg!(feature = "gguf") || !matches!(model, LocalModel::Gguf(_) | LocalModel::Whisper(_));
    runtime_built && model.is_available_on_current_platform()
}

/// Whether this build runs the person's own model files here.
pub fn runs_model_files() -> bool {
    cfg!(feature = "gguf") && anlg_local_model::gguf_platform()
}

/// Where `model` is under a folder of models, when it is there.
fn model_file_in(base: &std::path::Path, model: &LocalModel) -> Option<PathBuf> {
    match model {
        LocalModel::Gguf(model) => model.installed_path(base),
        LocalModel::Whisper(model) => {
            Some(base.join("stt").join(model.file_name())).filter(|path| path.is_file())
        }
        _ => None,
    }
}

#[cfg(feature = "gguf")]
async fn start_internal_server(
    supervisor: &supervisor::SupervisorRef,
    server_type: ServerType,
    model_path: PathBuf,
    model: Option<LocalModel>,
    preloaded: Option<anlg_transcribe_gguf_local::BoxedTranscriber>,
) -> Result<String, crate::Error> {
    supervisor::start_internal_stt(
        supervisor,
        server_type,
        internal::InternalSTTArgs {
            model,
            model_path,
            preloaded: std::sync::Arc::new(std::sync::Mutex::new(preloaded)),
        },
    )
    .await
    .map_err(|e| crate::Error::ServerStartFailed(e.to_string()))?;

    server_health(server_type)
        .await
        .and_then(|info| info.url)
        .ok_or_else(|| crate::Error::ServerStartFailed("empty_health".to_string()))
}

/// `value_json` of the `local_stt_device` row: `"auto"`, `"gpu"`, `"cpu"`,
/// or `"gpu:<device id>"` for one GPU of several, with that id. Anything
/// else, or no row, is Auto.
#[cfg_attr(not(feature = "gguf"), allow(dead_code))]
fn parse_device_preference(
    value_json: Option<&str>,
) -> (crate::SttDevicePreference, Option<String>) {
    let value: Option<String> = value_json.and_then(|value| serde_json::from_str(value).ok());
    match value.as_deref() {
        Some(value) => match value.strip_prefix("gpu:") {
            Some(id) if !id.is_empty() => (crate::SttDevicePreference::Gpu, Some(id.to_string())),
            _ => (
                serde_json::from_value(serde_json::Value::String(value.to_string()))
                    .unwrap_or_default(),
                None,
            ),
        },
        None => (crate::SttDevicePreference::default(), None),
    }
}

/// Tells the engine how long to keep its model loaded, in the background:
/// loading never holds up the caller, and failing to is only logged.
fn apply_hold(update: HoldUpdate) {
    match update.held {
        crate::hold::Held::Soniqo(model) => {
            static APPLIED: std::sync::LazyLock<crate::hold::Applied> =
                std::sync::LazyLock::new(Default::default);
            tokio::task::spawn_blocking(move || {
                APPLIED.apply(update, |hold| {
                    if let Err(error) = anlg_transcribe_soniqo::hold_model(model, hold) {
                        tracing::warn!(%error, "could not hold the Soniqo model");
                    }
                });
            });
        }
        crate::hold::Held::Internal(server_type) => {
            #[cfg(not(feature = "gguf"))]
            let _ = server_type;
            #[cfg(feature = "gguf")]
            if let Some(cell) = registry::where_is(internal::InternalSTTActor::name(server_type)) {
                let actor: ActorRef<internal::InternalSTTMessage> = cell.into();
                if let Err(error) = actor.cast(internal::InternalSTTMessage::Hold {
                    generation: update.generation,
                    until: update.until,
                }) {
                    tracing::warn!(%error, "could not hold the transcription model");
                }
            }
        }
    }
}

/// The server that serves `model`, whichever feature it is for.
#[cfg(feature = "gguf")]
async fn serving(model: &LocalModel) -> Option<(ServerType, ServerInfo)> {
    for server_type in ServerType::ALL {
        if let Some(info) = server_health(server_type).await
            && info.model.as_ref() == Some(model)
        {
            return Some((server_type, info));
        }
    }
    None
}

#[cfg(feature = "gguf")]
async fn server_health(server_type: ServerType) -> Option<ServerInfo> {
    match registry::where_is(internal::InternalSTTActor::name(server_type)) {
        Some(cell) => {
            let actor: ActorRef<internal::InternalSTTMessage> = cell.into();
            call_t!(actor, internal::InternalSTTMessage::GetHealth, 10 * 1000).ok()
        }
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stored_device_setting_is_read_as_the_app_writes_it() {
        for (stored, expected) in [
            (None, crate::SttDevicePreference::Auto),
            (Some(r#""auto""#), crate::SttDevicePreference::Auto),
            (Some(r#""gpu""#), crate::SttDevicePreference::Gpu),
            (Some(r#""cpu""#), crate::SttDevicePreference::Cpu),
            (Some(r#""vulkan""#), crate::SttDevicePreference::Auto),
            (Some(r#""gpu:""#), crate::SttDevicePreference::Auto),
            (Some("not json"), crate::SttDevicePreference::Auto),
        ] {
            assert_eq!(
                parse_device_preference(stored),
                (expected, None),
                "{stored:?}"
            );
        }
        assert_eq!(
            parse_device_preference(Some(r#""gpu:AMD Radeon|vulkan|1002:73bf""#)),
            (
                crate::SttDevicePreference::Gpu,
                Some("AMD Radeon|vulkan|1002:73bf".to_string())
            )
        );
    }
}
