const COMMANDS: &[&str] = &[
    "runtime_status",
    "list_models",
    "models_dir",
    "download_model",
    "cancel_download",
    "delete_model",
    "is_model_downloading",
    "ensure_server",
    "stop_server",
    "server_state",
];

fn main() {
    tauri_plugin::Builder::new(COMMANDS).build();
}
