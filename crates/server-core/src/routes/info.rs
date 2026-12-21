//! What the app reads to show a server: who it is, its health, its settings.

use anlg_server_protocol::{
    API_MAJOR, API_MINOR, DiskUsage, ExecutorKind, QueueStatus, RecentError, ServerInfo,
    ServerSettings, ServerStatus, TokenScope, UpdateServerSettings, UpdateStatus,
};
use axum::extract::State;
use axum::http::StatusCode;
use axum::{Json, Router, routing::get, routing::post};
use serde_json::Value;
use sqlx::Row;

use crate::auth::Caller;
use crate::{AppState, Error, Result};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/v1/info", get(info))
        .route("/v1/status", get(status))
        .route("/v1/settings", get(settings).patch(update_settings))
        .route("/v1/update", post(trigger_update))
        .route("/v1/openapi.json", get(openapi))
        .route("/healthz", get(|| async { "ok" }))
}

pub async fn server_info(state: &AppState) -> Result<ServerInfo> {
    let settings = state.settings().await?;
    let mut features = vec![
        "sync".to_string(),
        "files".into(),
        "jobs".into(),
        "mcp".into(),
        "search".into(),
        "publications".into(),
        "spaces".into(),
        "webhooks".into(),
        "live".into(),
        "openai".into(),
    ];
    features.extend(state.policy.features());
    Ok(ServerInfo {
        name: settings.name,
        kind: state.policy.kind(),
        version: state.config.version.clone(),
        api_major: API_MAJOR,
        api_minor: API_MINOR,
        e2ee_default: state.policy.e2ee_default(),
        public_url: state.public_base().await,
        needs_owner: state.policy.kind() == anlg_server_protocol::ServerKind::SelfHosted
            && !crate::auth::has_owner(state).await?,
        features,
        privacy: state.policy.privacy(state),
    })
}

async fn info(State(state): State<AppState>) -> Result<Json<ServerInfo>> {
    Ok(Json(server_info(&state).await?))
}

async fn status(State(state): State<AppState>, caller: Caller) -> Result<Json<ServerStatus>> {
    caller.require(TokenScope::Read)?;
    let pool = state.db.pool();
    let scope_all = caller.is_admin();
    let used: i64 = if scope_all {
        sqlx::query_scalar("SELECT CAST(COALESCE(SUM(size_bytes), 0) AS BIGINT) FROM files")
            .fetch_one(pool)
            .await?
    } else {
        sqlx::query_scalar(
            "SELECT CAST(COALESCE(SUM(size_bytes), 0) AS BIGINT) FROM files WHERE user_id = $1",
        )
        .bind(&caller.user_id)
        .fetch_one(pool)
        .await?
    };
    let audio: i64 = sqlx::query_scalar(
        "SELECT CAST(COALESCE(SUM(size_bytes), 0) AS BIGINT) FROM files
         WHERE kind = 'audio' AND ($1 = 1 OR user_id = $2)",
    )
    .bind(i64::from(scope_all))
    .bind(&caller.user_id)
    .fetch_one(pool)
    .await?;
    let published: i64 = sqlx::query_scalar(
        "SELECT CAST(COALESCE(SUM(size_bytes), 0) AS BIGINT) FROM publications
         WHERE revoked_at IS NULL AND ($1 = 1 OR user_id = $2)",
    )
    .bind(i64::from(scope_all))
    .bind(&caller.user_id)
    .fetch_one(pool)
    .await?;
    let count = |status: &'static str| {
        let state = state.clone();
        async move {
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM jobs WHERE status = $1")
                .bind(status)
                .fetch_one(state.db.pool())
                .await
        }
    };
    let day_ago = crate::util::now_ms() - 24 * 60 * 60 * 1000;
    let failed: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM jobs WHERE status = 'failed' AND finished_at > $1",
    )
    .bind(day_ago)
    .fetch_one(pool)
    .await?;
    let last_sync_at: Option<i64> = sqlx::query_scalar(
        "SELECT MAX(c.created_at) FROM changes c JOIN space_members m ON m.space_id = c.space_id
         WHERE m.user_id = $1",
    )
    .bind(&caller.user_id)
    .fetch_one(pool)
    .await?;
    let errors = if scope_all {
        sqlx::query("SELECT at, source, message FROM server_errors ORDER BY at DESC LIMIT 20")
            .fetch_all(pool)
            .await?
            .iter()
            .map(|r| RecentError {
                at: r.get("at"),
                source: r.get("source"),
                message: r.get("message"),
            })
            .collect()
    } else {
        Vec::new()
    };
    let models = super::jobs::list_models(&state).await.unwrap_or_default();
    Ok(Json(ServerStatus {
        info: server_info(&state).await?,
        disk: DiskUsage {
            used_bytes: used,
            audio_bytes: audio,
            published_bytes: published,
            free_bytes: free_bytes(&state),
            quota_bytes: state.policy.storage_quota(&state, &caller.user_id).await?,
        },
        queue: QueueStatus {
            queued: count("queued").await?,
            running: count("running").await?,
            failed_last_day: failed,
            executor: state.executor_kind(),
        },
        models,
        last_sync_at,
        recent_errors: errors,
        update: if scope_all {
            Some(update_status(&state).await)
        } else {
            None
        },
        uptime_secs: state.started_at.elapsed().as_secs() as i64,
    }))
}

fn free_bytes(state: &AppState) -> Option<i64> {
    let disks = sysinfo::Disks::new_with_refreshed_list();
    let data = std::fs::canonicalize(&state.config.data_dir).ok()?;
    disks
        .iter()
        .filter(|d| data.starts_with(d.mount_point()))
        .max_by_key(|d| d.mount_point().as_os_str().len())
        .map(|d| d.available_space() as i64)
}

async fn update_status(state: &AppState) -> UpdateStatus {
    let latest = match &state.config.update_check_url {
        Some(url) => latest_version(state, url).await,
        None => None,
    };
    UpdateStatus {
        current: state.config.version.clone(),
        latest,
        can_self_update: state.config.update_hook.is_some(),
        command: state.config.update_command.clone(),
    }
}

/// The newest `server-v*` release on GitHub.
async fn latest_version(state: &AppState, url: &str) -> Option<String> {
    let releases: Value = state
        .http
        .get(url)
        .header("accept", "application/vnd.github+json")
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()?;
    releases
        .as_array()?
        .iter()
        .filter(|r| !r.get("draft").and_then(Value::as_bool).unwrap_or(false))
        .filter_map(|r| r.get("tag_name")?.as_str()?.strip_prefix("server-v"))
        .map(str::to_string)
        .next()
}

async fn trigger_update(State(state): State<AppState>, caller: Caller) -> Result<StatusCode> {
    caller.require_admin()?;
    let Some((url, token)) = state.config.update_hook.clone() else {
        return Err(Error::bad_request(format!(
            "This server cannot update itself. Run: {}",
            state.config.update_command
        )));
    };
    // Watchtower replaces the container; the answer may never come back.
    let http = state.http.clone();
    tokio::spawn(async move {
        if let Err(error) = http
            .post(url)
            .bearer_auth(token)
            .timeout(std::time::Duration::from_secs(600))
            .send()
            .await
        {
            tracing::warn!(%error, "the update hook failed");
        }
    });
    Ok(StatusCode::ACCEPTED)
}

async fn settings(State(state): State<AppState>, caller: Caller) -> Result<Json<ServerSettings>> {
    caller.require_admin()?;
    Ok(Json(shown_settings(&state, state.settings().await?).await))
}

/// Settings as the app sees them: secrets never leave the server.
async fn shown_settings(state: &AppState, mut settings: ServerSettings) -> ServerSettings {
    settings.runpod_configured = state.runpod_configured().await;
    if let Some(backup) = &mut settings.backup {
        backup.secret_access_key = None;
    }
    settings
}

fn optional_url(value: Option<String>, what: &str) -> Result<Option<String>> {
    let value = value
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());
    if let Some(url) = &value
        && !(url.starts_with("https://") || url.starts_with("http://"))
    {
        return Err(Error::bad_request(format!("{what} is not a URL.")));
    }
    Ok(value)
}

async fn update_settings(
    State(state): State<AppState>,
    caller: Caller,
    Json(body): Json<UpdateServerSettings>,
) -> Result<Json<ServerSettings>> {
    caller.require_admin()?;
    let mut settings = state.settings().await?;
    if let Some(name) = body.name.filter(|n| !n.trim().is_empty()) {
        settings.name = name.trim().into();
    }
    if let Some(url) = body.public_url {
        if let Some(url) = &url {
            url::Url::parse(url)
                .map_err(|_| Error::bad_request("The public address is not a URL."))?;
        }
        settings.public_url = url;
    }
    if let Some(quota) = body.default_quota_bytes {
        settings.default_quota_bytes = quota;
    }
    if let Some(days) = body.audio_retention_days {
        if days.is_some_and(|d| d < 1) {
            return Err(Error::bad_request("Keep audio at least one day."));
        }
        settings.audio_retention_days = days;
    }
    if let Some(on) = body.mcp_private_network {
        settings.mcp_private_network = on;
    }
    if let Some(model) = body.stt_model {
        settings.stt_model = model;
    }
    if let Some(model) = body.llm_model {
        settings.llm_model = model;
    }
    if let Some(model) = body.embedding_model {
        settings.embedding_model = model;
    }
    if let Some(key) = body.runpod_api_key {
        let key = key.map(|k| k.trim().to_string()).filter(|k| !k.is_empty());
        state.set_runpod_key(key.as_deref()).await?;
    }
    if let Some(endpoint) = body.runpod_stt_endpoint {
        settings.runpod_stt_endpoint = endpoint.filter(|e| !e.trim().is_empty());
    }
    if let Some(endpoint) = body.runpod_llm_endpoint {
        settings.runpod_llm_endpoint = endpoint.filter(|e| !e.trim().is_empty());
    }
    if let Some(endpoint) = body.runpod_embedding_endpoint {
        settings.runpod_embedding_endpoint = endpoint.filter(|e| !e.trim().is_empty());
    }
    if let Some(url) = body.gpu_stt_url {
        settings.gpu_stt_url = optional_url(url, "The transcription address")?;
    }
    if let Some(url) = body.gpu_llm_url {
        settings.gpu_llm_url = optional_url(url, "The language model address")?;
    }
    if body.executor.is_some() {
        // A key or GPU machine set in this same change counts.
        state.save_settings(settings.clone()).await?;
    }
    if let Some(executor) = body.executor {
        if !state.engine.available().contains(&executor) {
            return Err(Error::bad_request(match executor {
                ExecutorKind::RunPod => "RunPod is not set up: add its API key and endpoints.",
                ExecutorKind::Local => "Local processing is not set up on this server.",
            }));
        }
        settings.executor = executor;
    }
    if let Some(backup) = body.backup {
        settings.backup = match backup {
            Some(mut next) => {
                if next.bucket.trim().is_empty() {
                    return Err(Error::bad_request("Name the bucket."));
                }
                let before = settings.backup.take();
                // An empty secret keeps the one already saved.
                if next.secret_access_key.as_deref().is_none_or(str::is_empty) {
                    next.secret_access_key =
                        before.as_ref().and_then(|b| b.secret_access_key.clone());
                }
                next.keep = next.keep.clamp(1, 365);
                next.last_backup_at = before.as_ref().and_then(|b| b.last_backup_at);
                next.last_error = None;
                Some(next)
            }
            None => None,
        };
    }
    if let Some(max) = body.max_jobs_per_user {
        settings.max_jobs_per_user = max.clamp(1, 64);
    }
    if let Some(keep) = body.version_retention {
        settings.version_retention = keep.clamp(1, 10_000);
    }
    state.save_settings(settings.clone()).await?;
    Ok(Json(shown_settings(&state, settings).await))
}

async fn openapi(State(state): State<AppState>) -> Json<Value> {
    Json(crate::openapi::document(&state.config.version))
}
