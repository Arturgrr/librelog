//! Who runs the models. The job queue does not care: it hands work to an
//! [`Engine`], and the owner switches between this machine and RunPod from
//! the app without the queue, the API or the app changing.

pub mod local;
#[cfg(feature = "onnx")]
mod onnx;
mod openai;
pub mod runpod;

use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, RwLock};

use anlg_server_protocol::{ExecutorKind, Model, ModelKind, Transcript};
use async_trait::async_trait;
use serde_json::Value;

pub use local::{LocalConfig, LocalEngine};
pub use openai::parse_verbose_transcription;
pub use runpod::{RunPodConfig, RunPodEngine};

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("{0} is not set up on this server")]
    NotConfigured(&'static str),
    #[error("the model service answered {status}: {body}")]
    Upstream { status: u16, body: String },
    #[error("the model service could not be reached: {0}")]
    Unreachable(String),
    #[error("{0}")]
    Failed(String),
}

impl From<reqwest::Error> for EngineError {
    fn from(error: reqwest::Error) -> Self {
        Self::Unreachable(error.to_string())
    }
}

pub type EngineResult<T> = std::result::Result<T, EngineError>;

#[derive(Debug, Clone, Default)]
pub struct TranscribeOptions {
    pub language: Option<String>,
    pub model: Option<String>,
    pub prompt: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmbedPurpose {
    Query,
    Passage,
}

/// Vectors and the id of the model that made them, so vectors of two
/// models are never compared.
pub struct Embeddings {
    pub model: String,
    pub vectors: Vec<Vec<f32>>,
}

#[async_trait]
pub trait Engine: Send + Sync + 'static {
    fn kind(&self) -> ExecutorKind;

    async fn transcribe(
        &self,
        audio: &Path,
        mime: &str,
        options: &TranscribeOptions,
    ) -> EngineResult<Transcript>;

    /// An OpenAI chat completions request, answered as the upstream answers
    /// it, streaming included.
    async fn chat(&self, body: Value) -> EngineResult<reqwest::Response>;

    async fn embed(
        &self,
        texts: &[String],
        purpose: EmbedPurpose,
        model: Option<&str>,
    ) -> EngineResult<Embeddings>;

    async fn models(&self) -> EngineResult<Vec<Model>>;

    async fn pull(&self, kind: ModelKind, id: &str) -> EngineResult<()>;

    async fn delete(&self, kind: ModelKind, id: &str) -> EngineResult<()>;
}

/// The engines a server has, and which one runs jobs now. The owner can
/// swap an engine from the app (a RunPod key, a GPU machine of their own)
/// without restarting.
#[derive(Clone)]
pub struct EngineRouter {
    local: Arc<RwLock<Option<Arc<dyn Engine>>>>,
    runpod: Arc<RwLock<Option<Arc<dyn Engine>>>>,
    /// What the server started with, to return to when the app clears its choice.
    started_local: Option<Arc<dyn Engine>>,
    started_runpod: Option<Arc<dyn Engine>>,
    selected: Arc<AtomicU8>,
}

impl EngineRouter {
    pub fn new(local: Option<Arc<dyn Engine>>, runpod: Option<Arc<dyn Engine>>) -> Self {
        let selected = if local.is_none() && runpod.is_some() {
            1
        } else {
            0
        };
        Self {
            started_local: local.clone(),
            started_runpod: runpod.clone(),
            local: Arc::new(RwLock::new(local)),
            runpod: Arc::new(RwLock::new(runpod)),
            selected: Arc::new(AtomicU8::new(selected)),
        }
    }

    fn local(&self) -> Option<Arc<dyn Engine>> {
        self.local.read().unwrap().clone()
    }

    fn runpod(&self) -> Option<Arc<dyn Engine>> {
        self.runpod.read().unwrap().clone()
    }

    /// Replaces the engine on this machine's side (or a GPU machine the owner
    /// named); `None` goes back to the one the server started with.
    pub fn set_local(&self, engine: Option<Arc<dyn Engine>>) {
        *self.local.write().unwrap() = engine.or_else(|| self.started_local.clone());
    }

    pub fn set_runpod(&self, engine: Option<Arc<dyn Engine>>) {
        *self.runpod.write().unwrap() = engine.or_else(|| self.started_runpod.clone());
    }

    /// Whether the server started with RunPod set in its environment.
    pub fn runpod_from_env(&self) -> bool {
        self.started_runpod.is_some()
    }

    pub fn default_kind(&self) -> ExecutorKind {
        if self.local().is_none() && self.runpod().is_some() {
            ExecutorKind::RunPod
        } else {
            ExecutorKind::Local
        }
    }

    pub fn select(&self, kind: ExecutorKind) {
        let available = match kind {
            ExecutorKind::Local => self.local().is_some(),
            ExecutorKind::RunPod => self.runpod().is_some(),
        };
        if available {
            self.selected.store(
                match kind {
                    ExecutorKind::Local => 0,
                    ExecutorKind::RunPod => 1,
                },
                Ordering::Relaxed,
            );
        }
    }

    pub fn available(&self) -> Vec<ExecutorKind> {
        let mut out = Vec::new();
        if self.local().is_some() {
            out.push(ExecutorKind::Local);
        }
        if self.runpod().is_some() {
            out.push(ExecutorKind::RunPod);
        }
        out
    }

    pub fn executor_kind(&self) -> ExecutorKind {
        match self.selected.load(Ordering::Relaxed) {
            1 => ExecutorKind::RunPod,
            _ => ExecutorKind::Local,
        }
    }

    pub fn current(&self) -> EngineResult<Arc<dyn Engine>> {
        let engine = match self.executor_kind() {
            ExecutorKind::Local => self.local().or_else(|| self.runpod()),
            ExecutorKind::RunPod => self.runpod().or_else(|| self.local()),
        };
        engine.ok_or(EngineError::NotConfigured("processing"))
    }

    pub fn get(&self, kind: ExecutorKind) -> Option<Arc<dyn Engine>> {
        match kind {
            ExecutorKind::Local => self.local(),
            ExecutorKind::RunPod => self.runpod(),
        }
    }
}

/// Whether a model of `size` bytes fits in this machine's memory with room to spare.
pub fn fits_in_memory(size: Option<i64>) -> Option<bool> {
    let size = size?;
    let mut system = sysinfo::System::new();
    system.refresh_memory();
    let total = system.total_memory() as i64;
    (total > 0).then(|| size.saturating_mul(12) / 10 < total)
}

#[cfg(any(test, feature = "test-util"))]
pub mod fake {
    use super::*;
    use anlg_server_protocol::{ModelState, TranscriptSegment};

    /// Answers every call at once, for tests.
    pub struct FakeEngine;

    #[async_trait]
    impl Engine for FakeEngine {
        fn kind(&self) -> ExecutorKind {
            ExecutorKind::Local
        }

        async fn transcribe(
            &self,
            audio: &Path,
            _mime: &str,
            options: &TranscribeOptions,
        ) -> EngineResult<Transcript> {
            let bytes = tokio::fs::read(audio)
                .await
                .map_err(|e| EngineError::Failed(e.to_string()))?;
            let text = String::from_utf8_lossy(&bytes).to_string();
            Ok(Transcript {
                text: text.clone(),
                language: options.language.clone().or(Some("pt".into())),
                duration_ms: Some(1000),
                segments: vec![TranscriptSegment {
                    start_ms: 0,
                    end_ms: 1000,
                    text,
                    speaker: None,
                    words: vec![],
                }],
                model: Some("fake".into()),
            })
        }

        async fn chat(&self, _body: Value) -> EngineResult<reqwest::Response> {
            let body = serde_json::json!({
                "choices": [{"message": {"role": "assistant", "content": "{\"title\":\"Demo\",\"summary\":\"A short demo.\",\"chapters\":[{\"startMs\":0,\"title\":\"Start\"}]}"}}]
            });
            Ok(reqwest::Response::from(
                http::Response::builder()
                    .header("content-type", "application/json")
                    .body(body.to_string())
                    .unwrap(),
            ))
        }

        async fn embed(
            &self,
            texts: &[String],
            _purpose: EmbedPurpose,
            _model: Option<&str>,
        ) -> EngineResult<Embeddings> {
            Ok(Embeddings {
                model: "fake-embedding".into(),
                vectors: texts
                    .iter()
                    .map(|t| {
                        let mut v = [0.0_f32; 8];
                        for (i, b) in t.bytes().enumerate() {
                            v[i % 8] += b as f32;
                        }
                        let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-6);
                        v.iter().map(|x| x / norm).collect()
                    })
                    .collect(),
            })
        }

        async fn models(&self) -> EngineResult<Vec<Model>> {
            Ok(vec![Model {
                id: "fake".into(),
                kind: ModelKind::Transcription,
                name: "Fake".into(),
                size_bytes: Some(1),
                state: ModelState::Installed,
                in_use: false,
                fits: Some(true),
                progress: None,
                executor: ExecutorKind::Local,
            }])
        }

        async fn pull(&self, _kind: ModelKind, _id: &str) -> EngineResult<()> {
            Ok(())
        }

        async fn delete(&self, _kind: ModelKind, _id: &str) -> EngineResult<()> {
            Ok(())
        }
    }
}
