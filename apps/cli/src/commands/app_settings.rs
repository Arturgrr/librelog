//! `librelog settings`: the app settings an agent may read and change. The
//! list, with each setting's type, range and default, is the JSON the chat's
//! `change_setting` tool uses too, so both accept the same values.

use anlg_managed_policy::{Feature, Policy};
use serde::{Deserialize, Serialize};

use crate::{Error, Result};

const EDITABLE: &str = include_str!("../../../desktop/src/settings/agent-editable.json");
const MANAGED: &str = include_str!("../../../desktop/src/settings/managed-features.json");

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Setting {
    pub key: String,
    #[serde(rename = "type")]
    pub kind: Kind,
    pub description: String,
    pub default: serde_json::Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(default, skip_serializing)]
    pub integer: bool,
    #[serde(default, skip_serializing)]
    pub synced: bool,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Boolean,
    Number,
    String,
}

#[derive(Debug, Serialize)]
pub struct SettingValue {
    #[serde(flatten)]
    pub setting: Setting,
    pub value: serde_json::Value,
}

pub fn editable() -> Vec<Setting> {
    serde_json::from_str(EDITABLE).expect("agent-editable.json is valid")
}

fn find(key: &str) -> Result<Setting> {
    let settings = editable();
    settings
        .iter()
        .find(|setting| setting.key == key)
        .cloned()
        .ok_or_else(|| {
            let keys: Vec<_> = settings
                .iter()
                .map(|setting| setting.key.as_str())
                .collect();
            Error::operation(
                "change settings",
                format!(
                    "`{key}` can't be changed from the CLI. Settings that can: {}",
                    keys.join(", ")
                ),
            )
        })
}

/// The value as the setting stores it, from text typed on the command line.
pub fn parse(setting: &Setting, raw: &str) -> Result<serde_json::Value> {
    let raw = raw.trim();
    let invalid = |expected: String| {
        Error::operation(
            "change settings",
            format!("{} takes {expected}", setting.key),
        )
    };
    match setting.kind {
        Kind::Boolean => match raw {
            "true" => Ok(true.into()),
            "false" => Ok(false.into()),
            _ => Err(invalid("true or false".into())),
        },
        Kind::Number => {
            let min = setting.min.unwrap_or(f64::NEG_INFINITY);
            let max = setting.max.unwrap_or(f64::INFINITY);
            let range = format!(
                "{} from {min} to {max}",
                if setting.integer {
                    "a whole number"
                } else {
                    "a number"
                }
            );
            let value: f64 = raw.parse().map_err(|_| invalid(range.clone()))?;
            if !value.is_finite()
                || value < min
                || value > max
                || (setting.integer && value.fract() != 0.0)
            {
                return Err(invalid(range));
            }
            Ok(if setting.integer {
                (value as i64).into()
            } else {
                value.into()
            })
        }
        Kind::String => {
            let options = setting.options.clone().unwrap_or_default();
            if options.iter().any(|option| option == raw) {
                Ok(raw.into())
            } else {
                Err(invalid(format!("one of: {}", options.join(", "))))
            }
        }
    }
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
    setting: &Setting,
) -> Result<serde_json::Value> {
    if let Some((_, value)) = locked(&setting.key, anlg_managed_policy::current()) {
        return Ok(value);
    }
    let sql = if setting.synced {
        "SELECT value_json FROM synced_preferences WHERE id = ?"
    } else {
        "SELECT value_json FROM app_settings WHERE id = ?"
    };
    let text: Option<String> = sqlx::query_scalar(sql)
        .bind(&setting.key)
        .fetch_optional(&mut *connection)
        .await
        .map_err(|error| Error::operation("read settings", error.to_string()))?;
    // A row of the wrong type reads as unset, as it does in the app.
    Ok(text
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .filter(|value| match setting.kind {
            Kind::Boolean => value.is_boolean(),
            Kind::Number => value.is_number(),
            Kind::String => value.is_string(),
        })
        .unwrap_or_else(|| setting.default.clone()))
}

pub async fn list(db: &anlg_db_core::Db) -> Result<Vec<SettingValue>> {
    let mut connection = connection(db).await?;
    let mut values = Vec::new();
    for setting in editable() {
        let value = stored(&mut connection, &setting).await?;
        values.push(SettingValue { setting, value });
    }
    Ok(values)
}

pub async fn get(db: &anlg_db_core::Db, key: &str) -> Result<SettingValue> {
    let setting = find(key)?;
    let mut connection = connection(db).await?;
    let value = stored(&mut connection, &setting).await?;
    Ok(SettingValue { setting, value })
}

pub async fn set(db: &anlg_db_core::Db, key: &str, raw: &str) -> Result<SettingValue> {
    let setting = find(key)?;
    if let Some((feature, _)) = locked(key, anlg_managed_policy::current()) {
        return Err(Error::operation(
            "change settings",
            format!("`{key}` was {}", anlg_managed_policy::Managed(feature)),
        ));
    }
    let value = parse(&setting, raw)?;
    let mut connection = connection(db).await?;
    // The same rows the app writes (`persistSettingValues` in
    // apps/desktop/src/settings/queries.ts).
    let sql = if setting.synced {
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
        .bind(&setting.key)
        .bind(value.to_string())
        .execute(&mut *connection)
        .await
        .map_err(|error| Error::operation("write settings", error.to_string()))?;
    Ok(SettingValue { setting, value })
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
    fn parses_values_within_each_settings_rules() {
        let volume = find("dictation_sound_volume").unwrap();
        assert_eq!(parse(&volume, "40").unwrap(), serde_json::json!(40));
        assert!(parse(&volume, "101").is_err());
        assert!(parse(&volume, "4.5").is_err());
        let opacity = find("floating_bar_opacity").unwrap();
        assert_eq!(parse(&opacity, "0.5").unwrap(), serde_json::json!(0.5));
        let summary = find("auto_summary").unwrap();
        assert_eq!(parse(&summary, "false").unwrap(), serde_json::json!(false));
        assert!(parse(&summary, "no").is_err());
        let theme = find("theme").unwrap();
        assert!(parse(&theme, "blue").is_err());
        assert!(find("hook_after_meeting").is_err());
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
        assert_eq!(list(&db).await.unwrap().len(), editable().len());
    }
}
