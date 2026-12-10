const COMMANDS: &[&str] = &[
    "status",
    "download_model",
    "cancel_download",
    "delete_model",
    "search",
];

fn main() {
    tauri_plugin::Builder::new(COMMANDS).build();
}
