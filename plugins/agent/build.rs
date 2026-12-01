const COMMANDS: &[&str] = &[
    "health_check",
    "install_cli",
    "uninstall_cli",
    "run_prompt",
    "cancel_prompt",
];

fn main() {
    tauri_plugin::Builder::new(COMMANDS).build();
}
