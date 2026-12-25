//! Capture: screenshots, screen recordings (MP4) and GIFs, the cards they
//! leave in the screen's corner, and the option to turn macOS's own
//! screenshot shortcuts off. This plugin owns names and destinations, the
//! index of recent captures, thumbnails, GIF conversion, copying, cards and
//! the native event poll; the frontend maps shortcuts and settings to its
//! commands. The native layer is `anlg_annotate_macos::capture` on macOS
//! and [`linux`] (portals, GStreamer and Tauri windows) on Linux.

mod commands;
mod edit;
mod error;
mod events;
mod export;
mod library;
#[cfg(target_os = "linux")]
mod linux;
mod native;
mod process;
mod session;
mod system;
mod types;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

pub use edit::*;
pub use error::*;
pub use events::*;
#[cfg(target_os = "linux")]
pub use linux::recorder;
pub use types::*;

use anlg_capture_core::Layout;
use tauri::Manager;
use tauri_specta::Event;

use session::Session;

const PLUGIN_NAME: &str = "capture";
/// The longest a recording may ask to run: a long meeting.
pub const MAX_LONG_RECORDING_S: u32 = 6 * 60 * 60;
/// How long quitting waits to keep a recording (or cancel a selector):
/// inside the app's 10 s wait for the frontend and its 12 s hard exit.
const SHUTDOWN_WITHIN: Duration = Duration::from_secs(9);

/// Closes the cards and cancels whatever selects or records, for an app
/// that is quitting; returns at once when nothing does or Capture isn't
/// running. Await it before exiting, off the main thread: the native layer
/// closes its windows there.
pub async fn shutdown<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    let Some(session) = app.try_state::<Arc<Session>>() else {
        return;
    };
    let session = session.inner().clone();
    session.shutdown(SHUTDOWN_WITHIN).await;
}

/// Stops every GStreamer pipeline Capture started (on Linux), for an app
/// that is exiting: each is asked to finish, which finalizes a recording's
/// file, and killed when it has not after `within`. Blocks for at most
/// about `within`; nothing to do elsewhere.
pub fn stop_pipelines(within: Duration) {
    #[cfg(target_os = "linux")]
    linux::stop_pipelines(within);
    #[cfg(not(target_os = "linux"))]
    let _ = within;
}

fn make_specta_builder<R: tauri::Runtime>() -> tauri_specta::Builder<R> {
    tauri_specta::Builder::<R>::new()
        .plugin_name(PLUGIN_NAME)
        .commands(tauri_specta::collect_commands![
            commands::status::<tauri::Wry>,
            commands::screenshot::<tauri::Wry>,
            commands::start_recording::<tauri::Wry>,
            commands::stop_recording::<tauri::Wry>,
            commands::cancel_recording::<tauri::Wry>,
            commands::list_captures::<tauri::Wry>,
            commands::delete_capture::<tauri::Wry>,
            commands::copy_capture::<tauri::Wry>,
            commands::save_capture_as::<tauri::Wry>,
            commands::save_edited::<tauri::Wry>,
            commands::show_card::<tauri::Wry>,
            commands::show_annotation_card::<tauri::Wry>,
            commands::set_meeting::<tauri::Wry>,
            commands::card_attached::<tauri::Wry>,
            commands::close_card::<tauri::Wry>,
            commands::close_cards::<tauri::Wry>,
            commands::system_shortcuts::<tauri::Wry>,
            commands::replace_system_shortcuts::<tauri::Wry>,
            commands::restore_system_shortcuts::<tauri::Wry>,
            export::export_png::<tauri::Wry>,
            commands::card_stack::<tauri::Wry>,
            commands::card_pressed::<tauri::Wry>,
            commands::card_hovered::<tauri::Wry>,
            commands::area_frame::<tauri::Wry>,
            commands::area_chosen::<tauri::Wry>,
            commands::forget_screen_choice::<tauri::Wry>,
            commands::video_project::<tauri::Wry>,
            commands::save_video_edit::<tauri::Wry>,
            commands::export_video::<tauri::Wry>,
            commands::export_progress::<tauri::Wry>,
            commands::cancel_export::<tauri::Wry>,
        ])
        .events(tauri_specta::collect_events![CaptureEvent, CaptureCards])
        .error_handling(tauri_specta::ErrorHandlingMode::Result)
}

/// `root` holds the captures index, the library and the thumbnails; without
/// one it is the app data directory's `captures`.
pub fn init(root: Option<PathBuf>) -> tauri::plugin::TauriPlugin<tauri::Wry> {
    let specta_builder = make_specta_builder();

    tauri::plugin::Builder::new(PLUGIN_NAME)
        .invoke_handler(specta_builder.invoke_handler())
        .setup(move |app, _api| {
            specta_builder.mount_events(app);
            let root = match root {
                Some(root) => root,
                None => app.path().app_data_dir()?.join("captures"),
            };
            let emitter = app.clone();
            let native = native::system(app, &root);
            let session = Arc::new(Session::new(
                native,
                Layout::new(root),
                app.path().download_dir().ok(),
                Arc::new(move |event: CaptureEvent| {
                    let _ = event.emit(&emitter);
                }),
            ));
            app.manage(session.clone());
            // Movies a quit or crash left unnamed join the list.
            tauri::async_runtime::spawn_blocking(move || session.recover_leftovers());
            Ok(())
        })
        .build()
}

#[cfg(test)]
mod tests;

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
