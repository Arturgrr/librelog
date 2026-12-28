use std::sync::Arc;

use ractor::ActorCell;
use tauri::{Manager, Wry};

mod commands;
mod ext;
mod types;

pub use anlg_local_stt_engine::*;
pub use ext::LocalSttPluginExt;
pub use types::*;

#[derive(Default)]
pub struct InitOptions {
    pub parent_supervisor: Option<ActorCell>,
}

const PLUGIN_NAME: &str = "local-stt";

fn make_specta_builder<R: tauri::Runtime>() -> tauri_specta::Builder<R> {
    tauri_specta::Builder::<R>::new()
        .plugin_name(PLUGIN_NAME)
        .commands(tauri_specta::collect_commands![
            commands::models_dir::<Wry>,
            commands::soniqo_model_dir::<Wry>,
            commands::is_model_downloaded::<Wry>,
            commands::is_model_downloading::<Wry>,
            commands::download_model::<Wry>,
            commands::cancel_download::<Wry>,
            commands::delete_model::<Wry>,
            commands::get_server_for_model::<Wry>,
            commands::get_servers::<Wry>,
            commands::start_server::<Wry>,
            commands::stop_server::<Wry>,
            commands::list_supported_models::<Wry>,
            commands::inspect_custom_model_path::<Wry>,
            commands::find_cached_models::<Wry>,
            commands::use_cached_model::<Wry>,
            commands::start_server_for_path::<Wry>,
            commands::start_feature_server::<Wry>,
            commands::list_stt_devices::<Wry>,
            commands::forget_stt_gpu_failures::<Wry>,
            commands::hold_model::<Wry>,
            commands::release_model_hold::<Wry>,
            commands::set_model_unload,
            commands::set_network_proxy,
            commands::foundry_local_endpoint,
        ])
        .events(tauri_specta::collect_events![
            types::DownloadProgressPayload,
        ])
        .typ::<anlg_whisper_local_model::WhisperModel>()
        .error_handling(tauri_specta::ErrorHandlingMode::Result)
}

pub fn init<R: tauri::Runtime>(options: InitOptions) -> tauri::plugin::TauriPlugin<R> {
    let specta_builder = make_specta_builder();

    tauri::plugin::Builder::new(PLUGIN_NAME)
        .invoke_handler(specta_builder.invoke_handler())
        .setup(move |app, _api| {
            specta_builder.mount_events(app);

            {
                use tauri_plugin_settings::SettingsPluginExt;
                let state_dir = app.settings().global_base().ok();
                anlg_local_stt_engine::configure(
                    state_dir.as_ref().map(|dir| dir.as_std_path()),
                    &app.package_info().version.to_string(),
                );
            }

            let models = LocalStt::new(Arc::new(ext::Host(app.app_handle().clone())));
            app.manage(models.clone());

            let parent = options.parent_supervisor.clone();
            tauri::async_runtime::spawn(async move {
                match models.start(parent).await {
                    Ok(()) => tracing::info!("stt_supervisor_spawned"),
                    Err(e) => tracing::error!("failed_to_spawn_stt_supervisor: {:?}", e),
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
