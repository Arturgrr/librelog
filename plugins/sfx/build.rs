const COMMANDS: &[&str] = &[
    "play",
    "stop",
    "set_volume",
    "play_cue",
    "preview_set",
    "set_cue_output",
    "list_outputs",
    "set_custom_cue_sound",
    "can_speak",
    "speak",
    "stop_speaking",
];

fn main() {
    tauri_plugin::Builder::new(COMMANDS).build();
}
