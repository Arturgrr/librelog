//! Models on this machine's CPU or GPU, run by services beside the server:
//! speaches (faster-whisper) for transcription and Ollama for chat, both
//! started by the Docker Compose file. Embeddings run in the server itself
//! with the app's own model when built with `onnx`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anlg_server_protocol::{ExecutorKind, Model, ModelKind, ModelState, Transcript};
use async_trait::async_trait;
use serde_json::{Value, json};

use super::{
    EmbedPurpose, Embeddings, Engine, EngineError, EngineResult, TranscribeOptions, fits_in_memory,
    openai,
};

#[derive(Debug, Clone)]
pub struct LocalConfig {
    /// speaches (or any OpenAI-compatible transcription server), e.g. `http://speaches:8000`.
    pub stt_url: Option<String>,
    /// Ollama, e.g. `http://ollama:11434`.
    pub ollama_url: Option<String>,
    pub models_dir: PathBuf,
    pub default_stt_model: String,
    pub default_llm_model: String,
    /// The model Ollama embeds with when the server was built without `onnx`.
    pub ollama_embedding_model: String,
}

pub struct LocalEngine {
    config: LocalConfig,
    http: reqwest::Client,
    pulling: Arc<Mutex<HashSet<(ModelKind, String)>>>,
    #[cfg(feature = "onnx")]
    onnx: super::onnx::OnnxEmbedder,
}

/// Models offered before any is downloaded; sizes are approximate.
const LLM_CATALOG: &[(&str, &str, i64)] = &[
    ("qwen2.5:3b", "Qwen 2.5 3B", 1_900_000_000),
    ("qwen2.5:7b", "Qwen 2.5 7B", 4_700_000_000),
    ("llama3.2:3b", "Llama 3.2 3B", 2_000_000_000),
    ("gemma3:4b", "Gemma 3 4B", 3_300_000_000),
    ("gemma3:12b", "Gemma 3 12B", 8_100_000_000),
    ("mistral-nemo", "Mistral NeMo 12B", 7_100_000_000),
];

const STT_CATALOG: &[(&str, &str, i64)] = &[
    ("Systran/faster-whisper-small", "Whisper Small", 484_000_000),
    (
        "Systran/faster-whisper-medium",
        "Whisper Medium",
        1_530_000_000,
    ),
    (
        "deepdml/faster-whisper-large-v3-turbo-ct2",
        "Whisper Large v3 Turbo",
        1_620_000_000,
    ),
    (
        "Systran/faster-whisper-large-v3",
        "Whisper Large v3",
        3_090_000_000,
    ),
];

impl LocalEngine {
    pub fn new(config: LocalConfig) -> Self {
        Self {
            #[cfg(feature = "onnx")]
            onnx: super::onnx::OnnxEmbedder::new(config.models_dir.clone()),
            config,
            http: reqwest::Client::new(),
            pulling: Arc::default(),
        }
    }

    fn stt(&self) -> EngineResult<String> {
        self.config
            .stt_url
            .clone()
            .map(|u| u.trim_end_matches('/').to_string())
            .ok_or(EngineError::NotConfigured("transcription (speaches)"))
    }

    fn ollama(&self) -> EngineResult<String> {
        self.config
            .ollama_url
            .clone()
            .map(|u| u.trim_end_matches('/').to_string())
            .ok_or(EngineError::NotConfigured("the language model (Ollama)"))
    }

    fn model(
        &self,
        kind: ModelKind,
        id: &str,
        name: &str,
        size: Option<i64>,
        state: ModelState,
    ) -> Model {
        let state = if self
            .pulling
            .lock()
            .unwrap()
            .contains(&(kind, id.to_string()))
        {
            ModelState::Downloading
        } else {
            state
        };
        Model {
            id: id.into(),
            kind,
            name: name.into(),
            size_bytes: size,
            state,
            in_use: false,
            fits: fits_in_memory(size),
            progress: None,
            executor: ExecutorKind::Local,
        }
    }

    async fn stt_models(&self) -> EngineResult<Vec<Model>> {
        let base = self.stt()?;
        let installed: Value =
            openai::check(self.http.get(format!("{base}/v1/models")).send().await?)
                .await?
                .json()
                .await?;
        let installed: Vec<String> = installed
            .get("data")
            .and_then(Value::as_array)
            .map(|d| {
                d.iter()
                    .filter_map(|m| m.get("id").and_then(Value::as_str).map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let mut out: Vec<Model> = STT_CATALOG
            .iter()
            .map(|(id, name, size)| {
                let state = if installed.iter().any(|i| i == id) {
                    ModelState::Installed
                } else {
                    ModelState::Available
                };
                self.model(ModelKind::Transcription, id, name, Some(*size), state)
            })
            .collect();
        for id in installed {
            if !out.iter().any(|m| m.id == id) {
                out.push(self.model(
                    ModelKind::Transcription,
                    &id,
                    &id,
                    None,
                    ModelState::Installed,
                ));
            }
        }
        Ok(out)
    }

    async fn llm_models(&self) -> EngineResult<Vec<Model>> {
        let base = self.ollama()?;
        let tags: Value = openai::check(self.http.get(format!("{base}/api/tags")).send().await?)
            .await?
            .json()
            .await?;
        let installed: Vec<(String, i64)> = tags
            .get("models")
            .and_then(Value::as_array)
            .map(|d| {
                d.iter()
                    .filter_map(|m| {
                        Some((
                            m.get("name")?.as_str()?.to_string(),
                            m.get("size").and_then(Value::as_i64).unwrap_or_default(),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let is_installed = |id: &str| {
            installed
                .iter()
                .find(|(name, _)| name == id || name.strip_suffix(":latest") == Some(id))
        };
        let mut out: Vec<Model> = LLM_CATALOG
            .iter()
            .map(|(id, name, size)| match is_installed(id) {
                Some((_, real)) => {
                    self.model(ModelKind::Llm, id, name, Some(*real), ModelState::Installed)
                }
                None => self.model(ModelKind::Llm, id, name, Some(*size), ModelState::Available),
            })
            .collect();
        for (id, size) in &installed {
            if !LLM_CATALOG
                .iter()
                .any(|(c, ..)| c == id || id.strip_suffix(":latest") == Some(c))
            {
                out.push(self.model(ModelKind::Llm, id, id, Some(*size), ModelState::Installed));
            }
        }
        Ok(out)
    }

    async fn embedding_models(&self) -> Vec<Model> {
        #[cfg(feature = "onnx")]
        {
            let spec = &anlg_text_embedding::MULTILINGUAL_E5_SMALL;
            let state = if spec.is_downloaded(&self.config.models_dir) {
                ModelState::Installed
            } else {
                ModelState::Available
            };
            vec![self.model(
                ModelKind::Embedding,
                spec.id,
                spec.display_name,
                Some(spec.size_bytes() as i64),
                state,
            )]
        }
        #[cfg(not(feature = "onnx"))]
        {
            vec![self.model(
                ModelKind::Embedding,
                &self.config.ollama_embedding_model,
                &self.config.ollama_embedding_model,
                None,
                ModelState::Available,
            )]
        }
    }

    async fn pull_now(&self, kind: ModelKind, id: &str) -> EngineResult<()> {
        match kind {
            ModelKind::Transcription => {
                let base = self.stt()?;
                openai::check(
                    self.http
                        .post(format!("{base}/v1/models/{id}"))
                        .timeout(std::time::Duration::from_secs(3 * 60 * 60))
                        .send()
                        .await?,
                )
                .await?;
            }
            ModelKind::Llm => {
                let base = self.ollama()?;
                openai::check(
                    self.http
                        .post(format!("{base}/api/pull"))
                        .timeout(std::time::Duration::from_secs(3 * 60 * 60))
                        .json(&json!({ "model": id, "stream": false }))
                        .send()
                        .await?,
                )
                .await?;
            }
            ModelKind::Embedding => {
                #[cfg(feature = "onnx")]
                self.onnx.download(&self.http).await?;
                #[cfg(not(feature = "onnx"))]
                {
                    let base = self.ollama()?;
                    openai::check(
                        self.http
                            .post(format!("{base}/api/pull"))
                            .timeout(std::time::Duration::from_secs(3 * 60 * 60))
                            .json(&json!({ "model": id, "stream": false }))
                            .send()
                            .await?,
                    )
                    .await?;
                }
            }
        }
        Ok(())
    }
}

#[async_trait]
impl Engine for LocalEngine {
    fn kind(&self) -> ExecutorKind {
        ExecutorKind::Local
    }

    async fn transcribe(
        &self,
        audio: &Path,
        mime: &str,
        options: &TranscribeOptions,
    ) -> EngineResult<Transcript> {
        let base = self.stt()?;
        let model = options
            .model
            .clone()
            .unwrap_or_else(|| self.config.default_stt_model.clone());
        openai::transcribe(
            &self.http,
            &format!("{base}/v1"),
            None,
            audio,
            mime,
            &model,
            options,
        )
        .await
    }

    async fn chat(&self, mut body: Value) -> EngineResult<reqwest::Response> {
        let base = self.ollama()?;
        if body
            .get("model")
            .and_then(Value::as_str)
            .is_none_or(str::is_empty)
        {
            body["model"] = Value::String(self.config.default_llm_model.clone());
        }
        openai::chat(&self.http, &format!("{base}/v1"), None, body).await
    }

    async fn embed(
        &self,
        texts: &[String],
        purpose: EmbedPurpose,
        _model: Option<&str>,
    ) -> EngineResult<Embeddings> {
        #[cfg(feature = "onnx")]
        {
            self.onnx.embed(texts, purpose).await
        }
        #[cfg(not(feature = "onnx"))]
        {
            let base = self.ollama()?;
            let prefix = match purpose {
                EmbedPurpose::Query => "query: ",
                EmbedPurpose::Passage => "passage: ",
            };
            let inputs: Vec<String> = texts.iter().map(|t| format!("{prefix}{t}")).collect();
            let model = &self.config.ollama_embedding_model;
            let vectors =
                openai::embed(&self.http, &format!("{base}/v1"), None, model, &inputs).await?;
            Ok(Embeddings {
                model: format!("ollama:{model}"),
                vectors,
            })
        }
    }

    async fn models(&self) -> EngineResult<Vec<Model>> {
        let mut out = Vec::new();
        match self.stt_models().await {
            Ok(models) => out.extend(models),
            Err(EngineError::NotConfigured(_)) => {}
            Err(error) => tracing::warn!(%error, "transcription models unavailable"),
        }
        match self.llm_models().await {
            Ok(models) => out.extend(models),
            Err(EngineError::NotConfigured(_)) => {}
            Err(error) => tracing::warn!(%error, "language models unavailable"),
        }
        out.extend(self.embedding_models().await);
        Ok(out)
    }

    async fn pull(&self, kind: ModelKind, id: &str) -> EngineResult<()> {
        let key = (kind, id.to_string());
        if !self.pulling.lock().unwrap().insert(key.clone()) {
            return Ok(());
        }
        let result = self.pull_now(kind, id).await;
        self.pulling.lock().unwrap().remove(&key);
        result
    }

    async fn delete(&self, kind: ModelKind, id: &str) -> EngineResult<()> {
        match kind {
            ModelKind::Transcription => {
                let base = self.stt()?;
                openai::check(
                    self.http
                        .delete(format!("{base}/v1/models/{id}"))
                        .send()
                        .await?,
                )
                .await?;
            }
            ModelKind::Llm => {
                let base = self.ollama()?;
                openai::check(
                    self.http
                        .delete(format!("{base}/api/delete"))
                        .json(&json!({ "model": id }))
                        .send()
                        .await?,
                )
                .await?;
            }
            ModelKind::Embedding => {
                #[cfg(feature = "onnx")]
                self.onnx.delete().await?;
            }
        }
        Ok(())
    }
}
