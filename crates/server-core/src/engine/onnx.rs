//! The app's own sentence model, run in the server so search by meaning
//! ranks the same way on the server as on the notebook.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use anlg_text_embedding::{Embedder, MULTILINGUAL_E5_SMALL as MODEL};
use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use super::{EmbedPurpose, Embeddings, EngineError, EngineResult};

#[derive(Clone)]
pub struct OnnxEmbedder {
    models_dir: PathBuf,
    embedder: Arc<Mutex<Option<Embedder>>>,
}

impl OnnxEmbedder {
    pub fn new(models_dir: PathBuf) -> Self {
        Self {
            models_dir,
            embedder: Arc::default(),
        }
    }

    pub async fn download(&self, http: &reqwest::Client) -> EngineResult<()> {
        let dir = MODEL.dir(&self.models_dir);
        tokio::fs::create_dir_all(&dir)
            .await
            .map_err(|e| EngineError::Failed(e.to_string()))?;
        for file in MODEL.files {
            let target = dir.join(file.name);
            if std::fs::metadata(&target).is_ok_and(|m| m.len() == file.size_bytes) {
                continue;
            }
            let partial = dir.join(format!("{}.part", file.name));
            let response = super::openai::check(http.get(file.url).send().await?).await?;
            let mut out = tokio::fs::File::create(&partial)
                .await
                .map_err(|e| EngineError::Failed(e.to_string()))?;
            let mut hasher = Sha256::new();
            let mut stream = response.bytes_stream();
            while let Some(chunk) = stream.next().await {
                let chunk = chunk?;
                hasher.update(&chunk);
                out.write_all(&chunk)
                    .await
                    .map_err(|e| EngineError::Failed(e.to_string()))?;
            }
            out.flush()
                .await
                .map_err(|e| EngineError::Failed(e.to_string()))?;
            let digest: String = hasher
                .finalize()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            if digest != file.sha256 {
                let _ = tokio::fs::remove_file(&partial).await;
                return Err(EngineError::Failed(format!(
                    "{} did not match its checksum",
                    file.name
                )));
            }
            tokio::fs::rename(&partial, &target)
                .await
                .map_err(|e| EngineError::Failed(e.to_string()))?;
        }
        Ok(())
    }

    pub async fn delete(&self) -> EngineResult<()> {
        *self.embedder.lock().unwrap_or_else(PoisonError::into_inner) = None;
        let _ = tokio::fs::remove_dir_all(MODEL.dir(&self.models_dir)).await;
        Ok(())
    }

    pub async fn embed(&self, texts: &[String], purpose: EmbedPurpose) -> EngineResult<Embeddings> {
        if !MODEL.is_downloaded(&self.models_dir) {
            return Err(EngineError::NotConfigured("the search by meaning model"));
        }
        let embedder = self.embedder.clone();
        let models_dir = self.models_dir.clone();
        let texts = texts.to_vec();
        let vectors = tokio::task::spawn_blocking(move || {
            let mut slot = embedder.lock().unwrap_or_else(PoisonError::into_inner);
            let embedder = match &mut *slot {
                Some(embedder) => embedder,
                empty => empty.insert(Embedder::load(&MODEL, &models_dir)?),
            };
            match purpose {
                EmbedPurpose::Passage => embedder.embed_passages(&texts),
                EmbedPurpose::Query => texts.iter().map(|t| embedder.embed_query(t)).collect(),
            }
        })
        .await
        .map_err(|e| EngineError::Failed(e.to_string()))?
        .map_err(|e| EngineError::Failed(e.to_string()))?;
        Ok(Embeddings {
            model: MODEL.id.to_string(),
            vectors,
        })
    }
}
