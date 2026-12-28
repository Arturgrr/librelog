mod commands;
mod ext;
mod speak;

pub use anlg_dictation_sounds::{
    DictationCue, SoundSet, play_cue, preview, set_custom_sound, set_output,
};
pub use ext::*;

const PLUGIN_NAME: &str = "sfx";

fn make_specta_builder<R: tauri::Runtime>() -> tauri_specta::Builder<R> {
    tauri_specta::Builder::<R>::new()
        .plugin_name(PLUGIN_NAME)
        .commands(tauri_specta::collect_commands![
            commands::play::<tauri::Wry>,
            commands::stop::<tauri::Wry>,
            commands::set_volume::<tauri::Wry>,
            commands::play_cue,
            commands::preview_set,
            commands::set_cue_output,
            commands::list_outputs,
            commands::set_custom_cue_sound,
            commands::can_speak,
            commands::speak,
            commands::stop_speaking,
        ])
        .error_handling(tauri_specta::ErrorHandlingMode::Result)
}

pub fn init<R: tauri::Runtime>() -> tauri::plugin::TauriPlugin<R> {
    let specta_builder = make_specta_builder();

    tauri::plugin::Builder::new(PLUGIN_NAME)
        .invoke_handler(specta_builder.invoke_handler())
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

    fn create_app<R: tauri::Runtime>(builder: tauri::Builder<R>) -> tauri::App<R> {
        builder
            .plugin(init())
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .unwrap()
    }

    #[test]
    fn test_sfx() {
        let _app = create_app(tauri::test::mock_builder());
    }
}
