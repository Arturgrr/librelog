//! Annotations kept on the server: the bundle's manifest and summary here,
//! its frames, video and audio as files (`kind = annotation`, `parent_id` =
//! the annotation). Members of the space read them; agents read them through
//! MCP when their connection includes annotations, and may answer or resolve
//! them like a task.

use anlg_server_protocol::{
    AnnotationInfo, AnnotationReply, AnnotationStatus, CreateAnnotation, CreateAnnotationReply,
    Event, TokenScope, UpdateAnnotation, enum_str, parse_enum,
};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::{Json, Router, routing::delete, routing::get, routing::post};
use serde::Deserialize;
use serde_json::Value;
use sqlx::Row;

use crate::auth::{Caller, require_space_write, space_role};
use crate::events::Audience;
use crate::util::{new_id, now_ms};
use crate::{AppState, Error, Result};

const MAX_SUMMARY_CHARS: usize = 100_000;
const MAX_REPLY_CHARS: usize = 20_000;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/v1/annotations", post(create).get(list))
        .route(
            "/v1/annotations/{id}",
            get(one).patch(update).delete(remove),
        )
        .route("/v1/annotations/{id}/manifest", get(manifest))
        .route("/v1/annotations/{id}/replies", post(reply))
        .route(
            "/v1/annotations/{id}/replies/{reply_id}",
            delete(delete_reply),
        )
}

fn str_at<'a>(value: &'a Value, path: &[&str]) -> Option<&'a str> {
    let mut at = value;
    for key in path {
        at = at.get(key)?;
    }
    at.as_str()
}

fn safe_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub async fn replies(state: &AppState, annotation_id: &str) -> Result<Vec<AnnotationReply>> {
    let rows = sqlx::query(
        "SELECT * FROM annotation_replies WHERE annotation_id = $1 AND deleted_at IS NULL
         ORDER BY created_at",
    )
    .bind(annotation_id)
    .fetch_all(state.db.pool())
    .await?;
    Ok(rows.iter().map(reply_from_row).collect())
}

fn reply_from_row(row: &sqlx::any::AnyRow) -> AnnotationReply {
    AnnotationReply {
        id: row.get("id"),
        author_name: row.get("author_name"),
        agent: row.get::<Option<String>, _>("client_id").is_some(),
        body: row.get("body"),
        link: row.get("link"),
        created_at: row.get("created_at"),
    }
}

async fn info_from_row(state: &AppState, row: &sqlx::any::AnyRow) -> Result<AnnotationInfo> {
    let id: String = row.get("id");
    let files = sqlx::query(
        "SELECT * FROM files WHERE parent_id = $1 AND kind = 'annotation' AND status = 'ready'
         ORDER BY name",
    )
    .bind(&id)
    .fetch_all(state.db.pool())
    .await?;
    Ok(AnnotationInfo {
        space_id: row.get("space_id"),
        created_at: row.get("created_at"),
        duration_ms: row.get("duration_ms"),
        app: row.get("app"),
        window_title: row.get("window_title"),
        narration: row.get("narration"),
        summary: row.get("summary"),
        files: files.iter().map(super::files::file_from_row).collect(),
        uploaded_at: row.get("uploaded_at"),
        status: parse_enum(&row.get::<String, _>("status")).unwrap_or(AnnotationStatus::Open),
        resolved_at: row.get("resolved_at"),
        resolved_by: row.get("resolved_by"),
        replies: replies(state, &id).await?,
        id,
    })
}

/// An annotation and the space it is in, without checking who asks.
pub async fn load(state: &AppState, id: &str) -> Result<AnnotationInfo> {
    let row = sqlx::query("SELECT * FROM annotations WHERE id = $1 AND deleted_at IS NULL")
        .bind(id)
        .fetch_optional(state.db.pool())
        .await?
        .ok_or_else(|| Error::not_found("annotation"))?;
    info_from_row(state, &row).await
}

/// The annotations of some spaces, newest first.
pub async fn list_in(
    state: &AppState,
    space_ids: &[String],
    status: Option<AnnotationStatus>,
    since: Option<i64>,
    before: Option<i64>,
    limit: i64,
) -> Result<Vec<AnnotationInfo>> {
    let mut out = Vec::new();
    for space in space_ids {
        let rows = sqlx::query(
            "SELECT * FROM annotations WHERE space_id = $1 AND deleted_at IS NULL
               AND ($2 IS NULL OR status = $2) AND updated_at > $3
               AND created_at < $4
             ORDER BY created_at DESC LIMIT $5",
        )
        .bind(space)
        .bind(status.as_ref().map(enum_str))
        .bind(since.unwrap_or(-1))
        .bind(before.unwrap_or(i64::MAX))
        .bind(limit)
        .fetch_all(state.db.pool())
        .await?;
        for row in &rows {
            out.push(info_from_row(state, row).await?);
        }
    }
    out.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    out.truncate(limit.max(0) as usize);
    Ok(out)
}

async fn create(
    State(state): State<AppState>,
    caller: Caller,
    Json(body): Json<CreateAnnotation>,
) -> Result<Json<AnnotationInfo>> {
    caller.require(TokenScope::Write)?;
    require_space_write(&state, &caller, &body.space_id).await?;
    let encrypted: i64 = sqlx::query_scalar("SELECT encrypted FROM spaces WHERE id = $1")
        .bind(&body.space_id)
        .fetch_one(state.db.pool())
        .await?;
    if encrypted != 0 {
        return Err(Error::bad_request(
            "This space is end-to-end encrypted: annotations stay on your devices.",
        ));
    }
    let manifest = &body.manifest;
    let wanted = str_at(manifest, &["id"]).filter(|id| safe_id(id));
    let existing: Option<(String, String)> = match wanted {
        Some(id) => sqlx::query("SELECT user_id, space_id FROM annotations WHERE id = $1")
            .bind(id)
            .fetch_optional(state.db.pool())
            .await?
            .map(|r| (r.get("user_id"), r.get("space_id"))),
        None => None,
    };
    let id = match (&existing, wanted) {
        (Some((user, space)), Some(id)) if *user == caller.user_id && *space == body.space_id => {
            id.to_string()
        }
        (None, Some(id)) => id.to_string(),
        _ => new_id(),
    };
    let now = now_ms();
    let created_at = manifest
        .get("createdAtMs")
        .and_then(Value::as_i64)
        .unwrap_or(now);
    let duration_ms = manifest
        .get("durationMs")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let narration = str_at(manifest, &["transcript", "text"])
        .unwrap_or_default()
        .to_string();
    let summary: String = body.summary.chars().take(MAX_SUMMARY_CHARS).collect();
    let manifest_json = serde_json::to_string(manifest)?;
    if manifest_json.len() > 4 * 1024 * 1024 {
        return Err(Error::bad_request(
            "The annotation's manifest is over 4 MB.",
        ));
    }
    if existing.is_some() && id == wanted.unwrap_or_default() {
        sqlx::query(
            "UPDATE annotations SET manifest = $1, summary = $2, narration = $3, app = $4,
               window_title = $5, duration_ms = $6, updated_at = $7, deleted_at = NULL
             WHERE id = $8",
        )
        .bind(&manifest_json)
        .bind(&summary)
        .bind(&narration)
        .bind(str_at(manifest, &["target", "app"]))
        .bind(str_at(manifest, &["target", "windowTitle"]))
        .bind(duration_ms)
        .bind(now)
        .bind(&id)
        .execute(state.db.pool())
        .await?;
    } else {
        sqlx::query(
            "INSERT INTO annotations (id, space_id, user_id, manifest, summary, narration, app, window_title,
               duration_ms, created_at, uploaded_at, updated_at, status)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $11, 'open')",
        )
        .bind(&id)
        .bind(&body.space_id)
        .bind(&caller.user_id)
        .bind(&manifest_json)
        .bind(&summary)
        .bind(&narration)
        .bind(str_at(manifest, &["target", "app"]))
        .bind(str_at(manifest, &["target", "windowTitle"]))
        .bind(duration_ms)
        .bind(created_at)
        .bind(now)
        .execute(state.db.pool())
        .await?;
    }
    Ok(Json(load(&state, &id).await?))
}

/// The bundle's own `annotation.json`, to copy the annotation elsewhere.
async fn manifest(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> Result<Json<Value>> {
    caller.require(TokenScope::Read)?;
    readable(&state, &caller, &id).await?;
    Ok(Json(serde_json::from_str(
        &stored_manifest(&state, &id).await?,
    )?))
}

pub(crate) async fn stored_manifest(state: &AppState, id: &str) -> Result<String> {
    Ok(
        sqlx::query_scalar("SELECT manifest FROM annotations WHERE id = $1")
            .bind(id)
            .fetch_one(state.db.pool())
            .await?,
    )
}

#[derive(Deserialize)]
struct ListQuery {
    space_id: Option<String>,
    status: Option<String>,
    limit: Option<i64>,
    /// Only annotations created before this time, to page back.
    before: Option<i64>,
}

async fn list(
    State(state): State<AppState>,
    caller: Caller,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<AnnotationInfo>>> {
    caller.require(TokenScope::Read)?;
    let spaces: Vec<String> = match query.space_id {
        Some(space) => {
            space_role(&state, &caller, &space).await?;
            vec![space]
        }
        None => {
            sqlx::query_scalar(
                "SELECT m.space_id FROM space_members m JOIN spaces s ON s.id = m.space_id
             WHERE m.user_id = $1 AND s.deleted_at IS NULL",
            )
            .bind(&caller.user_id)
            .fetch_all(state.db.pool())
            .await?
        }
    };
    let status = query.status.as_deref().and_then(parse_enum);
    Ok(Json(
        list_in(
            &state,
            &spaces,
            status,
            None,
            query.before,
            query.limit.unwrap_or(100).clamp(1, 500),
        )
        .await?,
    ))
}

async fn readable(state: &AppState, caller: &Caller, id: &str) -> Result<AnnotationInfo> {
    let annotation = load(state, id).await?;
    space_role(state, caller, &annotation.space_id)
        .await
        .map_err(|_| Error::not_found("annotation"))?;
    Ok(annotation)
}

async fn one(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> Result<Json<AnnotationInfo>> {
    caller.require(TokenScope::Read)?;
    Ok(Json(readable(&state, &caller, &id).await?))
}

/// Who did something, as replies and the history show it.
pub struct Actor<'a> {
    pub user_id: &'a str,
    pub name: String,
    /// The agent's connection, when an agent did it.
    pub agent: Option<&'a str>,
}

pub async fn person_name(state: &AppState, user_id: &str) -> String {
    sqlx::query_scalar::<_, Option<String>>("SELECT COALESCE(name, email) FROM users WHERE id = $1")
        .bind(user_id)
        .fetch_optional(state.db.pool())
        .await
        .ok()
        .flatten()
        .flatten()
        .unwrap_or_else(|| "Someone".into())
}

/// Resolves or reopens an annotation and tells the space's devices.
pub async fn set_status(
    state: &AppState,
    annotation: &AnnotationInfo,
    status: AnnotationStatus,
    actor: &Actor<'_>,
) -> Result<AnnotationInfo> {
    let resolved = status == AnnotationStatus::Resolved;
    let now = now_ms();
    sqlx::query(
        "UPDATE annotations SET status = $1, resolved_at = $2, resolved_by = $3, updated_at = $4
         WHERE id = $5",
    )
    .bind(enum_str(&status))
    .bind(resolved.then_some(now))
    .bind(resolved.then(|| actor.name.clone()))
    .bind(now)
    .bind(&annotation.id)
    .execute(state.db.pool())
    .await?;
    state.events.send(
        Audience::Space(annotation.space_id.clone()),
        Event::Annotation {
            space_id: annotation.space_id.clone(),
            annotation_id: annotation.id.clone(),
            agent: actor.agent.map(|_| actor.name.clone()),
            status,
            reply: None,
        },
    );
    load(state, &annotation.id).await
}

pub async fn add_reply(
    state: &AppState,
    annotation: &AnnotationInfo,
    body: &CreateAnnotationReply,
    actor: &Actor<'_>,
) -> Result<AnnotationReply> {
    let text = body.body.trim();
    if text.is_empty() {
        return Err(Error::bad_request("Write the reply."));
    }
    let link = body
        .link
        .as_deref()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| {
            if l.starts_with("https://") || l.starts_with("http://") {
                Ok(l.chars().take(2000).collect::<String>())
            } else {
                Err(Error::bad_request(
                    "A link starts with https:// or http://.",
                ))
            }
        })
        .transpose()?;
    let id = new_id();
    let now = now_ms();
    sqlx::query(
        "INSERT INTO annotation_replies (id, annotation_id, user_id, client_id, author_name, body, link, created_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(&id)
    .bind(&annotation.id)
    .bind(actor.user_id)
    .bind(actor.agent)
    .bind(&actor.name)
    .bind(text.chars().take(MAX_REPLY_CHARS).collect::<String>())
    .bind(&link)
    .bind(now)
    .execute(state.db.pool())
    .await?;
    sqlx::query("UPDATE annotations SET updated_at = $1 WHERE id = $2")
        .bind(now)
        .bind(&annotation.id)
        .execute(state.db.pool())
        .await?;
    let row = sqlx::query("SELECT * FROM annotation_replies WHERE id = $1")
        .bind(&id)
        .fetch_one(state.db.pool())
        .await?;
    let reply = reply_from_row(&row);
    state.events.send(
        Audience::Space(annotation.space_id.clone()),
        Event::Annotation {
            space_id: annotation.space_id.clone(),
            annotation_id: annotation.id.clone(),
            agent: actor.agent.map(|_| actor.name.clone()),
            status: annotation.status,
            reply: Some(reply.clone()),
        },
    );
    Ok(reply)
}

async fn update(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
    Json(body): Json<UpdateAnnotation>,
) -> Result<Json<AnnotationInfo>> {
    caller.require(TokenScope::Write)?;
    let annotation = readable(&state, &caller, &id).await?;
    require_space_write(&state, &caller, &annotation.space_id).await?;
    let Some(status) = body.status else {
        return Ok(Json(annotation));
    };
    let actor = Actor {
        user_id: &caller.user_id,
        name: person_name(&state, &caller.user_id).await,
        agent: None,
    };
    Ok(Json(set_status(&state, &annotation, status, &actor).await?))
}

async fn remove(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> Result<StatusCode> {
    caller.require(TokenScope::Write)?;
    let row = sqlx::query(
        "SELECT user_id, space_id FROM annotations WHERE id = $1 AND deleted_at IS NULL",
    )
    .bind(&id)
    .fetch_optional(state.db.pool())
    .await?
    .ok_or_else(|| Error::not_found("annotation"))?;
    let owner: String = row.get("user_id");
    let space: String = row.get("space_id");
    if owner != caller.user_id {
        crate::auth::require_space_manage(&state, &caller, &space).await?;
    }
    let files: Vec<String> =
        sqlx::query_scalar("SELECT id FROM files WHERE parent_id = $1 AND kind = 'annotation'")
            .bind(&id)
            .fetch_all(state.db.pool())
            .await?;
    for file in files {
        super::files::delete_file(&state, &file).await?;
    }
    sqlx::query("UPDATE annotations SET deleted_at = $1, updated_at = $1 WHERE id = $2")
        .bind(now_ms())
        .bind(&id)
        .execute(state.db.pool())
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn reply(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
    Json(body): Json<CreateAnnotationReply>,
) -> Result<Json<AnnotationReply>> {
    caller.require(TokenScope::Write)?;
    let annotation = readable(&state, &caller, &id).await?;
    let actor = Actor {
        user_id: &caller.user_id,
        name: person_name(&state, &caller.user_id).await,
        agent: None,
    };
    Ok(Json(add_reply(&state, &annotation, &body, &actor).await?))
}

async fn delete_reply(
    State(state): State<AppState>,
    caller: Caller,
    Path((id, reply_id)): Path<(String, String)>,
) -> Result<StatusCode> {
    caller.require(TokenScope::Write)?;
    let annotation = readable(&state, &caller, &id).await?;
    let author: Option<String> = sqlx::query_scalar(
        "SELECT user_id FROM annotation_replies WHERE id = $1 AND annotation_id = $2",
    )
    .bind(&reply_id)
    .bind(&id)
    .fetch_optional(state.db.pool())
    .await?
    .flatten();
    if author.as_deref() != Some(caller.user_id.as_str()) {
        crate::auth::require_space_manage(&state, &caller, &annotation.space_id).await?;
    }
    remove_reply(&state, &caller, &reply_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Undoes an agent's reply.
pub async fn remove_reply(state: &AppState, caller: &Caller, reply_id: &str) -> Result<()> {
    let annotation_id: String =
        sqlx::query_scalar("SELECT annotation_id FROM annotation_replies WHERE id = $1")
            .bind(reply_id)
            .fetch_optional(state.db.pool())
            .await?
            .ok_or_else(|| Error::not_found("reply"))?;
    readable(state, caller, &annotation_id).await?;
    let now = now_ms();
    sqlx::query("UPDATE annotation_replies SET deleted_at = $1 WHERE id = $2")
        .bind(now)
        .bind(reply_id)
        .execute(state.db.pool())
        .await?;
    sqlx::query("UPDATE annotations SET updated_at = $1 WHERE id = $2")
        .bind(now)
        .bind(&annotation_id)
        .execute(state.db.pool())
        .await?;
    Ok(())
}

/// Undoes an agent's resolve or reopen.
pub async fn restore_status(
    state: &AppState,
    caller: &Caller,
    annotation_id: &str,
    status: &str,
    resolved_at: Option<i64>,
    resolved_by: Option<String>,
) -> Result<()> {
    let annotation = readable(state, caller, annotation_id).await?;
    require_space_write(state, caller, &annotation.space_id).await?;
    sqlx::query(
        "UPDATE annotations SET status = $1, resolved_at = $2, resolved_by = $3, updated_at = $4
         WHERE id = $5",
    )
    .bind(status)
    .bind(resolved_at)
    .bind(resolved_by)
    .bind(now_ms())
    .bind(annotation_id)
    .execute(state.db.pool())
    .await?;
    Ok(())
}
