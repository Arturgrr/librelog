use tauri_plugin_settings::SettingsPluginExt;

#[derive(Clone, Copy)]
pub struct AppAppearanceSettings {
    pub show_app_in_dock: bool,
    pub show_tray_icon: bool,
    pub hide_windows_from_screen_share: bool,
    /// Open in the menu bar or tray only, without the main window.
    pub start_in_tray: bool,
}

impl AppAppearanceSettings {
    fn from_document(document: &serde_json::Value) -> Self {
        let is_on = |key| {
            let setting = anlg_settings_core::setting(key);
            setting
                .in_old_file(document)
                .and_then(serde_json::Value::as_bool)
                .or_else(|| setting.default_value()?.as_bool())
                .unwrap_or_default()
        };
        Self {
            show_app_in_dock: is_on("show_app_in_dock"),
            show_tray_icon: is_on("show_tray_icon"),
            hide_windows_from_screen_share: is_on("hide_windows_from_screen_share"),
            start_in_tray: is_on("start_in_tray"),
        }
    }
}

impl Default for AppAppearanceSettings {
    fn default() -> Self {
        Self::from_document(&serde_json::Value::Null)
    }
}

pub fn load_app_appearance_settings<R, M>(manager: &M) -> AppAppearanceSettings
where
    R: tauri::Runtime,
    M: tauri::Manager<R>,
{
    let Ok(path) = manager.settings().settings_path() else {
        return AppAppearanceSettings::default();
    };
    let Ok(content) = std::fs::read_to_string(path.as_std_path()) else {
        return AppAppearanceSettings::default();
    };
    let Ok(settings) = serde_json::from_str::<serde_json::Value>(&content) else {
        return AppAppearanceSettings::default();
    };

    AppAppearanceSettings::from_document(&settings)
}
