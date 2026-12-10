//! Search by meaning without the desktop app: the query's vector comes from
//! the model the app downloaded beside its database, and is ranked against
//! the passages the app indexed.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use anlg_agent_access::{SemanticSearchInput, SemanticSearchPage};
use anlg_text_embedding::{Embedder, MULTILINGUAL_E5_SMALL as MODEL};

use crate::{Error, Result};

const OFF: &str =
    "Search by meaning is off. Turn on Settings > Assistant > Search by meaning in Librelog";
const NOT_INDEXED: &str = "Search by meaning has no indexed meetings yet. Turn on Settings > Assistant > Search by meaning in Librelog and let it index your meetings";

/// Where the desktop app keeps downloaded models for this database.
pub fn models_base(database: &Path) -> PathBuf {
    database.parent().unwrap_or(Path::new(".")).join("models")
}

/// Loads the model at the first query and keeps it for the next ones.
#[derive(Clone)]
pub struct QueryEmbedder {
    models_base: PathBuf,
    embedder: Arc<Mutex<Option<Embedder>>>,
}

impl QueryEmbedder {
    pub fn new(models_base: PathBuf) -> Self {
        Self {
            models_base,
            embedder: Arc::default(),
        }
    }

    pub async fn search(
        &self,
        pool: &sqlx::SqlitePool,
        input: SemanticSearchInput,
    ) -> Result<SemanticSearchPage> {
        if input.query.trim().is_empty() {
            return Err(Error::InvalidRequest(
                "search by meaning needs a query".into(),
            ));
        }
        if !anlg_agent_access::semantic_search_enabled(pool).await? {
            return Err(Error::SemanticSearchUnavailable(OFF.into()));
        }
        let index = anlg_agent_access::semantic_index_status(pool, MODEL.id).await?;
        if index.indexed_meetings == 0 {
            return Err(Error::SemanticSearchUnavailable(NOT_INDEXED.into()));
        }
        if !MODEL.is_downloaded(&self.models_base) {
            return Err(Error::SemanticSearchUnavailable(format!(
                "The search by meaning model is not in {}. Turn on Settings > Assistant > Search by meaning in Librelog to download it",
                MODEL.dir(&self.models_base).display()
            )));
        }
        let embedder = self.embedder.clone();
        let models_base = self.models_base.clone();
        let query = input.query.clone();
        let vector = tokio::task::spawn_blocking(move || {
            let mut embedder = embedder.lock().unwrap_or_else(PoisonError::into_inner);
            let embedder = match &mut *embedder {
                Some(embedder) => embedder,
                empty => empty.insert(Embedder::load(&MODEL, &models_base)?),
            };
            embedder.embed_query(&query)
        })
        .await
        .map_err(|error| Error::operation("search by meaning", error.to_string()))?
        .map_err(|error| {
            Error::SemanticSearchUnavailable(format!(
                "The search by meaning model could not run: {error}"
            ))
        })?;
        let meetings = anlg_agent_access::semantic_search(pool, MODEL.id, &vector, &input).await?;
        Ok(SemanticSearchPage { meetings, index })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn reports_the_setting_off_then_a_missing_index_and_then_a_missing_model() {
        let db = anlg_db_core::Db::connect_memory_plain().await.unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        let models = tempfile::tempdir().unwrap();
        let embedder = QueryEmbedder::new(models.path().to_path_buf());
        let input = SemanticSearchInput {
            query: "budget".into(),
            ..Default::default()
        };

        let error = embedder.search(db.pool(), input.clone()).await.unwrap_err();
        assert_eq!(error.code(), "semantic_search_unavailable");
        assert!(error.to_string().contains("is off"));

        sqlx::query("INSERT INTO app_settings (id, value_json) VALUES ('semantic_search', 'true')")
            .execute(db.pool())
            .await
            .unwrap();
        let error = embedder.search(db.pool(), input.clone()).await.unwrap_err();
        assert_eq!(error.code(), "semantic_search_unavailable");
        assert!(error.to_string().contains("no indexed meetings"));

        sqlx::query("INSERT INTO sessions (id, title) VALUES ('m', 'Meeting')")
            .execute(db.pool())
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO semantic_index_state (session_id, model, generation)
             SELECT 'm', ?, generation FROM search_index_dirty WHERE entity_id = 'm'",
        )
        .bind(MODEL.id)
        .execute(db.pool())
        .await
        .unwrap();
        let error = embedder.search(db.pool(), input).await.unwrap_err();
        assert_eq!(error.code(), "semantic_search_unavailable");
        assert!(error.to_string().contains("model is not in"));
    }
}
