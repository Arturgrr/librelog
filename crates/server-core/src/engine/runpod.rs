//! Models on RunPod's serverless GPUs, which start for a job and stop after.
//!
//! Transcription uses RunPod's faster-whisper worker; chat and embeddings use
//! workers that speak the OpenAI API (vLLM, Infinity) through RunPod's
//! `/openai/v1` route. Nothing here is tied to RunPod beyond the URLs, so
//! another GPU provider is another small engine.

use std::path::Path;
use std::time::Duration;

use anlg_server_protocol::{ExecutorKind, Model, ModelKind, ModelState, Transcript};
use async_trait::async_trait;
use base64::Engine as _;
use serde_json::{Value, json};

use super::{
    EmbedPurpose, Embeddings, Engine, EngineError, EngineResult, TranscribeOptions, openai,
};

#[derive(Debug, Clone)]
pub struct RunPodConfig {
    pub api_key: String,
    pub api_base: String,
    pub stt_endpoint: Option<String>,
    pub llm_endpoint: Option<String>,
    pub embedding_endpoint: Option<String>,
    pub stt_model: String,
    pub llm_model: String,
    pub embedding_model: String,
}

impl RunPodConfig {
    pub fn new(api_key: String) -> Self {
        Self {
            api_key,
            api_base: "https://api.runpod.ai/v2".into(),
            stt_endpoint: None,
            llm_endpoint: None,
            embedding_endpoint: None,
            stt_model: "large-v3".into(),
            llm_model: "Qwen/Qwen2.5-7B-Instruct".into(),
            embedding_model: "intfloat/multilingual-e5-small".into(),
        }
    }
}

pub struct RunPodEngine {
    config: RunPodConfig,
    http: reqwest::Client,
}

impl RunPodEngine {
    pub fn new(config: RunPodConfig) -> Self {
        Self {
            config,
            http: reqwest::Client::new(),
        }
    }

    fn endpoint(&self, id: &Option<String>, what: &'static str) -> EngineResult<String> {
        id.as_ref()
            .map(|id| format!("{}/{id}", self.config.api_base.trim_end_matches('/')))
            .ok_or(EngineError::NotConfigured(what))
    }

    /// Queues a job and waits for it: `/runsync` gives up long before a
    /// long meeting is transcribed.
    async fn run(&self, endpoint: &str, input: Value) -> EngineResult<Value> {
        let started: Value = openai::check(
            self.http
                .post(format!("{endpoint}/run"))
                .bearer_auth(&self.config.api_key)
                .json(&json!({ "input": input }))
                .send()
                .await?,
        )
        .await?
        .json()
        .await?;
        let id = started
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| EngineError::Failed("RunPod gave no job id".into()))?
            .to_string();
        let mut wait = Duration::from_millis(500);
        let deadline = std::time::Instant::now() + Duration::from_secs(2 * 60 * 60);
        loop {
            tokio::time::sleep(wait).await;
            wait = (wait * 2).min(Duration::from_secs(5));
            let status: Value = openai::check(
                self.http
                    .get(format!("{endpoint}/status/{id}"))
                    .bearer_auth(&self.config.api_key)
                    .send()
                    .await?,
            )
            .await?
            .json()
            .await?;
            match status.get("status").and_then(Value::as_str) {
                Some("COMPLETED") => {
                    return Ok(status.get("output").cloned().unwrap_or(Value::Null));
                }
                Some("FAILED") | Some("CANCELLED") | Some("TIMED_OUT") => {
                    return Err(EngineError::Failed(format!(
                        "RunPod job {id} ended: {}",
                        status
                            .get("error")
                            .map(Value::to_string)
                            .unwrap_or_default()
                    )));
                }
                _ if std::time::Instant::now() > deadline => {
                    let _ = self
                        .http
                        .post(format!("{endpoint}/cancel/{id}"))
                        .bearer_auth(&self.config.api_key)
                        .send()
                        .await;
                    return Err(EngineError::Failed("RunPod job took too long".into()));
                }
                _ => {}
            }
        }
    }
}

#[async_trait]
impl Engine for RunPodEngine {
    fn kind(&self) -> ExecutorKind {
        ExecutorKind::RunPod
    }

    async fn transcribe(
        &self,
        audio: &Path,
        _mime: &str,
        options: &TranscribeOptions,
    ) -> EngineResult<Transcript> {
        let endpoint = self.endpoint(&self.config.stt_endpoint, "RunPod transcription")?;
        let bytes = tokio::fs::read(audio)
            .await
            .map_err(|e| EngineError::Failed(e.to_string()))?;
        let model = options
            .model
            .clone()
            .unwrap_or_else(|| self.config.stt_model.clone());
        let mut input = json!({
            "audio_base64": base64::engine::general_purpose::STANDARD.encode(bytes),
            "model": model,
            "transcription": "plain_text",
            "word_timestamps": true,
            "enable_vad": true,
        });
        if let Some(language) = &options.language {
            input["language"] = Value::String(language.clone());
        }
        if let Some(prompt) = &options.prompt {
            input["initial_prompt"] = Value::String(prompt.clone());
        }
        let output = self.run(&endpoint, input).await?;
        let mut transcript = openai::parse_verbose_transcription(&output);
        transcript.model = Some(model);
        Ok(transcript)
    }

    async fn chat(&self, mut body: Value) -> EngineResult<reqwest::Response> {
        let endpoint = self.endpoint(&self.config.llm_endpoint, "RunPod language model")?;
        if body
            .get("model")
            .and_then(Value::as_str)
            .is_none_or(str::is_empty)
        {
            body["model"] = Value::String(self.config.llm_model.clone());
        }
        openai::chat(
            &self.http,
            &format!("{endpoint}/openai/v1"),
            Some(&self.config.api_key),
            body,
        )
        .await
    }

    async fn embed(
        &self,
        texts: &[String],
        purpose: EmbedPurpose,
        _model: Option<&str>,
    ) -> EngineResult<Embeddings> {
        let endpoint = self.endpoint(&self.config.embedding_endpoint, "RunPod embeddings")?;
        let prefix = match purpose {
            EmbedPurpose::Query => "query: ",
            EmbedPurpose::Passage => "passage: ",
        };
        let inputs: Vec<String> = texts.iter().map(|t| format!("{prefix}{t}")).collect();
        let vectors = openai::embed(
            &self.http,
            &format!("{endpoint}/openai/v1"),
            Some(&self.config.api_key),
            &self.config.embedding_model,
            &inputs,
        )
        .await?;
        Ok(Embeddings {
            model: format!("runpod:{}", self.config.embedding_model),
            vectors,
        })
    }

    async fn models(&self) -> EngineResult<Vec<Model>> {
        let model = |kind, id: &str, configured: bool| Model {
            id: id.into(),
            kind,
            name: id.into(),
            size_bytes: None,
            state: if configured {
                ModelState::Installed
            } else {
                ModelState::Available
            },
            in_use: false,
            fits: None,
            progress: None,
            executor: ExecutorKind::RunPod,
        };
        Ok(vec![
            model(
                ModelKind::Transcription,
                &self.config.stt_model,
                self.config.stt_endpoint.is_some(),
            ),
            model(
                ModelKind::Llm,
                &self.config.llm_model,
                self.config.llm_endpoint.is_some(),
            ),
            model(
                ModelKind::Embedding,
                &self.config.embedding_model,
                self.config.embedding_endpoint.is_some(),
            ),
        ])
    }

    async fn pull(&self, _kind: ModelKind, _id: &str) -> EngineResult<()> {
        Err(EngineError::Failed(
            "RunPod models are chosen in the endpoint's settings on RunPod".into(),
        ))
    }

    async fn delete(&self, kind: ModelKind, id: &str) -> EngineResult<()> {
        self.pull(kind, id).await
    }
}
