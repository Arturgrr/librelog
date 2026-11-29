//! The desktop app's settings rows, read and written as the app does
//! (`apps/desktop/src/settings/queries.ts`): each value is JSON in
//! `app_settings.value_json`, and a key without a valid row falls back to
//! the legacy settings document.

use crate::{Error, Result};

const LEGACY_SETTINGS_ID: &str = "legacy_settings_document";

fn database(action: &'static str) -> impl Fn(sqlx::Error) -> Error {
    move |error| Error::operation(action, error.to_string())
}

async fn row(
    connection: &mut sqlx::SqliteConnection,
    id: &str,
) -> Result<Option<serde_json::Value>> {
    let value: Option<String> =
        sqlx::query_scalar("SELECT value_json FROM app_settings WHERE id = ?")
            .bind(id)
            .fetch_optional(&mut *connection)
            .await
            .map_err(database("read settings"))?;
    Ok(value.and_then(|value| serde_json::from_str(&value).ok()))
}

/// A setting stored as text: the row's string, or the legacy document's at
/// `path`.
pub async fn text(
    connection: &mut sqlx::SqliteConnection,
    id: &str,
    path: &[&str],
) -> Result<Option<String>> {
    if let Some(serde_json::Value::String(value)) = row(connection, id).await? {
        return Ok(Some(value));
    }
    Ok(legacy(connection, path)
        .await?
        .and_then(|value| value.as_str().map(str::to_string)))
}

/// A setting that holds a JSON array, stored as its JSON text. `split` reads
/// a legacy comma-separated list, as the app does for its list settings.
pub async fn array(
    connection: &mut sqlx::SqliteConnection,
    id: &str,
    path: &[&str],
    split: bool,
) -> Result<Vec<serde_json::Value>> {
    if let Some(values) = row(connection, id)
        .await?
        .and_then(|value| parse_array(value, false))
    {
        return Ok(values);
    }
    Ok(legacy(connection, path)
        .await?
        .and_then(|value| parse_array(value, split))
        .unwrap_or_default())
}

fn parse_array(value: serde_json::Value, split: bool) -> Option<Vec<serde_json::Value>> {
    match value {
        serde_json::Value::Array(values) => Some(values),
        serde_json::Value::String(text) => match serde_json::from_str(&text) {
            Ok(serde_json::Value::Array(values)) => Some(values),
            _ if split && text.contains(',') => Some(
                text.split(',')
                    .map(str::trim)
                    .filter(|entry| !entry.is_empty())
                    .map(|entry| entry.into())
                    .collect(),
            ),
            _ => None,
        },
        _ => None,
    }
}

async fn legacy(
    connection: &mut sqlx::SqliteConnection,
    path: &[&str],
) -> Result<Option<serde_json::Value>> {
    let mut value = row(connection, LEGACY_SETTINGS_ID).await?;
    for key in path {
        value = value.and_then(|mut value| value.get_mut(*key).map(serde_json::Value::take));
    }
    Ok(value)
}

/// Stores `values` as the JSON text the app keeps for a list setting.
pub async fn set_array(
    connection: &mut sqlx::SqliteConnection,
    id: &str,
    values: &[serde_json::Value],
) -> Result<()> {
    let text = serde_json::to_string(values)
        .map_err(|error| Error::operation("write settings", error.to_string()))?;
    sqlx::query(
        "INSERT INTO app_settings (id, value_json, updated_at)
         VALUES (?, ?, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
         ON CONFLICT(id) DO UPDATE SET
           value_json = excluded.value_json,
           updated_at = excluded.updated_at",
    )
    .bind(id)
    .bind(serde_json::Value::String(text).to_string())
    .execute(&mut *connection)
    .await
    .map_err(database("write settings"))?;
    Ok(())
}
