//! `librelog settings`: the app settings an agent may read and change. The
//! list, with each setting's type, range and default, is the one the chat's
//! `change_setting` tool uses too, so both accept the same values.

use anlg_managed_policy::{Feature, Policy};
use anlg_settings_core::{EDITABLE, Editable, Kind, Rule, Source};
use serde::Serialize;

use crate::{Error, Result};

const MANAGED: &str = include_str!("../../../desktop/src/settings/managed-features.json");

#[derive(Debug, Serialize)]
pub struct Setting {
    pub key: &'static str,
    #[serde(rename = "type")]
    pub kind: Kind,
    pub description: &'static str,
    pub default: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub options: Option<&'static [&'static str]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
}

impl From<&Editable> for Setting {
    fn from(editable: &Editable) -> Self {
        let definition = editable.definition();
        let (options, range) = match editable.rule {
            Rule::Toggle => (None, None),
            Rule::OneOf(options) => (Some(options), None),
            Rule::Range { min, max } | Rule::Whole { min, max } => (None, Some((min, max))),
        };
        Self {
            key: editable.key,
            kind: definition.kind,
            description: editable.description,
            default: definition.default_value(),
            options,
            min: range.map(|(min, _)| min),
            max: range.map(|(_, max)| max),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct SettingValue {
    #[serde(flatten)]
    pub setting: Setting,
    pub value: serde_json::Value,
}

fn find(key: &str) -> Result<&'static Editable> {
    EDITABLE
        .iter()
        .find(|setting| setting.key == key)
        .ok_or_else(|| {
            let keys: Vec<_> = EDITABLE.iter().map(|setting| setting.key).collect();
            Error::operation(
                "change settings",
                format!(
                    "`{key}` can't be changed from the CLI. Settings that can: {}",
                    keys.join(", ")
                ),
            )
        })
}

/// The feature that locks `key` and the value it reads as while locked, from
/// the same list the app uses.
fn locked(key: &str, policy: &Policy) -> Option<(Feature, serde_json::Value)> {
    let features: serde_json::Value =
        serde_json::from_str(MANAGED).expect("managed-features.json is valid");
    policy.disabled().find_map(|feature| {
        let value = features[feature.id()]["settings"].get(key)?;
        Some((feature, value.clone()))
    })
}

async fn stored(
    connection: &mut sqlx::SqliteConnection,
    setting: &Editable,
) -> Result<serde_json::Value> {
    if let Some((_, value)) = locked(setting.key, anlg_managed_policy::current()) {
        return Ok(value);
    }
    let sql = if setting.definition().is_synced {
        "SELECT value_json FROM synced_preferences WHERE id = ?"
    } else {
        "SELECT value_json FROM app_settings WHERE id = ?"
    };
    let text: Option<String> = sqlx::query_scalar(sql)
        .bind(setting.key)
        .fetch_optional(&mut *connection)
        .await
        .map_err(|error| Error::operation("read settings", error.to_string()))?;
    // A row of the wrong type reads as unset, as it does in the app.
    Ok(text
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|value| setting.definition().normalize(&value, Source::Row))
        .or_else(|| setting.definition().default_value())
        .unwrap_or_default())
}

pub async fn list(db: &anlg_db_core::Db) -> Result<Vec<SettingValue>> {
    let mut connection = connection(db).await?;
    let mut values = Vec::new();
    for setting in EDITABLE {
        let value = stored(&mut connection, setting).await?;
        values.push(SettingValue {
            setting: setting.into(),
            value,
        });
    }
    Ok(values)
}

pub async fn get(db: &anlg_db_core::Db, key: &str) -> Result<SettingValue> {
    let setting = find(key)?;
    let mut connection = connection(db).await?;
    let value = stored(&mut connection, setting).await?;
    Ok(SettingValue {
        setting: setting.into(),
        value,
    })
}

pub async fn set(db: &anlg_db_core::Db, key: &str, raw: &str) -> Result<SettingValue> {
    let setting = find(key)?;
    if let Some((feature, _)) = locked(key, anlg_managed_policy::current()) {
        return Err(Error::operation(
            "change settings",
            format!("`{key}` was {}", anlg_managed_policy::Managed(feature)),
        ));
    }
    let value = setting.parse(raw).map_err(|expected| {
        Error::operation("change settings", format!("{key} takes {expected}"))
    })?;
    let mut connection = connection(db).await?;
    // The same rows the app writes (`persistSettingValues` in
    // apps/desktop/src/settings/queries.ts).
    let sql = if setting.definition().is_synced {
        "INSERT INTO synced_preferences (id, workspace_id, value_json, updated_at)
         VALUES (?, NULLIF((
           SELECT json_extract(value_json, '$.workspace_id')
           FROM app_settings WHERE id = 'cloudsync_workspace_binding'
         ), ''), ?, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
         ON CONFLICT(id) DO UPDATE SET
           workspace_id = excluded.workspace_id,
           value_json = excluded.value_json,
           updated_at = excluded.updated_at"
    } else {
        "INSERT INTO app_settings (id, value_json, updated_at)
         VALUES (?, ?, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
         ON CONFLICT(id) DO UPDATE SET
           value_json = excluded.value_json,
           updated_at = excluded.updated_at"
    };
    sqlx::query(sql)
        .bind(setting.key)
        .bind(value.to_string())
        .execute(&mut *connection)
        .await
        .map_err(|error| Error::operation("write settings", error.to_string()))?;
    Ok(SettingValue {
        setting: setting.into(),
        value,
    })
}

async fn connection(db: &anlg_db_core::Db) -> Result<sqlx::pool::PoolConnection<sqlx::Sqlite>> {
    db.pool()
        .acquire()
        .await
        .map_err(|error| Error::operation("read settings", error.to_string()))
}

pub fn render(values: &[SettingValue]) -> String {
    values
        .iter()
        .map(|entry| {
            let allowed = match (&entry.setting.options, entry.setting.kind) {
                (Some(options), _) => options.join(" | "),
                (None, Kind::Boolean) => "true | false".into(),
                (None, _) => format!(
                    "{}..{}",
                    entry.setting.min.unwrap_or_default(),
                    entry.setting.max.unwrap_or_default()
                ),
            };
            format!(
                "{} = {}  ({allowed})  {}",
                entry.setting.key, entry.value, entry.setting.description
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn database() -> (tempfile::TempDir, anlg_db_core::Db) {
        let dir = tempfile::tempdir().unwrap();
        let db = anlg_db_core::Db::connect_local_plain(&dir.path().join("app.db"))
            .await
            .unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        (dir, db)
    }

    #[test]
    fn an_organizations_policy_locks_the_settings_of_its_features() {
        let features: serde_json::Value = serde_json::from_str(MANAGED).unwrap();
        for feature in Feature::ALL {
            assert!(features[feature.id()]["settings"].is_object());
        }
        let policy = Policy::of([Feature::AiRewriting]);
        assert_eq!(
            locked("dictation_cleanup", &policy),
            Some((Feature::AiRewriting, serde_json::json!(false)))
        );
        assert_eq!(locked("dictation_enabled", &policy), None);
        assert_eq!(locked("dictation_cleanup", &Policy::default()), None);
    }

    #[tokio::test]
    async fn writes_the_rows_the_app_reads() {
        let (_dir, db) = database().await;
        assert_eq!(
            get(&db, "auto_summary").await.unwrap().value,
            serde_json::json!(true)
        );
        set(&db, "auto_summary", "false").await.unwrap();
        set(&db, "theme", "dark").await.unwrap();
        let summary: String =
            sqlx::query_scalar("SELECT value_json FROM app_settings WHERE id = 'auto_summary'")
                .fetch_one(db.pool())
                .await
                .unwrap();
        assert_eq!(summary, "false");
        let theme: String =
            sqlx::query_scalar("SELECT value_json FROM synced_preferences WHERE id = 'theme'")
                .fetch_one(db.pool())
                .await
                .unwrap();
        assert_eq!(theme, "\"dark\"");
        assert_eq!(
            get(&db, "theme").await.unwrap().value,
            serde_json::json!("dark")
        );
        assert!(set(&db, "theme", "blue").await.is_err());
        assert!(set(&db, "hook_after_meeting", "true").await.is_err());
        assert_eq!(list(&db).await.unwrap().len(), EDITABLE.len());
    }
}
