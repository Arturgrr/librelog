//! Search by meaning on this computer: downloads the sentence model when
//! asked, indexes meetings in the background while the "Search by meaning"
//! setting is on, and answers searches.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anlg_model_downloader::DownloadStatus;
use anlg_semantic_index::{
    Config, Host, MULTILINGUAL_E5_SMALL as MODEL, SemanticIndex, load_model,
};
use tauri::{Manager, Wry};
use tauri_specta::Event;

mod commands;

pub use anlg_agent_access::{SemanticIndexStatus, SemanticSearchInput, SemanticSearchPage};

const PLUGIN_NAME: &str = "semantic-search";

/// The model download as one progress, its files weighted by size.
#[derive(Debug, Clone, serde::Serialize, specta::Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct SemanticDownloadProgress {
    pub status: DownloadStatus,
}

#[derive(Debug, Clone, serde::Serialize, specta::Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct SemanticIndexProgress {
    pub indexing: bool,
    pub index: SemanticIndexStatus,
}

#[derive(Debug, Clone, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SemanticStatus {
    pub model_name: String,
    pub model_size_bytes: u64,
    pub downloaded: bool,
    pub downloading: bool,
    pub indexing: bool,
    pub index: SemanticIndexStatus,
}

struct Events<R: tauri::Runtime>(tauri::AppHandle<R>);

impl<R: tauri::Runtime> Host for Events<R> {
    fn download_progress(&self, status: DownloadStatus) {
        let _ = SemanticDownloadProgress { status }.emit(&self.0);
    }

    fn index_progress(&self, indexing: bool, index: SemanticIndexStatus) {
        let _ = SemanticIndexProgress { indexing, index }.emit(&self.0);
    }
}

async fn wait_for_database<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> bool {
    loop {
        if let Some(runtime) = app.try_state::<tauri_plugin_db::ManagedState>() {
            return match runtime.wait_until_ready().await {
                Ok(()) => true,
                Err(error) => {
                    tracing::error!(%error, "search by meaning waiting for the database failed");
                    false
                }
            };
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn make_specta_builder<R: tauri::Runtime>() -> tauri_specta::Builder<R> {
    tauri_specta::Builder::<R>::new()
        .plugin_name(PLUGIN_NAME)
        .commands(tauri_specta::collect_commands![
            commands::status::<Wry>,
            commands::download_model::<Wry>,
            commands::cancel_download::<Wry>,
            commands::delete_model::<Wry>,
            commands::search::<Wry>,
        ])
        .events(tauri_specta::collect_events![
            SemanticDownloadProgress,
            SemanticIndexProgress,
        ])
        .error_handling(tauri_specta::ErrorHandlingMode::Result)
}

/// `models_base` is the `models` folder beside the database, where the CLI
/// also finds the model.
pub fn init<R: tauri::Runtime>(
    db: Arc<anlg_db_core::Db>,
    models_base: PathBuf,
) -> tauri::plugin::TauriPlugin<R> {
    let specta_builder = make_specta_builder();

    tauri::plugin::Builder::new(PLUGIN_NAME)
        .invoke_handler(specta_builder.invoke_handler())
        .setup(move |app, _api| {
            specta_builder.mount_events(app);
            let config = Config {
                db,
                models_base,
                shared_models_bases: Vec::new(),
                model: &MODEL,
                load: Arc::new(load_model),
            };
            let index = SemanticIndex::new(config, Arc::new(Events(app.clone())));
            app.manage(index.clone());
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                if wait_for_database(&app).await {
                    index.run().await;
                }
            });
            Ok(())
        })
        .build()
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn export_types() {
        const OUTPUT_FILE: &str = "./js/bindings.gen.ts";

        make_specta_builder::<tauri::Wry>()
            .export(
                specta_typescript::Typescript::default()
                    .formatter(specta_typescript::formatter::prettier)
                    .bigint(specta_typescript::BigIntExportBehavior::Number),
                OUTPUT_FILE,
            )
            .unwrap();

        let content = std::fs::read_to_string(OUTPUT_FILE).unwrap();
        std::fs::write(OUTPUT_FILE, format!("// @ts-nocheck\n{content}")).unwrap();
    }
}
