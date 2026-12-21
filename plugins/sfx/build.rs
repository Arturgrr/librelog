const COMMANDS: &[&str] = &[
    "play",
    "stop",
    "set_volume",
    "play_cue",
    "preview_set",
    "set_cue_output",
    "list_outputs",
    "set_custom_cue_sound",
];

fn main() {
    tauri_plugin::Builder::new(COMMANDS).build();
}
