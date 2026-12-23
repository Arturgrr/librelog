//! The core both Librelog server binaries share.
//!
//! `librelog-server` (self-hosted) and `librelog-cloud` (managed) build an
//! [`AppState`] from their own database, file store, processing engine and
//! [`policy::Policy`], then serve [`router`] and [`public::router`]. Product
//! rules live here once; the binaries only choose the parts.

pub mod agents;
pub mod auth;
pub mod backup;
pub mod blob;
pub mod config;
pub mod db;
pub mod engine;
mod error;
pub mod events;
pub mod jobs;
pub mod mailer;
pub mod mcp;
pub mod openapi;
pub mod policy;
pub mod public;
pub mod publish;
pub mod replica;
pub mod routes;
pub mod runtime;
pub mod tasks;
pub mod util;
pub mod webhooks;

use std::ops::Deref;
use std::sync::Arc;
use std::time::Instant;

use anlg_server_protocol::{ExecutorKind, ServerSettings};
use tokio::sync::RwLock;

pub use error::{Error, Result};

#[derive(Clone)]
pub struct AppState(Arc<Inner>);

pub struct Inner {
    pub db: db::Db,
    pub blobs: blob::Blobs,
    pub config: config::Config,
    pub policy: Arc<dyn policy::Policy>,
    pub engine: engine::EngineRouter,
    pub events: events::Events,
    pub mailer: Option<Arc<dyn mailer::Mailer>>,
    pub replicas: replica::Replicas,
    pub jobs: jobs::JobSignals,
    pub http: reqwest::Client,
    pub limiter: auth::RateLimiter,
    pub live: routes::events::LiveRooms,
    pub labels: agents::Labels,
    pub wake_webhooks: tokio::sync::Notify,
    pub started_at: Instant,
    settings: RwLock<Option<ServerSettings>>,
}

impl Deref for AppState {
    type Target = Inner;

    fn deref(&self) -> &Inner {
        &self.0
    }
}

pub struct Parts {
    pub db: db::Db,
    pub blobs: blob::Blobs,
    pub config: config::Config,
    pub policy: Arc<dyn policy::Policy>,
    pub engine: engine::EngineRouter,
    pub mailer: Option<Arc<dyn mailer::Mailer>>,
}

const SETTINGS_KEY: &str = "server_settings";
const RUNPOD_KEY: &str = "runpod_api_key";

impl AppState {
    pub fn new(parts: Parts) -> Self {
        let replicas = replica::Replicas::new(parts.config.replica_dir());
        Self(Arc::new(Inner {
            db: parts.db,
            blobs: parts.blobs,
            config: parts.config,
            policy: parts.policy,
            engine: parts.engine,
            events: events::Events::default(),
            mailer: parts.mailer,
            replicas,
            jobs: jobs::JobSignals::default(),
            http: reqwest::Client::builder()
                .user_agent(concat!("librelog-server/", env!("CARGO_PKG_VERSION")))
                .timeout(std::time::Duration::from_secs(60))
                .build()
                .expect("the HTTP client builds"),
            limiter: auth::RateLimiter::default(),
            live: routes::events::LiveRooms::default(),
            labels: agents::Labels::default(),
            wake_webhooks: tokio::sync::Notify::new(),
            started_at: Instant::now(),
            settings: RwLock::new(None),
        }))
    }

    pub async fn settings(&self) -> Result<ServerSettings> {
        if let Some(settings) = self.settings.read().await.clone() {
            return Ok(settings);
        }
        let stored = self.db.setting(SETTINGS_KEY).await?;
        let settings = stored
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_else(|| ServerSettings {
                name: self.config.default_name.clone(),
                public_url: self.config.public_url.clone(),
                default_quota_bytes: None,
                audio_retention_days: None,
                mcp_private_network: true,
                stt_model: None,
                llm_model: None,
                embedding_model: None,
                executor: self.engine.default_kind(),
                max_jobs_per_user: 2,
                version_retention: 50,
                runpod_configured: false,
                runpod_stt_endpoint: None,
                runpod_llm_endpoint: None,
                runpod_embedding_endpoint: None,
                gpu_stt_url: None,
                gpu_llm_url: None,
                backup: None,
            });
        self.apply_engines(&settings).await;
        self.engine.select(settings.executor);
        *self.settings.write().await = Some(settings.clone());
        Ok(settings)
    }

    pub async fn save_settings(&self, settings: ServerSettings) -> Result<()> {
        self.db
            .set_setting(SETTINGS_KEY, &serde_json::to_string(&settings)?)
            .await?;
        self.apply_engines(&settings).await;
        self.engine.select(settings.executor);
        *self.settings.write().await = Some(settings);
        Ok(())
    }

    /// The RunPod key and endpoints, and the GPU machine, the owner set in
    /// the app take the place of the ones from the environment.
    async fn apply_engines(&self, settings: &ServerSettings) {
        let key = self.db.setting(RUNPOD_KEY).await.ok().flatten();
        self.engine.set_runpod(key.map(|key| {
            let mut config = engine::runpod::RunPodConfig::new(key);
            config.stt_endpoint = settings
                .runpod_stt_endpoint
                .clone()
                .or_else(|| runtime::env("RUNPOD_STT_ENDPOINT"));
            config.llm_endpoint = settings
                .runpod_llm_endpoint
                .clone()
                .or_else(|| runtime::env("RUNPOD_LLM_ENDPOINT"));
            config.embedding_endpoint = settings
                .runpod_embedding_endpoint
                .clone()
                .or_else(|| runtime::env("RUNPOD_EMBEDDING_ENDPOINT"));
            Arc::new(engine::runpod::RunPodEngine::new(config)) as Arc<dyn engine::Engine>
        }));
        let gpu = settings.gpu_stt_url.is_some() || settings.gpu_llm_url.is_some();
        self.engine.set_local(gpu.then(|| {
            let mut config = runtime::local_config(&self.config.models_dir());
            if let Some(url) = &settings.gpu_stt_url {
                config.stt_url = Some(url.clone());
            }
            if let Some(url) = &settings.gpu_llm_url {
                config.ollama_url = Some(url.clone());
            }
            Arc::new(engine::local::LocalEngine::new(config)) as Arc<dyn engine::Engine>
        }));
    }

    /// Saves (or with `None` removes) the RunPod key the owner typed in the app.
    pub async fn set_runpod_key(&self, key: Option<&str>) -> Result<()> {
        match key {
            Some(key) => self.db.set_setting(RUNPOD_KEY, key).await?,
            None => self.db.delete_setting(RUNPOD_KEY).await?,
        }
        Ok(())
    }

    pub async fn runpod_configured(&self) -> bool {
        self.engine.runpod_from_env() || self.db.setting(RUNPOD_KEY).await.ok().flatten().is_some()
    }

    /// Reads the settings from the database again, as after a restore.
    pub async fn forget_settings(&self) {
        *self.settings.write().await = None;
    }

    /// The address public links use, when the owner gave one.
    pub async fn public_base(&self) -> Option<String> {
        self.settings()
            .await
            .ok()
            .and_then(|s| s.public_url)
            .or_else(|| self.config.public_url.clone())
            .map(|url| url.trim_end_matches('/').to_string())
    }

    pub fn executor_kind(&self) -> ExecutorKind {
        self.engine.executor_kind()
    }
}

/// The app's API, the OpenAI-compatible endpoints and MCP, on one router.
pub fn router(state: AppState) -> axum::Router {
    routes::router(state)
}

/// Starts the job workers and the housekeeping loops.
pub fn spawn_background(state: &AppState) {
    jobs::spawn_workers(state.clone());
    tasks::spawn(state.clone());
    webhooks::spawn_dispatcher(state.clone());
}

#[cfg(test)]
mod tests;
