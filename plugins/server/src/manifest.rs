// Single source of truth for this plugin's Tauri commands. build.rs includes
// this file to drive permission generation, and the lib tests assert the
// specta bindings and generated permission files stay in sync with it.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) const COMMANDS: &[&str] = &[
    "probe",
    "pair",
    "cloud_login_start",
    "cloud_login_verify",
    "connections",
    "disconnect",
    "request",
    "bind_space",
    "sync_now",
    "upload_file",
    "upload_once",
    "send_annotation",
    "uploads",
    "copy_server",
    "claim_mcp",
    "publish_file",
    "ai_endpoint",
    "recovery_key",
    "rename",
    "row_versions",
    "restore_row",
];
