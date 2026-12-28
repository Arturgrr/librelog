use std::path::PathBuf;

use anlg_local_stt_engine::LocalStt;
use anlg_model_downloader::DownloadStatus;
use futures_util::future::BoxFuture;
use tauri::{Manager, Runtime};
use tauri_specta::Event;

use crate::{LocalModel, types::DownloadProgressPayload};

pub(crate) struct Host<R: Runtime>(pub(crate) tauri::AppHandle<R>);

impl<R: Runtime> anlg_local_stt_engine::Host for Host<R> {
    fn models_base(&self) -> PathBuf {
        use tauri_plugin_settings::SettingsPluginExt;
        self.0
            .settings()
            .global_base()
            .map(|base| base.join("models").into_std_path_buf())
            .unwrap_or_else(|_| dirs::data_dir().unwrap_or_default().join("models"))
    }

    fn progress(&self, model: &LocalModel, status: DownloadStatus) {
        let payload = DownloadProgressPayload {
            model: model.clone(),
            status,
        };
        let _ = payload.emit(&self.0);
    }

    fn stored_device(&self) -> BoxFuture<'_, Option<String>> {
        Box::pin(async {
            let db = self.0.try_state::<tauri_plugin_db::ManagedState>()?;
            sqlx::query_scalar("SELECT value_json FROM app_settings WHERE id = 'local_stt_device'")
                .fetch_optional(db.pool())
                .await
                .unwrap_or_else(|error| {
                    tracing::warn!(%error, "could not read local_stt_device");
                    None
                })
        })
    }
}

pub trait LocalSttPluginExt<R: Runtime> {
    fn local_stt(&self) -> LocalStt;
}

impl<R: Runtime, T: Manager<R>> LocalSttPluginExt<R> for T {
    fn local_stt(&self) -> LocalStt {
        self.state::<LocalStt>().inner().clone()
    }
}
