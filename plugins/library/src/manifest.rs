// Single source of truth for this plugin's Tauri commands. build.rs includes
// this file to drive permission generation, and the lib tests assert the
// specta bindings and generated permission files stay in sync with it.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) const COMMANDS: &[&str] = &[
    "create_backup",
    "preview_backup",
    "restore_backup",
    "stop",
    "preview_import_files",
    "preview_import_service",
    "preview_apple_notes",
    "import_previewed",
    "read_app_dictations",
    "read_app_vocabulary",
    "read_text_replacements",
];
