const COMMANDS: &[&str] = &[
    "status",
    "screenshot",
    "start_recording",
    "stop_recording",
    "cancel_recording",
    "list_captures",
    "delete_capture",
    "copy_capture",
    "save_capture_as",
    "save_edited",
    "show_card",
    "close_card",
    "close_cards",
    "system_shortcuts",
    "replace_system_shortcuts",
    "restore_system_shortcuts",
    "export_png",
    "card_stack",
    "card_pressed",
    "card_hovered",
    "area_frame",
    "area_chosen",
    "forget_screen_choice",
    "video_project",
    "save_video_edit",
    "export_video",
    "export_progress",
    "cancel_export",
];

fn main() {
    tauri_plugin::Builder::new(COMMANDS).build();
}
