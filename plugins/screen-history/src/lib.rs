//! The screen history: the replay (the last seconds of the screen, held in
//! memory and saved with a shortcut) and the screen memory (pictures of the
//! window in front every few seconds, searchable by the text in them). Both
//! are off until turned on, run only on this computer, and ask
//! [`watch`] about the window in front before they keep anything.

mod commands;
mod error;
mod lock;
mod memory;
mod replay;
mod watch;

use std::path::{Path, PathBuf};
use std::sync::Arc;

pub use error::*;

use tauri::Manager;
use tauri_specta::Event;

pub use memory::{MemoryPhase, MemorySettings, MemoryStatus};
pub use replay::{ReplayPhase, ReplaySettings, ReplayStatus};
pub use watch::Hold;

const PLUGIN_NAME: &str = "screen-history";

/// Where both stand.
#[derive(Clone, Debug, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct HistoryStatus {
    pub replay: ReplayStatus,
    pub memory: MemoryStatus,
}

/// Sent whenever one of them starts, stops, holds or fails.
#[derive(Clone, Debug, serde::Serialize, specta::Type, tauri_specta::Event)]
pub struct HistoryChanged(pub HistoryStatus);

struct Services {
    replay: Arc<replay::Replay>,
    memory: Arc<memory::Memory>,
}

impl Services {
    fn status(&self) -> HistoryStatus {
        HistoryStatus {
            replay: self.replay.status(),
            memory: self.memory.status(),
        }
    }
}

/// Stops both, for an app that is quitting: what the replay holds is gone.
pub async fn shutdown<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    let Some(services) = app.try_state::<Services>() else {
        return;
    };
    let (replay, memory) = (services.replay.clone(), services.memory.clone());
    memory.stop();
    let _ = tauri::async_runtime::spawn_blocking(move || replay.stop()).await;
}

/// `dir`, only for this person to open.
fn private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// A new file only for this person to read.
fn create_private(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    create_private(path)?.write_all(bytes)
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
            let changed = || {
                let app = app.clone();
                move || {
                    let _ = HistoryChanged(app.state::<Services>().status()).emit(&app);
                }
            };
            app.manage(Services {
                replay: Arc::new(replay::Replay::new(root.join("replays"), changed())),
                memory: Arc::new(memory::Memory::new(root.join("screen-memory"), changed())),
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
