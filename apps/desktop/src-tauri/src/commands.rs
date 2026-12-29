use anlg_agent_setup::{
    cli::EmbeddedCliStatus,
    skills::{SkillAgent, SkillAgentStatus},
};

use crate::AppExt;

const STAGING_BUNDLE_ID: &str = "com.arturgrr.librelog.staging";

#[tauri::command]
#[specta::specta]
pub async fn get_onboarding_needed<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<bool, String> {
    app.get_onboarding_needed().map_err(|e| e.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn set_onboarding_needed<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    v: bool,
) -> Result<(), String> {
    app.set_onboarding_needed(v).map_err(|e| e.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn get_dismissed_toasts<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<Vec<String>, String> {
    app.get_dismissed_toasts()
}

#[tauri::command]
#[specta::specta]
pub async fn set_dismissed_toasts<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    v: Vec<String>,
) -> Result<(), String> {
    app.set_dismissed_toasts(v)
}

#[tauri::command]
#[specta::specta]
pub async fn get_env<R: tauri::Runtime>(_app: tauri::AppHandle<R>, key: String) -> String {
    std::env::var(&key).unwrap_or_default()
}

fn should_show_devtool(identifier: &str) -> bool {
    cfg!(any(debug_assertions, feature = "dev", feature = "devtools"))
        || identifier == STAGING_BUNDLE_ID
}

#[tauri::command]
#[specta::specta]
pub fn show_devtool<R: tauri::Runtime>(app: tauri::AppHandle<R>) -> bool {
    should_show_devtool(&app.config().identifier)
}

#[tauri::command]
#[specta::specta]
pub fn is_app_store_build() -> bool {
    cfg!(feature = "app-store")
}

/// The features the organization managing this computer locked, by id.
#[tauri::command]
#[specta::specta]
pub fn managed_features() -> Vec<String> {
    anlg_managed_policy::current()
        .disabled()
        .map(|feature| feature.id().to_string())
        .collect()
}

#[tauri::command]
#[specta::specta]
pub async fn complete_app_exit<R: tauri::Runtime>(app: tauri::AppHandle<R>) {
    tokio::join!(
        tauri_plugin_annotate::shutdown(&app),
        tauri_plugin_capture::shutdown(&app),
        tauri_plugin_screen_history::shutdown(&app),
    );
    // A downloaded update is installed as the app quits, so the next start is
    // already the new version. A confirmed quit stays prompt and skips it.
    if !anlg_intercept::should_force_quit() {
        use tauri_plugin_updater2::Updater2PluginExt;
        if let Err(error) = app.updater2().install_on_quit().await {
            tracing::warn!(%error, "install_on_quit_failed");
        }
    }
    crate::mark_exit_flush_complete();
    app.exit(0);
}

#[tauri::command]
#[specta::specta]
pub async fn get_tinybase_values<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<Option<String>, String> {
    app.get_tinybase_values()
}

#[tauri::command]
#[specta::specta]
pub async fn get_pinned_tabs<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<Option<String>, String> {
    app.get_pinned_tabs()
}

#[tauri::command]
#[specta::specta]
pub async fn set_pinned_tabs<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    v: String,
) -> Result<(), String> {
    app.set_pinned_tabs(v)
}

#[tauri::command]
#[specta::specta]
pub async fn get_recently_opened_sessions<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<Option<String>, String> {
    app.get_recently_opened_sessions()
}

#[tauri::command]
#[specta::specta]
pub async fn set_recently_opened_sessions<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    v: String,
) -> Result<(), String> {
    app.set_recently_opened_sessions(v)
}

#[tauri::command]
#[specta::specta]
pub async fn check_embedded_cli<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<EmbeddedCliStatus, String> {
    Ok(crate::embedded_cli::check(&app))
}

#[tauri::command]
#[specta::specta]
pub async fn install_embedded_cli<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<EmbeddedCliStatus, String> {
    crate::embedded_cli::install(&app)
}

#[tauri::command]
#[specta::specta]
pub async fn list_skill_agents() -> Result<Vec<SkillAgentStatus>, String> {
    if cfg!(feature = "app-store") {
        return Ok(Vec::new());
    }

    anlg_agent_setup::skills::list()
}

#[tauri::command]
#[specta::specta]
pub async fn install_agent_skill(agent: SkillAgent) -> Result<SkillAgentStatus, String> {
    if cfg!(feature = "app-store") {
        return Err("Agent skill installation is unavailable in the Mac App Store build.".into());
    }

    anlg_agent_setup::skills::install(agent)
}
