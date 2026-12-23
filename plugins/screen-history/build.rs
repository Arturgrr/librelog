const COMMANDS: &[&str] = &[
    "status",
    "configure_replay",
    "save_replay",
    "replays_dir",
    "configure_memory",
    "set_memory_paused",
    "search_memory",
    "memory_picture",
    "memory_day",
    "memory_usage",
    "save_recap",
    "delete_moment",
    "delete_memory",
];

fn main() {
    tauri_plugin::Builder::new(COMMANDS).build();
}
