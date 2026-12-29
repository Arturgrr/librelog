//! The Markdown files of the meetings: the export into a folder, and the folder that follows every
//! edit.

mod export;
mod mirror;
#[cfg(test)]
mod tests;

pub use export::*;
pub use mirror::{Mirror, follow};

use sqlx::SqlitePool;

/// Whether `meeting_id` is marked sensitive or deleted: it never
/// leaves the app, so automations skip it.
pub async fn is_withheld(pool: &SqlitePool, meeting_id: &str) -> Result<bool, String> {
    sqlx::query_scalar::<_, bool>(
        "SELECT sensitive <> 0 OR deleted_at IS NOT NULL FROM sessions WHERE id = ?",
    )
    .bind(meeting_id)
    .fetch_optional(pool)
    .await
    .map(|withheld| withheld.unwrap_or(false))
    .map_err(|error| error.to_string())
}

/// Saves the last run that the automation's settings show.
pub async fn record_automation_run(
    pool: &SqlitePool,
    setting_id: &str,
    status: &str,
    detail: &str,
) {
    let at: String = sqlx::query_scalar("SELECT strftime('%Y-%m-%dT%H:%M:%fZ', 'now')")
        .fetch_one(pool)
        .await
        .unwrap_or_default();
    let record = serde_json::json!({ "at": at, "status": status, "detail": detail }).to_string();
    // The settings layer stores this value as a JSON-encoded string, so the
    // record is double-encoded to stay readable by the desktop app.
    let value_json = serde_json::Value::String(record).to_string();
    if let Err(error) = sqlx::query(
        "INSERT INTO app_settings (id, value_json, updated_at) \
         VALUES (?, ?, strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) \
         ON CONFLICT(id) DO UPDATE SET \
           value_json = excluded.value_json, \
           updated_at = excluded.updated_at",
    )
    .bind(setting_id)
    .bind(value_json)
    .execute(pool)
    .await
    {
        tracing::warn!("[local-api] could not record the {setting_id} run: {error}");
    }
}

pub async fn load_setting(pool: &SqlitePool, id: &str) -> Option<serde_json::Value> {
    let raw: Option<String> =
        match sqlx::query_scalar("SELECT value_json FROM app_settings WHERE id = ?")
            .bind(id)
            .fetch_optional(pool)
            .await
        {
            Ok(value) => value,
            Err(error) => {
                tracing::warn!("[local-api] could not load setting '{id}': {error}");
                None
            }
        };
    raw.and_then(|value| serde_json::from_str(&value).ok())
}
