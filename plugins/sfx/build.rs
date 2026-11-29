const COMMANDS: &[&str] = &["play", "stop", "set_volume", "play_cue", "preview_set"];

fn main() {
    tauri_plugin::Builder::new(COMMANDS).build();
}
