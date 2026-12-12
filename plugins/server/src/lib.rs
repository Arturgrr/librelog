//! Librelog servers in the app: pairing, signing in to Librelog Cloud,
//! keeping the local library in step with a space, and reaching the
//! server's API.
//!
//! Connections are listed in `servers.json` in the app's data folder; device
//! tokens and recovery keys live in the system's secure store.

mod commands;
mod manifest;
mod store;

use std::sync::Arc;
use std::time::Duration;

pub use store::Connection;
use tauri::Manager;
use tauri_specta::Event;

const PLUGIN_NAME: &str = "server";
const SYNC_EVERY: Duration = Duration::from_secs(60);

pub(crate) struct State {
    pub db: Arc<anlg_db_core::Db>,
    pub store: store::Store,
    /// One sync at a time per app, whoever asks.
    pub syncing: tokio::sync::Mutex<()>,
}

fn make_specta_builder<R: tauri::Runtime>() -> tauri_specta::Builder<R> {
    tauri_specta::Builder::<R>::new()
        .plugin_name(PLUGIN_NAME)
        .commands(tauri_specta::collect_commands![
            commands::probe::<tauri::Wry>,
            commands::pair::<tauri::Wry>,
            commands::cloud_login_start::<tauri::Wry>,
            commands::cloud_login_verify::<tauri::Wry>,
            commands::connections::<tauri::Wry>,
            commands::disconnect::<tauri::Wry>,
            commands::request::<tauri::Wry>,
            commands::bind_space::<tauri::Wry>,
            commands::sync_now::<tauri::Wry>,
            commands::upload_file::<tauri::Wry>,
            commands::claim_mcp::<tauri::Wry>,
        ])
        .events(tauri_specta::collect_events![commands::ServerSynced])
        .error_handling(tauri_specta::ErrorHandlingMode::Result)
}

pub fn init<R: tauri::Runtime>(db: Arc<anlg_db_core::Db>) -> tauri::plugin::TauriPlugin<R> {
    let specta_builder = make_specta_builder();

    tauri::plugin::Builder::new(PLUGIN_NAME)
        .invoke_handler(specta_builder.invoke_handler())
        .setup(move |app, _| {
            specta_builder.mount_events(app);
            let dir = app.path().app_data_dir()?;
            let service = format!("{}.servers", app.config().identifier);
            app.manage(Arc::new(State {
                db,
                store: store::Store::new(dir.join("servers.json"), service),
                syncing: tokio::sync::Mutex::new(()),
            }));
            let handle = app.app_handle().clone();
            tauri::async_runtime::spawn(async move {
                let mut tick = tokio::time::interval(SYNC_EVERY);
                tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                loop {
                    tick.tick().await;
                    sync_all(&handle).await;
                }
            });
            Ok(())
        })
        .build()
}

/// Syncs every connection bound to a space, quietly: errors are kept on the
/// connection for the app to show.
async fn sync_all<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    let Some(state) = app.try_state::<Arc<State>>() else {
        return;
    };
    let Some(runtime) = app.try_state::<tauri_plugin_db::ManagedState>() else {
        return;
    };
    if runtime.wait_until_ready().await.is_err() {
        return;
    }
    let state = Arc::clone(&state);
    let Ok(connections) = state.store.list() else {
        return;
    };
    for connection in connections.into_iter().filter(|c| c.space_id.is_some()) {
        match commands::sync_connection(app, &state, &connection.id).await {
            Ok(outcome) => {
                let _ = outcome.emit(app);
            }
            Err(error) => tracing::warn!(%error, "server sync failed"),
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn command_manifest_is_single_source() {
        let mut manifest_commands: Vec<String> = crate::manifest::COMMANDS
            .iter()
            .map(|command| command.to_string())
            .collect();
        manifest_commands.sort_unstable();

        let bindings_path = std::env::temp_dir().join(format!(
            "anlg-{PLUGIN_NAME}-manifest-sync-{}.ts",
            std::process::id()
        ));
        make_specta_builder::<tauri::Wry>()
            .export(
                specta_typescript::Typescript::default()
                    .bigint(specta_typescript::BigIntExportBehavior::Number),
                &bindings_path,
            )
            .unwrap();
        let bindings = std::fs::read_to_string(&bindings_path).unwrap();
        let _ = std::fs::remove_file(&bindings_path);
        let prefix = format!("plugin:{PLUGIN_NAME}|");
        let mut binding_commands: Vec<String> = bindings
            .split(prefix.as_str())
            .skip(1)
            .filter_map(|rest| rest.split('"').next().map(str::to_string))
            .collect();
        binding_commands.sort_unstable();
        binding_commands.dedup();
        assert_eq!(
            binding_commands, manifest_commands,
            "generated bindings drifted from src/manifest.rs"
        );

        let mut permission_commands: Vec<String> =
            std::fs::read_dir("./permissions/autogenerated/commands")
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .filter(|path| path.extension().is_some_and(|ext| ext == "toml"))
                .filter_map(|path| {
                    path.file_stem()
                        .map(|stem| stem.to_string_lossy().into_owned())
                })
                .collect();
        permission_commands.sort_unstable();
        assert_eq!(
            permission_commands, manifest_commands,
            "generated permissions drifted from src/manifest.rs"
        );
    }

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
