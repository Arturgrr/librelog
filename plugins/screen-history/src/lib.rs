//! The commands and events of `anlg_screen_history`: the replay and the screen
//! memory.

mod commands;

use std::path::PathBuf;
use std::sync::Arc;

pub use anlg_screen_history::*;

use tauri::Manager;
use tauri_specta::Event;

const PLUGIN_NAME: &str = "screen-history";

/// Sent whenever one of them starts, stops, holds or fails.
#[derive(Clone, Debug, serde::Serialize, specta::Type, tauri_specta::Event)]
pub struct HistoryChanged(pub HistoryStatus);

/// Stops both, for an app that is quitting: what the replay holds is gone.
pub async fn shutdown<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    let Some(history) = app.try_state::<Arc<ScreenHistory>>() else {
        return;
    };
    let history = history.inner().clone();
    let _ = tauri::async_runtime::spawn_blocking(move || history.stop()).await;
}

fn make_specta_builder<R: tauri::Runtime>() -> tauri_specta::Builder<R> {
    tauri_specta::Builder::<R>::new()
        .plugin_name(PLUGIN_NAME)
        .commands(tauri_specta::collect_commands![
            commands::status::<tauri::Wry>,
            commands::configure_replay::<tauri::Wry>,
            commands::save_replay::<tauri::Wry>,
            commands::replays_dir::<tauri::Wry>,
            commands::configure_memory::<tauri::Wry>,
            commands::set_memory_paused::<tauri::Wry>,
            commands::search_memory::<tauri::Wry>,
            commands::memory_picture::<tauri::Wry>,
            commands::memory_day::<tauri::Wry>,
            commands::memory_usage::<tauri::Wry>,
            commands::save_recap::<tauri::Wry>,
            commands::delete_moment::<tauri::Wry>,
            commands::delete_memory::<tauri::Wry>,
        ])
        .events(tauri_specta::collect_events![HistoryChanged])
        .error_handling(tauri_specta::ErrorHandlingMode::Result)
}

/// `root` holds the `replays` and `screen-memory` folders; without one they
/// go in the app data directory.
pub fn init(root: Option<PathBuf>) -> tauri::plugin::TauriPlugin<tauri::Wry> {
    let specta_builder = make_specta_builder();

    tauri::plugin::Builder::new(PLUGIN_NAME)
        .invoke_handler(specta_builder.invoke_handler())
        .setup(move |app, _api| {
            specta_builder.mount_events(app);
            let root = match root {
                Some(root) => root,
                None => app.path().app_data_dir()?,
            };
            let handle = app.clone();
            app.manage(Arc::new(ScreenHistory::new(&root, move || {
                let status = handle.state::<Arc<ScreenHistory>>().status();
                let _ = HistoryChanged(status).emit(&handle);
            })));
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
