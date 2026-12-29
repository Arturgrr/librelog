use anlg_local_api::webhooks;
use tauri::Manager;

use crate::{
    CreatedWebhook, MarkdownExportFile, MarkdownExportOptions, WebhookDelivery, WebhookInfo,
};

fn pool<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> Result<sqlx::SqlitePool, String> {
    app.try_state::<tauri_plugin_db::ManagedState>()
        .map(|state| state.pool().clone())
        .ok_or_else(|| "database is not ready yet".to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn list_webhooks<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<Vec<WebhookInfo>, String> {
    let pool = pool(&app)?;
    Ok(anlg_db_app::list_webhook_endpoints(&pool)
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(WebhookInfo::from)
        .collect())
}

#[tauri::command]
#[specta::specta]
pub async fn create_webhook<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    url: String,
    events: Vec<String>,
) -> Result<CreatedWebhook, String> {
    let pool = pool(&app)?;
    webhooks::create_endpoint(&pool, &url, &events).await
}

#[tauri::command]
#[specta::specta]
pub async fn delete_webhook<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    id: String,
) -> Result<bool, String> {
    let pool = pool(&app)?;
    anlg_db_app::delete_webhook_endpoint(&pool, &id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn set_webhook_active<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    id: String,
    active: bool,
) -> Result<WebhookInfo, String> {
    let pool = pool(&app)?;
    anlg_db_app::set_webhook_endpoint_active(&pool, &id, active)
        .await
        .map_err(|e| e.to_string())?
        .map(WebhookInfo::from)
        .ok_or_else(|| format!("webhook '{id}' not found"))
}

#[tauri::command]
#[specta::specta]
pub async fn test_webhook<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    id: String,
) -> Result<WebhookDelivery, String> {
    let pool = pool(&app)?;
    let endpoint = anlg_db_app::get_webhook_endpoint(&pool, &id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("webhook '{id}' not found"))?;
    webhooks::send_test(&pool, &endpoint).await
}

#[tauri::command]
#[specta::specta]
pub async fn dispatch_event<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    event: String,
    meeting_id: String,
) -> Result<u32, String> {
    if !webhooks::KNOWN_EVENTS.contains(&event.as_str()) {
        return Err(format!(
            "unknown event '{event}'; known events: {}",
            webhooks::KNOWN_EVENTS.join(", ")
        ));
    }
    let pool = pool(&app)?;
    if event == webhooks::EVENT_NOTE_ENHANCED {
        anlg_meeting_files::run_markdown_export_automation(&pool, &meeting_id).await;
    }
    let targeted = webhooks::dispatch_event(&pool, &event, &meeting_id).await?;
    Ok(targeted as u32)
}

#[tauri::command]
#[specta::specta]
pub async fn export_meeting_markdown<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    meeting_id: String,
    directory: String,
    options: Option<MarkdownExportOptions>,
    previous: Option<MarkdownExportFile>,
) -> Result<MarkdownExportFile, String> {
    let directory = directory.trim();
    if directory.is_empty() {
        return Err("export directory is not set".to_string());
    }
    let pool = pool(&app)?;
    anlg_meeting_files::export_meeting(
        &pool,
        meeting_id,
        std::path::Path::new(directory),
        options.as_ref(),
        previous.as_ref(),
    )
    .await
}

/// The YAML header Markdown exports start with, for the export dialog.
#[tauri::command]
#[specta::specta]
pub async fn meeting_markdown_frontmatter<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    meeting_id: String,
) -> Result<String, String> {
    let pool = pool(&app)?;
    anlg_agent_access::get_meeting(&pool, anlg_agent_access::GetMeetingInput { meeting_id })
        .await
        .map(|meeting| meeting.frontmatter())
        .map_err(|error| error.to_string())
}
