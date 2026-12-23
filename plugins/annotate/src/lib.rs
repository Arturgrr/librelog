//! Annotate: record the screen while drawing over it in red and talking,
//! then turn it into a bundle a coding agent reads (`anlg_annotate_core`). This
//! plugin owns the recording session and the narration; the frontend drives
//! it and transcribes the narration in between `stop` and `finalize`. The
//! native layer is `anlg_annotate_macos` on macOS and [`overlay`] on Linux
//! (Capture's recorder and GStreamer) and Windows (`anlg_screen_movie`), with
//! Tauri windows for the ink and the capsule.

mod audio;
#[cfg(target_os = "macos")]
mod awake;
mod bundle;
mod commands;
mod error;
mod events;
mod native;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod overlay;
mod session;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

pub use error::*;
pub use events::*;

use tauri::Manager;
use tauri_specta::Event;

use session::Session;

const PLUGIN_NAME: &str = "annotate";
const RETENTION_EVERY: Duration = Duration::from_secs(60 * 60);
/// How long quitting waits for a recording to be discarded.
const SHUTDOWN_WITHIN: Duration = Duration::from_secs(5);

/// Discards whatever records, starts or finishes, for an app that is
/// quitting; returns at once when nothing does or Annotate isn't running.
/// Await it before exiting, off the main thread: the native layer closes its
/// windows there.
pub async fn shutdown<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    let Some(session) = app.try_state::<Arc<Session>>() else {
        return;
    };
    let session = session.inner().clone();
    session.shutdown(SHUTDOWN_WITHIN).await;
}

async fn blocking_native<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, anlg_annotate_macos::AnnotateError> + Send + 'static,
) -> Result<T, Error> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|error| Error::Task(error.to_string()))?
        .map_err(Error::from)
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

#[cfg(any(target_os = "linux", target_os = "windows"))]
fn system(app: &tauri::AppHandle<tauri::Wry>, root: &std::path::Path) -> Arc<dyn native::Native> {
    match overlay::desktop(app.clone(), root) {
        Ok(overlay) => {
            let overlay = Arc::new(overlay);
            app.manage(overlay.clone());
            overlay
        }
        Err(error) => {
            tracing::warn!(%error, "annotate could not start");
            Arc::new(native::System)
        }
    }
}

#[cfg(target_os = "macos")]
fn awake() -> Box<dyn Send> {
    Box::new(awake::Activity::begin(
        "Recording and preparing an annotation",
    ))
}

#[cfg(not(target_os = "macos"))]
fn awake() -> Box<dyn Send> {
    Box::new(())
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn system(_app: &tauri::AppHandle<tauri::Wry>, _root: &std::path::Path) -> Arc<dyn native::Native> {
    Arc::new(native::System)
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
            let emitter = app.clone();
            // Escape changes reach the shortcut in the order the session made them.
            let (escape, mut escapes) = tokio::sync::mpsc::unbounded_channel::<bool>();
            let shortcuts = app.clone();
            tauri::async_runtime::spawn(async move {
                while let Some(on) = escapes.recv().await {
                    if let Err(error) =
                        tauri_plugin_shortcut::set_annotate_escape(&shortcuts, on).await
                    {
                        tracing::warn!(%error, "annotate escape");
                    }
                }
            });
            // So do the pen shortcut's, held only while recording.
            let (pen, mut pens) = tokio::sync::mpsc::unbounded_channel::<bool>();
            let shortcuts = app.clone();
            tauri::async_runtime::spawn(async move {
                while let Some(recording) = pens.recv().await {
                    if let Err(error) =
                        tauri_plugin_shortcut::set_annotate_pen(&shortcuts, recording).await
                    {
                        tracing::warn!(%error, "annotate pen shortcut");
                    }
                }
            });
            let session = Arc::new(Session::new(
                system(app, &root),
                Arc::new(audio::HostClock),
                root,
                Arc::new(move |event: AnnotateEvent| {
                    let _ = event.emit(&emitter);
                }),
                Arc::new(move |on| {
                    let _ = escape.send(on);
                }),
                Arc::new(move |recording| {
                    let _ = pen.send(recording);
                }),
                Arc::new(awake),
            ));
            app.manage(session.clone());
            tauri::async_runtime::spawn(async move {
                let mut every = tokio::time::interval(RETENTION_EVERY);
                every.tick().await;
                loop {
                    every.tick().await;
                    session.run_retention().await;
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
