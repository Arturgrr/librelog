mod annotate;
mod cancel_confirm;
mod chord;
mod commands;
mod error;
mod events;
mod ext;
mod global;
mod handler;
#[cfg(any(target_os = "windows", target_os = "linux"))]
mod native;
mod paste_hold;
mod pause;
mod press;

pub use error::*;
pub use events::*;
pub use ext::*;
pub use global::{set_annotate_escape, set_annotate_pen};

use handler::Handler;
use tauri::Manager;

const PLUGIN_NAME: &str = "shortcut";

fn make_specta_builder() -> tauri_specta::Builder<tauri::Wry> {
    tauri_specta::Builder::<tauri::Wry>::new()
        .plugin_name(PLUGIN_NAME)
        .commands(tauri_specta::collect_commands![
            commands::register_hotkey::<tauri::Wry>,
            commands::unregister_hotkey::<tauri::Wry>,
            global::configure,
            global::validate,
            global::validate_cancel,
            global::set_active,
            global::set_processing,
            global::configure_paste_last,
            global::validate_paste_last,
            global::configure_annotate,
            global::validate_annotate,
            global::set_annotate_recording,
            global::configure_capture,
            global::validate_capture,
            global::configure_history,
            global::configure_dictation_preset,
            global::validate_dictation_preset,
            global::configure_typed_text,
            global::validate_typed_text,
            global::configure_meeting,
            global::validate_meeting,
            global::configure_actions,
            global::validate_action,
            global::configure_mute,
            global::validate_mute,
            global::configure_autocomplete,
            global::validate_autocomplete,
            global::status::desktop_shortcuts,
            global::status::ask_desktop_again,
            pause::shortcuts_paused,
            pause::set_shortcuts_paused,
        ])
        .events(tauri_specta::collect_events![
            ShortcutEvent,
            PasteLastEvent,
            AnnotateShortcutEvent,
            PasteLastAnnotationEvent,
            CaptureShortcutEvent,
            DictationPresetEvent,
            TypedTextEvent,
            MeetingShortcutEvent,
            ActionShortcutEvent,
            MuteShortcutEvent,
            AutocompleteShortcutEvent,
            DesktopShortcutsEvent,
            ShortcutsPausedEvent
        ])
        .error_handling(tauri_specta::ErrorHandlingMode::Result)
}

pub fn init() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    let specta_builder = make_specta_builder();

    tauri::plugin::Builder::new(PLUGIN_NAME)
        .invoke_handler(specta_builder.invoke_handler())
        .setup(move |app, _api| {
            specta_builder.mount_events(app);
            let handler = Handler::new();
            app.manage(handler);
            app.manage(global::GlobalState::default());
            app.manage(press::Presses::default());
            app.manage(cancel_confirm::CancelConfirm::default());
            app.manage(pause::Pause::default());
            app.manage(annotate::AnnotateGesture::default());
            app.manage(global::status::DesktopStatus::default());
            #[cfg(target_os = "linux")]
            app.manage(std::sync::Arc::new(global::desktop::Binder::default()));
            Ok(())
        })
        .on_event(|app, event| {
            // Unhooks the native shortcuts, and gives Caps Lock and its
            // light back to the system.
            if let tauri::RunEvent::Exit = event {
                let _ = app.state::<Handler>().unregister();
            }
        })
        .build()
}

// Call from the application setup hook, after Tauri releases its plugin initialization lock.
pub fn initialize_global_shortcuts(app: &tauri::AppHandle) {
    if !global::uses_portal()
        && let Err(error) = app.plugin(tauri_plugin_global_shortcut::Builder::new().build())
    {
        tracing::warn!(%error, "Global shortcuts are unavailable");
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn export_types() {
        const OUTPUT_FILE: &str = "./js/bindings.gen.ts";

        make_specta_builder()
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
