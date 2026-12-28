//! The commands set in Settings › Hooks, run before or after a meeting or a
//! dictation.

use std::time::Duration;

use anlg_hooks::{HookResult, ShellCommand, run_shell_command};
use sqlx::SqlitePool;

pub const LAST_RUN_SETTING: &str = "external_hooks_last_run";
const TIMEOUT_SETTING: &str = "hook_timeout_seconds";
const MAX_TIMEOUT_SECONDS: u64 = 600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum HookTrigger {
    BeforeMeeting,
    AfterMeeting,
    BeforeDictation,
    AfterDictation,
}

impl HookTrigger {
    fn name(self) -> &'static str {
        match self {
            Self::BeforeMeeting => "before_meeting",
            Self::AfterMeeting => "after_meeting",
            Self::BeforeDictation => "before_dictation",
            Self::AfterDictation => "after_dictation",
        }
    }

    fn setting(self) -> &'static str {
        match self {
            Self::BeforeMeeting => "hook_before_meeting",
            Self::AfterMeeting => "hook_after_meeting",
            Self::BeforeDictation => "hook_before_dictation",
            Self::AfterDictation => "hook_after_dictation",
        }
    }
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct HookContext {
    #[serde(default)]
    pub meeting_id: Option<String>,
    /// The dictation's text, written to the command's standard input.
    #[serde(default)]
    pub text: Option<String>,
    /// The app the dictation was typed into.
    #[serde(default)]
    pub app: Option<String>,
}

async fn setting(pool: &SqlitePool, id: &str) -> Option<serde_json::Value> {
    let raw: Option<String> =
        sqlx::query_scalar("SELECT value_json FROM app_settings WHERE id = ?")
            .bind(id)
            .fetch_optional(pool)
            .await
            .inspect_err(|error| tracing::warn!("[hooks] could not load setting '{id}': {error}"))
            .ok()
            .flatten();
    raw.and_then(|value| serde_json::from_str(&value).ok())
}

/// The title of `meeting_id`, or `None` when the meeting is sensitive or
/// deleted: its hooks don't run.
async fn meeting_title(pool: &SqlitePool, meeting_id: &str) -> Option<String> {
    sqlx::query_scalar(
        "SELECT title FROM sessions WHERE id = ? AND sensitive = 0 AND deleted_at IS NULL",
    )
    .bind(meeting_id)
    .fetch_optional(pool)
    .await
    .inspect_err(|error| tracing::warn!("[hooks] could not load the meeting: {error}"))
    .ok()
    .flatten()
}

fn default_timeout_seconds() -> u64 {
    anlg_settings_core::setting(TIMEOUT_SETTING)
        .default_value()
        .and_then(|seconds| seconds.as_u64())
        .unwrap_or(MAX_TIMEOUT_SECONDS)
}

/// Runs the command set for `trigger`, when hooks are on and one is set.
pub async fn run_hook(
    pool: &SqlitePool,
    trigger: HookTrigger,
    context: HookContext,
) -> Option<HookResult> {
    if anlg_managed_policy::disables(anlg_managed_policy::Feature::Transformations)
        || setting(pool, "external_hooks_enabled").await != Some(serde_json::Value::Bool(true))
    {
        return None;
    }
    let command = setting(pool, trigger.setting())
        .await
        .and_then(|value| value.as_str().map(str::trim).map(str::to_string))
        .filter(|command| !command.is_empty())?;
    let timeout = setting(pool, TIMEOUT_SETTING)
        .await
        .and_then(|value| value.as_f64())
        .filter(|seconds| seconds.is_finite() && *seconds >= 1.0)
        .map_or_else(default_timeout_seconds, |seconds| {
            (seconds as u64).min(MAX_TIMEOUT_SECONDS)
        });

    let mut env = vec![("LIBRELOG_EVENT".to_string(), trigger.name().to_string())];
    if let Some(meeting_id) = context.meeting_id.filter(|id| !id.is_empty()) {
        let title = meeting_title(pool, &meeting_id).await?;
        env.push(("LIBRELOG_MEETING_ID".to_string(), meeting_id));
        env.push(("LIBRELOG_MEETING_TITLE".to_string(), title));
    }
    if let Some(app) = context.app.filter(|app| !app.is_empty()) {
        env.push(("LIBRELOG_APP".to_string(), app));
    }
    let stdin = match trigger {
        HookTrigger::AfterDictation => Some(context.text.unwrap_or_default()),
        _ => None,
    };

    let result = run_shell_command(&ShellCommand {
        command,
        stdin,
        env,
        timeout: Duration::from_secs(timeout),
    })
    .await;
    record(pool, trigger, &result).await;
    Some(result)
}

async fn record(pool: &SqlitePool, trigger: HookTrigger, result: &HookResult) {
    let (status, detail) = if result.success {
        ("success", trigger.name().to_string())
    } else {
        let reason = result
            .stderr
            .lines()
            .rev()
            .find(|line| !line.trim().is_empty())
            .map(str::trim)
            .map(str::to_string)
            .or_else(|| result.exit_code.map(|code| format!("exit status {code}")))
            .unwrap_or_else(|| "failed".to_string());
        tracing::warn!(
            event = trigger.name(),
            exit_code = ?result.exit_code,
            stderr = %result.stderr,
            "[hooks] command failed"
        );
        ("error", format!("{}: {reason}", trigger.name()))
    };
    let at: String = sqlx::query_scalar("SELECT strftime('%Y-%m-%dT%H:%M:%fZ', 'now')")
        .fetch_one(pool)
        .await
        .unwrap_or_default();
    let record = serde_json::json!({ "at": at, "status": status, "detail": detail }).to_string();
    // Settings store strings JSON-encoded, so the record is encoded twice.
    if let Err(error) = sqlx::query(
        "INSERT INTO app_settings (id, value_json, updated_at)
         VALUES (?, ?, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
         ON CONFLICT(id) DO UPDATE SET
           value_json = excluded.value_json,
           updated_at = excluded.updated_at",
    )
    .bind(LAST_RUN_SETTING)
    .bind(serde_json::Value::String(record).to_string())
    .execute(pool)
    .await
    {
        tracing::warn!("[hooks] could not record the run: {error}");
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    async fn pool(settings: &[(&str, serde_json::Value)]) -> anlg_db_core::Db {
        let db = anlg_db_core::Db::connect_memory_plain().await.unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        for (id, value) in settings {
            sqlx::query("INSERT INTO app_settings (id, value_json) VALUES (?, ?)")
                .bind(id)
                .bind(value.to_string())
                .execute(db.pool())
                .await
                .unwrap();
        }
        db
    }

    #[tokio::test]
    async fn hooks_stay_off_until_turned_on_and_skip_sensitive_meetings() {
        let command = serde_json::json!("printf '%s' \"$LIBRELOG_MEETING_TITLE\"");
        let off = pool(&[("hook_after_meeting", command.clone())]).await;
        assert!(
            run_hook(
                off.pool(),
                HookTrigger::AfterMeeting,
                HookContext::default()
            )
            .await
            .is_none()
        );

        let on = pool(&[
            ("external_hooks_enabled", serde_json::json!(true)),
            ("hook_after_meeting", command),
        ])
        .await;
        sqlx::query(
            "INSERT INTO sessions (id, title, sensitive) VALUES ('open', 'Standup', 0), ('secret', 'Review', 1)",
        )
        .execute(on.pool())
        .await
        .unwrap();
        let context = |id: &str| HookContext {
            meeting_id: Some(id.to_string()),
            ..Default::default()
        };
        assert!(
            run_hook(on.pool(), HookTrigger::AfterMeeting, context("secret"))
                .await
                .is_none()
        );
        let result = run_hook(on.pool(), HookTrigger::AfterMeeting, context("open"))
            .await
            .unwrap();
        assert_eq!(result.stdout, "Standup");
    }

    #[tokio::test]
    async fn a_failed_command_is_recorded_as_the_last_run() {
        let db = pool(&[
            ("external_hooks_enabled", serde_json::json!(true)),
            (
                "hook_after_dictation",
                serde_json::json!("echo 'no such tool' >&2; exit 3"),
            ),
        ])
        .await;
        let result = run_hook(
            db.pool(),
            HookTrigger::AfterDictation,
            HookContext::default(),
        )
        .await
        .unwrap();
        assert_eq!(result.exit_code, Some(3));
        let stored: String = sqlx::query_scalar("SELECT value_json FROM app_settings WHERE id = ?")
            .bind(LAST_RUN_SETTING)
            .fetch_one(db.pool())
            .await
            .unwrap();
        let record: serde_json::Value =
            serde_json::from_str(&serde_json::from_str::<String>(&stored).unwrap()).unwrap();
        assert_eq!(record["status"], "error");
        assert_eq!(record["detail"], "after_dictation: no such tool");
    }
}
