use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use anlg_local_llm::{LlmModel, LocalLlm, ServerState};
use anlg_model_downloader::DownloadStatus;
use futures_util::future::BoxFuture;
use tauri::{Manager, Runtime};
use tauri_specta::Event;

use crate::{LlmDownloadProgress, LlmServerStateChanged};

pub type CaptureProbe = Arc<dyn Fn() -> Pin<Box<dyn Future<Output = bool> + Send>> + Send + Sync>;

pub(crate) struct Host<R: Runtime> {
    pub(crate) app: tauri::AppHandle<R>,
    pub(crate) capture_active: Option<CaptureProbe>,
}

impl<R: Runtime> anlg_local_llm::Host for Host<R> {
    fn progress(&self, model: LlmModel, status: DownloadStatus) {
        let _ = LlmDownloadProgress { model, status }.emit(&self.app);
    }

    fn server_changed(&self, state: &ServerState) {
        let _ = LlmServerStateChanged {
            state: state.clone(),
        }
        .emit(&self.app);
    }

    fn capture_active(&self) -> BoxFuture<'_, bool> {
        Box::pin(async {
            match &self.capture_active {
                Some(probe) => probe().await,
                None => false,
            }
        })
    }

    fn intelligence_disabled(&self) -> BoxFuture<'_, Result<bool, String>> {
        Box::pin(async {
            let Some(db) = self.app.try_state::<tauri_plugin_db::ManagedState>() else {
                return Ok(false);
            };
            sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM managed_app_settings WHERE id = 'intelligence_disabled' AND value_json = 'true') \
                 OR EXISTS(SELECT 1 FROM app_settings WHERE id = 'intelligence_disabled' AND value_json = 'true')",
            )
            .fetch_one(db.pool())
            .await
            .map_err(|error| error.to_string())
        })
    }

    fn speculative(&self) -> BoxFuture<'_, bool> {
        Box::pin(async {
            let Some(db) = self.app.try_state::<tauri_plugin_db::ManagedState>() else {
                return false;
            };
            sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(SELECT 1 FROM app_settings WHERE id = 'local_llm_speculative' AND value_json = 'true')",
            )
            .fetch_one(db.pool())
            .await
            .unwrap_or_else(|error| {
                tracing::warn!(%error, "could not read local_llm_speculative");
                false
            })
        })
    }
}

pub trait LocalLlmPluginExt<R: Runtime> {
    fn local_llm(&self) -> LocalLlm;
}

impl<R: Runtime, T: Manager<R>> LocalLlmPluginExt<R> for T {
    fn local_llm(&self) -> LocalLlm {
        self.state::<LocalLlm>().inner().clone()
    }
}
