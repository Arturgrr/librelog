const COMMANDS: &[&str] = &[
    "save",
    "get_str",
    "set_str",
    "get_bool",
    "set_bool",
    "get_number",
    "set_number",
    "repair_keychain_access",
    "get_secret",
    "set_secret",
    "delete_secret",
    "forget_portable_secrets",
];

fn main() {
    tauri_plugin::Builder::new(COMMANDS).build();
}
