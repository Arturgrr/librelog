const COMMANDS: &[&str] = &[
    "screen_recording",
    "request_screen_recording",
    "open_screen_recording_settings",
    "start",
    "import_video",
    "stop",
    "finalize",
    "cancel",
    "set_ink_mode",
    "toggle_pen",
    "status",
    "set_retention",
    "annotations_dir",
    "latest",
    "list",
    "surface",
    "ink_pointer",
    "ink_escape",
    "ink_scroll",
    "capsule_pressed",
    "surface_ready",
    "forget_screen_choice",
];

fn main() {
    tauri_plugin::Builder::new(COMMANDS).build();
}
