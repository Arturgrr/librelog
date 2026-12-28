mod commands;
mod events;
mod ext;
mod host;

pub use anlg_global_shortcuts::{
    ActionShortcut, CaptureAction, CaptureShortcuts, DesktopShortcut, DesktopShortcutsState,
    DictationShortcut, Error, HistoryShortcuts, HotKey, Modifier, Options, ShortcutMode,
};
pub use events::*;
pub use ext::*;

use anlg_global_shortcuts::Shortcuts;
use tauri::Manager;

const PLUGIN_NAME: &str = "shortcut";

fn make_specta_builder() -> tauri_specta::Builder<tauri::Wry> {
    tauri_specta::Builder::<tauri::Wry>::new()
        .plugin_name(PLUGIN_NAME)
        .commands(tauri_specta::collect_commands![
            commands::register_hotkey::<tauri::Wry>,
            commands::unregister_hotkey::<tauri::Wry>,
            commands::configure,
            commands::validate,
            commands::validate_cancel,
            commands::set_active,
            commands::set_processing,
            commands::configure_paste_last,
            commands::validate_paste_last,
            commands::configure_annotate,
            commands::validate_annotate,
            commands::set_annotate_recording,
            commands::configure_capture,
            commands::validate_capture,
            commands::configure_history,
            commands::configure_dictation_preset,
            commands::validate_dictation_preset,
            commands::configure_typed_text,
            commands::validate_typed_text,
            commands::configure_meeting,
            commands::validate_meeting,
            commands::configure_actions,
            commands::validate_action,
            commands::configure_mute,
            commands::validate_mute,
            commands::configure_autocomplete,
            commands::validate_autocomplete,
            commands::desktop_shortcuts,
            commands::ask_desktop_again,
            commands::shortcuts_paused,
            commands::set_shortcuts_paused,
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
            app.manage(Shortcuts::new(
                host::AppHost(app.clone()),
                tauri::async_runtime::handle().inner().clone(),
            ));
            Ok(())
        })
        .on_event(|app, event| {
            // Unhooks the native shortcuts, and gives Caps Lock and its
            // light back to the system.
            if let tauri::RunEvent::Exit = event {
                let _ = app.state::<Shortcuts>().unregister_native();
            }
        })
        .build()
}

// Call from the application setup hook, after Tauri releases its plugin initialization lock.
pub fn initialize_global_shortcuts(app: &tauri::AppHandle) {
    if !anlg_global_shortcuts::uses_portal()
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
