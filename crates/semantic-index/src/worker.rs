use std::sync::atomic::Ordering;
use std::time::Duration;

use tokio::sync::broadcast::error::{RecvError, TryRecvError};

use crate::{SemanticIndex, text};

/// A meeting's content changes in bursts; index once a burst settles.
const DEBOUNCE: Duration = Duration::from_secs(3);
const RECHECK: Duration = Duration::from_secs(5 * 60);
const IDLE_UNLOAD: Duration = Duration::from_secs(10 * 60);
/// Passages embedded per turn with the model, so a search in between waits
/// for one batch at most.
const BATCH: usize = 8;
/// Content and settings changes, and recordings ending (their pending
/// marker lives in `app_settings`).
const WATCHED_TABLES: &[&str] = &["search_index_dirty", "app_settings"];

impl SemanticIndex {
    /// Keeps the index current for as long as it runs. The schema has to be
    /// ready.
    pub async fn run(&self) {
        let mut changes = self.0.config.db.change_notifier().subscribe();
        loop {
            if self.is_enabled().await && self.is_downloaded() {
                if let Err(error) = self.index_pass().await {
                    tracing::warn!(%error, "search by meaning indexing failed");
                }
                self.0.indexing.store(false, Ordering::Relaxed);
                self.unload_if_idle(IDLE_UNLOAD);
            } else {
                self.unload_if_idle(Duration::ZERO);
            }

            let wake = self.0.wake.notified();
            tokio::pin!(wake);
            let keep_running = loop {
                tokio::select! {
                    change = changes.recv() => match change {
                        Ok(change) if WATCHED_TABLES.contains(&change.table.as_str()) => {
                            tokio::time::sleep(DEBOUNCE).await;
                            while let Ok(_) | Err(TryRecvError::Lagged(_)) = changes.try_recv() {}
                            break true;
                        }
                        Ok(_) => {}
                        Err(RecvError::Lagged(_)) => break true,
                        Err(RecvError::Closed) => break false,
                    },
                    _ = &mut wake => break true,
                    _ = tokio::time::sleep(RECHECK) => break true,
                }
            };
            if !keep_running {
                return;
            }
        }
    }

    async fn is_enabled(&self) -> bool {
        anlg_agent_access::semantic_search_enabled(self.pool())
            .await
            .unwrap_or(false)
    }

    async fn index_pass(&self) -> Result<(), String> {
        let (pool, model) = (self.pool(), self.model().id);
        let backlog = anlg_agent_access::semantic_index_backlog(pool, model)
            .await
            .map_err(text)?;
        if backlog.is_empty() {
            // A note that was locked or deleted leaves the count and no work.
            self.tell(false).await;
            return Ok(());
        }
        self.0.indexing.store(true, Ordering::Relaxed);
        self.tell(true).await;
        for session_id in backlog {
            if !self.is_enabled().await {
                break;
            }
            let Some(mut job) = anlg_agent_access::prepare_semantic_index(pool, model, &session_id)
                .await
                .map_err(text)?
            else {
                continue;
            };
            let mut vectors = Vec::new();
            for batch in job.pending_passages().chunks(BATCH) {
                let batch = batch.to_vec();
                vectors.extend(
                    self.embed(move |embedder| embedder.passages(&batch))
                        .await?,
                );
            }
            job.fill(vectors).map_err(text)?;
            if !self.commit_unless_deleted(job).await? {
                break;
            }
            self.tell(true).await;
        }
        self.0.indexing.store(false, Ordering::Relaxed);
        self.tell(false).await;
        Ok(())
    }

    /// Stores a meeting's vectors, unless the model was deleted while they
    /// were computed: `delete` holds `index_lock` while it removes the model
    /// and clears the index. False when the model is gone.
    async fn commit_unless_deleted(
        &self,
        job: anlg_agent_access::SemanticIndexJob,
    ) -> Result<bool, String> {
        let _indexing = self.0.index_lock.lock().await;
        if !self.is_downloaded() {
            return Ok(false);
        }
        anlg_agent_access::commit_semantic_index(self.pool(), self.model().id, job)
            .await
            .map_err(text)?;
        Ok(true)
    }

    async fn tell(&self, indexing: bool) {
        if let Ok(index) = self.index_status().await {
            self.0.host.index_progress(indexing, index);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::{Config, DownloadStatus, Host, MULTILINGUAL_E5_SMALL, SemanticIndexStatus};

    struct Nobody;

    impl Host for Nobody {
        fn download_progress(&self, _: DownloadStatus) {}
        fn index_progress(&self, _: bool, _: SemanticIndexStatus) {}
    }

    #[tokio::test]
    async fn a_meeting_embedded_while_the_model_was_deleted_adds_no_vectors() {
        let db = Arc::new(anlg_db_core::Db::connect_memory_plain().await.unwrap());
        anlg_db_app::prepare_schema(&db).await.unwrap();
        let pool = db.pool();
        sqlx::query("INSERT INTO sessions (id, title) VALUES ('m', 'Budget review')")
            .execute(pool)
            .await
            .unwrap();
        let model = &MULTILINGUAL_E5_SMALL;
        let mut job = anlg_agent_access::prepare_semantic_index(pool, model.id, "m")
            .await
            .unwrap()
            .unwrap();
        let pending = job.pending_passages().len();
        job.fill(vec![vec![1.0; model.dimensions]; pending])
            .unwrap();
        let without_model = tempfile::tempdir().unwrap();
        let index = SemanticIndex::new(
            Config {
                db: db.clone(),
                models_base: without_model.path().to_owned(),
                shared_models_bases: Vec::new(),
                model,
                load: Arc::new(crate::load_model),
            },
            Arc::new(Nobody),
        );

        assert!(!index.commit_unless_deleted(job).await.unwrap());

        let indexed: i64 = sqlx::query_scalar("SELECT count(*) FROM semantic_index_state")
            .fetch_one(pool)
            .await
            .unwrap();
        assert_eq!(indexed, 0);
    }
}
