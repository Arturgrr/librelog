//! Annotate in the app: `anlg_annotate_engine`'s recordings behind commands
//! and events, with Tauri windows for the ink and the capsule on Linux and
//! Windows. The frontend drives a recording, and transcribes its narration in
//! between `stop` and `finalize`.

mod commands;
mod events;
#[cfg(target_os = "linux")]
mod gstreamer;
mod host;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod windows;

use std::path::PathBuf;

pub use anlg_annotate_engine::{Error, Stopped};
pub use events::*;

use anlg_annotate_engine::Annotate;
use tauri::Manager;

const PLUGIN_NAME: &str = "annotate";

/// Discards whatever records, starts or finishes, for an app that is
/// quitting; returns at once when nothing does or Annotate isn't running.
/// Await it before exiting, off the main thread: the native layer closes its
/// windows there.
pub async fn shutdown<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    let Some(annotate) = app.try_state::<Annotate>() else {
        return;
    };
    let annotate = annotate.inner().clone();
    annotate.shutdown().await;
}

fn make_specta_builder<R: tauri::Runtime>() -> tauri_specta::Builder<R> {
    tauri_specta::Builder::<R>::new()
        .plugin_name(PLUGIN_NAME)
        .commands(tauri_specta::collect_commands![
            commands::screen_recording::<tauri::Wry>,
            commands::request_screen_recording::<tauri::Wry>,
            commands::open_screen_recording_settings::<tauri::Wry>,
            commands::start::<tauri::Wry>,
            commands::import_video::<tauri::Wry>,
            commands::stop::<tauri::Wry>,
            commands::finalize::<tauri::Wry>,
            commands::cancel::<tauri::Wry>,
            commands::set_ink_mode::<tauri::Wry>,
            commands::toggle_pen::<tauri::Wry>,
            commands::status::<tauri::Wry>,
            commands::set_retention::<tauri::Wry>,
            commands::annotations_dir::<tauri::Wry>,
            commands::latest::<tauri::Wry>,
            commands::list::<tauri::Wry>,
            commands::surface::<tauri::Wry>,
            commands::ink_pointer::<tauri::Wry>,
            commands::ink_escape::<tauri::Wry>,
            commands::ink_scroll::<tauri::Wry>,
            commands::capsule_pressed::<tauri::Wry>,
            commands::surface_ready::<tauri::Wry>,
            commands::forget_screen_choice::<tauri::Wry>,
        ])
        .events(tauri_specta::collect_events![
            AnnotateEvent,
            AnnotateSurface,
            AnnotateLevel
        ])
        .error_handling(tauri_specta::ErrorHandlingMode::Result)
}

/// `root` holds the annotations, one folder each; without one they go in
/// the app data directory's `annotations`.
pub fn init(root: Option<PathBuf>) -> tauri::plugin::TauriPlugin<tauri::Wry> {
    let specta_builder = make_specta_builder();

    tauri::plugin::Builder::new(PLUGIN_NAME)
        .invoke_handler(specta_builder.invoke_handler())
        .setup(move |app, _api| {
            specta_builder.mount_events(app);
            let root = match root {
                Some(root) => root,
                None => app.path().app_data_dir()?.join("annotations"),
            };
            app.manage(Annotate::new(
                host::AppHost::new(app.clone()),
                root,
                tauri::async_runtime::handle().inner(),
            ));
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
