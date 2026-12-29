use std::collections::HashMap;

use anlg_db_core::Db;
use anlg_settings_core::Source;
use serde_json::Value;

const OLD_FILE: &str = "legacy_settings_document";

/// Everything the current app has in its settings, read once.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    rows: HashMap<String, Value>,
}

impl Settings {
    pub async fn load(db: &Db) -> anyhow::Result<Self> {
        let rows: Vec<(String, String)> = sqlx::query_as("SELECT id, value_json FROM app_settings")
            .fetch_all(db.pool())
            .await?;
        let rows = rows
            .into_iter()
            .filter_map(|(id, json)| Some((id, serde_json::from_str(&json).ok()?)))
            .collect();
        Ok(Self { rows })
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

    /// The setting as it was chosen, or else its default.
    fn get(&self, key: &str) -> Option<Value> {
        let definition = anlg_settings_core::setting(key);
        self.row(key)
            .and_then(|value| definition.normalize(value, Source::Row))
            .or_else(|| {
                let value = definition.in_old_file(self.old_file()?)?;
                definition.normalize(value, Source::OldFile)
            })
            .or_else(|| definition.default_value())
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
