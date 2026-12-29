use std::{collections::HashMap, sync::LazyLock};

use anlg_db_core::Db;
use anlg_managed_policy::Feature;
use anlg_settings_core::Source;
use serde::Deserialize;
use serde_json::Value;

use super::now;

const OLD_FILE: &str = "legacy_settings_document";
/// Where the settings are. The second table has the ones that go with the
/// person's workspace, and wins.
pub const SETTINGS_TABLES: &[&str] = &["app_settings", "synced_preferences"];

/// What the organization locks when it turns something off: the values that its
/// settings read as, and the rows that say so.
#[derive(Deserialize)]
struct Lock {
    settings: HashMap<String, Value>,
    rows: Vec<String>,
}

static LOCKS: LazyLock<Vec<Lock>> = LazyLock::new(|| {
    let mut locks: HashMap<String, Lock> = serde_json::from_str(include_str!(
        "../../../desktop/src/settings/managed-features.json"
    ))
    .expect("what a policy locks");
    let of = |feature: Feature| locks.remove(feature.id());
    anlg_managed_policy::current()
        .disabled()
        .filter_map(of)
        .collect()
});

/// Whether the organization decides the setting that a row of the settings has.
pub fn is_managed_row(row: &str) -> bool {
    LOCKS
        .iter()
        .any(|lock| lock.rows.iter().any(|other| other == row))
}

fn managed(key: &str) -> Option<&'static Value> {
    LOCKS.iter().find_map(|lock| lock.settings.get(key))
}

/// Everything the current app has in its settings, read once.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    rows: HashMap<String, Value>,
}

impl Settings {
    pub async fn load(db: &Db) -> anyhow::Result<Self> {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT id, value_json FROM (
               SELECT id, value_json, 0 AS rank FROM app_settings
               UNION ALL
               SELECT id, value_json, 1 AS rank FROM synced_preferences)
             ORDER BY rank",
        )
        .fetch_all(db.pool())
        .await?;
        let rows = rows
            .into_iter()
            .filter_map(|(id, json)| Some((id, serde_json::from_str(&json).ok()?)))
            .collect();
        Ok(Self { rows })
    }

    /// Whether the organization decides a setting.
    pub fn is_managed(key: &str) -> bool {
        managed(key).is_some()
    }

    /// What is stored under a name that is not one of the settings.
    pub fn row(&self, id: &str) -> Option<&Value> {
        self.rows.get(id)
    }

    /// What the settings file of older versions says.
    pub fn old_file(&self) -> Option<&Value> {
        self.row(OLD_FILE)
    }

    /// What was saved for a provider of AI, `kind` being `stt` or `llm`.
    pub fn provider(&self, kind: &str, provider: &str) -> Option<&Value> {
        self.row(&format!("ai_provider:{kind}:{provider}"))
            .or_else(|| self.old_file()?.get("ai")?.get(kind)?.get(provider))
    }

    /// What the organization or the person chose; none while it is the default.
    pub fn chosen(&self, key: &str) -> Option<Value> {
        if let Some(value) = managed(key) {
            return Some(value.clone());
        }
        let definition = anlg_settings_core::setting(key);
        self.row(key)
            .and_then(|value| definition.normalize(value, Source::Row))
            .or_else(|| {
                let value = definition.in_old_file(self.old_file()?)?;
                definition.normalize(value, Source::OldFile)
            })
    }

    /// The setting as it was chosen, or else its default.
    pub fn get(&self, key: &str) -> Option<Value> {
        self.chosen(key)
            .or_else(|| anlg_settings_core::setting(key).default_value())
    }

    /// As it will read once `value` is stored.
    pub fn set(&mut self, key: &str, value: Value) {
        self.rows.insert(key.to_owned(), value);
    }

    pub fn is_on(&self, key: &str) -> bool {
        self.get(key) == Some(Value::Bool(true))
    }

    /// Empty when it was never chosen.
    pub fn text(&self, key: &str) -> String {
        match self.get(key) {
            Some(Value::String(text)) => text.trim().to_owned(),
            _ => String::new(),
        }
    }

    /// Zero when it is not one, and never less.
    pub fn number(&self, key: &str) -> f64 {
        self.get(key)
            .and_then(|value| value.as_f64())
            .unwrap_or(0.)
            .max(0.)
    }

    pub fn list(&self, key: &str) -> Vec<Value> {
        serde_json::from_str(&self.text(key)).unwrap_or_default()
    }
}

/// Stores all of `values`, or none.
pub async fn set_settings(
    db: &Db,
    values: impl IntoIterator<Item = (String, Value)>,
) -> anyhow::Result<()> {
    let mut changes = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    for (key, value) in values {
        let synced = anlg_settings_core::find(&key).is_some_and(|setting| setting.is_synced);
        sqlx::query(if synced {
            "INSERT INTO synced_preferences (id, workspace_id, value_json, updated_at)
             VALUES (?1, COALESCE((
               SELECT json_extract(value_json, '$.workspace_id') FROM app_settings
               WHERE id = 'cloudsync_workspace_binding'), ''), ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET
               workspace_id = excluded.workspace_id,
               value_json = excluded.value_json, updated_at = excluded.updated_at"
        } else {
            "INSERT INTO app_settings (id, value_json, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET
               value_json = excluded.value_json, updated_at = excluded.updated_at"
        })
        .bind(key)
        .bind(value.to_string())
        .bind(now())
        .execute(&mut *changes)
        .await?;
    }
    changes.commit().await?;
    Ok(())
}

/// Forgets what was saved for a provider, its key aside.
pub async fn forget_provider(db: &Db, kind: &str, provider: &str) -> anyhow::Result<()> {
    let mut write = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    sqlx::query("DELETE FROM app_settings WHERE id = ?")
        .bind(format!("ai_provider:{kind}:{provider}"))
        .execute(&mut *write)
        .await?;
    let old: Option<String> =
        sqlx::query_scalar("SELECT value_json FROM app_settings WHERE id = ?")
            .bind(OLD_FILE)
            .fetch_optional(&mut *write)
            .await?;
    let mut old: Value = old
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default();
    let providers = old
        .pointer_mut(&format!("/ai/{kind}"))
        .and_then(Value::as_object_mut);
    if providers.is_some_and(|providers| providers.remove(provider).is_some()) {
        sqlx::query("UPDATE app_settings SET value_json = ?, updated_at = ? WHERE id = ?")
            .bind(old.to_string())
            .bind(super::now())
            .bind(OLD_FILE)
            .execute(&mut *write)
            .await?;
    }
    write.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{Store, set_setting, setting};

    #[test]
    fn a_setting_of_the_workspace_has_its_own_table_and_wins() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        let settings = store
            .block_on(|db| async move {
                // As this app wrote it before.
                sqlx::query(
                    "INSERT INTO app_settings (id, value_json) VALUES ('theme', '\"dark\"')",
                )
                .execute(db.pool())
                .await?;
                assert_eq!(Settings::load(&db).await?.text("theme"), "dark");
                assert_eq!(setting(&db, "theme").await?, Some("dark".into()));
                set_setting(&db, "theme", "light".into()).await?;
                set_setting(&db, "home_screen", "notes".into()).await?;
                assert_eq!(setting(&db, "theme").await?, Some("light".into()));
                let synced: Vec<(String, String)> =
                    sqlx::query_as("SELECT id, value_json FROM synced_preferences")
                        .fetch_all(db.pool())
                        .await?;
                assert_eq!(synced, [("theme".into(), "\"light\"".into())]);
                Settings::load(&db).await
            })
            .unwrap();
        assert_eq!(settings.text("theme"), "light");
        assert_eq!(settings.text("home_screen"), "notes");
        assert_eq!(settings.chosen("week_start"), None);
    }
}
