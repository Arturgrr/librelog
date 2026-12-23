const COMMANDS: &[&str] = &[
    "register_hotkey",
    "unregister_hotkey",
    "configure",
    "validate",
    "validate_cancel",
    "set_active",
    "configure_paste_last",
    "validate_paste_last",
    "configure_annotate",
    "validate_annotate",
    "set_annotate_recording",
    "configure_capture",
    "validate_capture",
    "configure_history",
    "configure_dictation_preset",
    "validate_dictation_preset",
    "configure_typed_text",
    "validate_typed_text",
    "configure_meeting",
    "validate_meeting",
    "configure_actions",
    "validate_action",
    "configure_mute",
    "validate_mute",
    "desktop_shortcuts",
    "ask_desktop_again",
    "shortcuts_paused",
    "set_shortcuts_paused",
];

fn main() {
    tauri_plugin::Builder::new(COMMANDS).build();
}
