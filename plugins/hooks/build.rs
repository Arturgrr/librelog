const COMMANDS: &[&str] = &["run_event_hooks", "run_hook"];

fn main() {
    tauri_plugin::Builder::new(COMMANDS).build();
}
