mod autocomplete;
mod commands;
mod error;
mod events;
mod ext;
mod handler;
mod keyboard_layout;
mod language;
mod orchestration;
mod scripts;
mod suggestion;
mod voice_command;
mod wake;

pub use anlg_dictation_engine::front_place;
use anlg_dictation_engine::{
    audio_reset, environment, history, insertion, level, lid, microphone, modes, pieces, preview,
    recorder, return_to_app, screen_lock, speech, target_app, voice_turn,
};
#[cfg(target_os = "linux")]
use anlg_dictation_engine::{focused_output, kwin};
pub use error::*;
pub use events::*;
pub use ext::*;
pub use keyboard_layout::{
    KeyboardLayout, KeyboardLayoutEvent, KeyboardLayoutSupport, KeyboardLayouts,
};
pub use orchestration::DictationStatusEvent;
pub use wake::{Recognize, WakeRecognizer};

use handler::Handler;
use recorder::Recorder;
use tauri::Manager;

const PLUGIN_NAME: &str = "dictation";

fn make_specta_builder<R: tauri::Runtime>() -> tauri_specta::Builder<R> {
    tauri_specta::Builder::<R>::new()
        .plugin_name(PLUGIN_NAME)
        .commands(tauri_specta::collect_commands![
            commands::hud::<tauri::Wry>,
            commands::start_recording::<tauri::Wry>,
            commands::start_system_recording::<tauri::Wry>,
            commands::start_voice_turn::<tauri::Wry>,
            commands::stop_recording::<tauri::Wry>,
            commands::cancel_recording::<tauri::Wry>,
            commands::cancel_recording_keeping_audio::<tauri::Wry>,
            commands::discard_recording::<tauri::Wry>,
            commands::skip_long_pauses::<tauri::Wry>,
            commands::set_warm_microphone::<tauri::Wry>,
            commands::set_microphone_options::<tauri::Wry>,
            commands::start_wake_word::<tauri::Wry>,
            commands::stop_wake_word::<tauri::Wry>,
            commands::screen_locked,
            commands::start_autocomplete::<tauri::Wry>,
            commands::stop_autocomplete::<tauri::Wry>,
            commands::accept_autocomplete::<tauri::Wry>,
            commands::set_dictation_muted::<tauri::Wry>,
            commands::set_vad_tuning,
            commands::set_input_channels::<tauri::Wry>,
            commands::microphone_channels::<tauri::Wry>,
            commands::restart_core_audio::<tauri::Wry>,
            commands::secure_input_holder,
            commands::detect_dictation_language,
            commands::dictation_microphone::<tauri::Wry>,
            commands::start_input_level::<tauri::Wry>,
            commands::stop_input_level::<tauri::Wry>,
            commands::check_insertion,
            commands::set_dictation_insertion,
            commands::insert_text,
            commands::insert_dictation,
            commands::type_dictation_live,
            commands::finish_live_typing,
            commands::dictation_return_target,
            commands::read_dictation_field,
            commands::screen_text_support,
            commands::place_in_front,
            commands::paste_into_place,
            commands::frontmost_app,
            commands::read_dictation_mode,
            commands::running_apps,
            commands::keep_history_audio::<tauri::Wry>,
            commands::history_audio_path::<tauri::Wry>,
            commands::copy_history_audio::<tauri::Wry>,
            commands::insert_text_into,
            commands::delete_history_audio::<tauri::Wry>,
            commands::prune_history_audio::<tauri::Wry>,
            commands::undo_dictation,
            commands::learn_dictation_punctuation,
            commands::parse_voice_command,
            commands::run_voice_command,
            commands::set_clamshell_microphone,
            commands::history_audio_over_limit::<tauri::Wry>,
            commands::export_history_audio::<tauri::Wry>,
            commands::request_media_control,
            commands::apply_dictation_replacements,
            commands::fit_dictation_text,
            commands::join_dictation_transcript,
            commands::drop_dictation_ghost_text,
            commands::strip_dictation_stop_phrase,
            commands::strip_dictation_send_phrase,
            commands::cancel_dictation_send,
            commands::prepare_dictation_refinement,
            commands::resolve_dictation_refinement,
            commands::dictation_output_wants_clipboard,
            commands::finish_dictation_output,
            commands::check_dictation_script,
            commands::run_dictation_scripts,
            commands::decide_dictation_context,
            commands::may_read_dictation_for_fitting,
            commands::extract_dictation_terms,
            commands::rank_dictation_terms,
            commands::record_dictation_terms,
            commands::suggest_dictation_terms,
            commands::kept_dictation_text,
            keyboard_layout::keyboard_layouts::<tauri::Wry>,
            keyboard_layout::watch_keyboard_layout::<tauri::Wry>,
            orchestration::attach_dictation::<tauri::Wry>,
            orchestration::dispatch_dictation::<tauri::Wry>,
            orchestration::dictation_snapshot::<tauri::Wry>,
        ])
        .events(tauri_specta::collect_events![
            KeyboardLayoutEvent,
            DictationStatusEvent
        ])
        .error_handling(tauri_specta::ErrorHandlingMode::Result)
}

pub fn init() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    let specta_builder = make_specta_builder();

    tauri::plugin::Builder::new(PLUGIN_NAME)
        .invoke_handler(specta_builder.invoke_handler())
        .setup(move |app, _api| {
            specta_builder.mount_events(app);
            app.manage(Handler::new(app.clone()));
            app.manage(keyboard_layout::Watching::default());
            app.manage(Recorder::new(
                tauri::async_runtime::handle().inner().clone(),
            ));
            app.manage(orchestration::Orchestration::default());
            app.manage(wake::Wake::default());
            app.manage(autocomplete::Completer::default());
            match app.path().app_data_dir() {
                Ok(directory) => {
                    #[cfg(target_os = "linux")]
                    insertion::set_data_dir(directory.clone());
                    anlg_recording_environment::recover(directory)
                }
                Err(error) => {
                    tracing::warn!(%error, "dictation cannot restore audio a previous run left quiet")
                }
            }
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
