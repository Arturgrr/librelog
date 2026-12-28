//! What moves the whole library: the backup file, restoring from it, and
//! notes from other apps.

mod commands;
mod error;
mod import;
mod manifest;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use anlg_db_core::Db;
use tauri::Manager;

pub use error::{Error, Result};

const PLUGIN_NAME: &str = "library";

/// Where the app keeps what a backup holds.
pub struct Options {
    /// The folder of the database, captures and annotations.
    pub data_dir: PathBuf,
    pub database: PathBuf,
    /// Where recordings are. Restored ones go to the first.
    pub vaults: Vec<PathBuf>,
    pub dictations: PathBuf,
}

type Stopper = Box<dyn Fn() + Send>;

struct Library {
    db: Arc<Db>,
    options: Options,
    /// What stops the backup, restore or import that is running.
    running: Mutex<Option<Stopper>>,
    /// What the person chooses from before importing.
    preview: Mutex<Option<import::Preview>>,
}

impl Library {
    fn roots(&self) -> anlg_backup::Roots {
        anlg_backup::Roots {
            vaults: self.options.vaults.clone(),
            captures: self.options.data_dir.join("captures"),
            annotations: self.options.data_dir.join("annotations"),
            dictations: self.options.dictations.clone(),
        }
    }

    /// One backup, restore or import at a time.
    fn start(self: &Arc<Self>, stop: impl Fn() + Send + 'static) -> Result<Running> {
        let mut running = self.lock();
        if running.is_some() {
            return Err(Error::Busy);
        }
        *running = Some(Box::new(stop));
        Ok(Running(self.clone()))
    }

    fn stop(&self) {
        if let Some(stop) = self.lock().as_ref() {
            stop();
        }
    }

    fn lock(&self) -> MutexGuard<'_, Option<Stopper>> {
        self.running
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Frees the place when the work ends, however it ends.
struct Running(Arc<Library>);

impl Drop for Running {
    fn drop(&mut self) {
        *self.0.lock() = None;
    }
}

fn make_specta_builder<R: tauri::Runtime>() -> tauri_specta::Builder<R> {
    tauri_specta::Builder::<R>::new()
        .plugin_name(PLUGIN_NAME)
        .commands(tauri_specta::collect_commands![
            commands::create_backup,
            commands::preview_backup,
            commands::restore_backup,
            commands::stop,
            import::preview_import_files,
            import::preview_import_service,
            import::preview_apple_notes,
            import::import_previewed,
            import::read_app_dictations,
            import::read_app_vocabulary,
            import::read_text_replacements,
        ])
        .error_handling(tauri_specta::ErrorHandlingMode::Result)
}

/// `options` is asked for once the app's folders are known.
pub fn init<R: tauri::Runtime>(
    db: Arc<Db>,
    options: impl FnOnce(&tauri::AppHandle<R>) -> Option<Options> + Send + 'static,
) -> tauri::plugin::TauriPlugin<R> {
    let specta_builder = make_specta_builder();

    tauri::plugin::Builder::new(PLUGIN_NAME)
        .invoke_handler(specta_builder.invoke_handler())
        .setup(move |app, _| {
            let options = options(app).ok_or(Error::NoDataFolder)?;
            app.manage(Arc::new(Library {
                db,
                options,
                running: Mutex::new(None),
                preview: Mutex::new(None),
            }));
            Ok(())
        })
        .build()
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

        // Export to a private path: export_types rewrites js/bindings.gen.ts
        // concurrently, so reading the shared file here would race with it.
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
