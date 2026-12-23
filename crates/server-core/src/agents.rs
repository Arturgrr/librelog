//! The agents connected through MCP: what each one may read, whether it is
//! on, what it did, and undoing what it wrote.
//!
//! A connection is an OAuth client, a personal token or a paired device. Each
//! has a scope chosen in the app; one without a scope reads nothing.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anlg_agent_access::MeetingScope;
use anlg_server_protocol::{
    McpActivity, McpActivityKind, McpClient, McpPrivacy, McpScope, SyncChange, TokenScope,
    UpdateMcpClient, enum_str, parse_enum,
};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::{Json, Router, routing::get, routing::post};
use serde::Deserialize;
use sqlx::Row;

use crate::auth::{Caller, TokenKind};
use crate::replica::Written;
use crate::util::{new_id, now_ms, random_bytes};
use crate::{AppState, Error, Result};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/v1/mcp/clients", get(clients))
        .route(
            "/v1/mcp/clients/{id}",
            axum::routing::patch(update_client).delete(revoke_client),
        )
        .route("/v1/mcp/privacy", get(privacy).put(set_privacy))
        .route("/v1/mcp/activity", get(activity))
        .route("/v1/mcp/activity/{id}/undo", post(undo))
}

/// One agent connection, as the MCP tools see it.
#[derive(Debug, Clone)]
pub struct Connection {
    pub key: String,
    pub name: String,
    pub user_id: String,
    pub scope: Option<McpScope>,
    pub last_checked_at: Option<i64>,
}

impl Connection {
    pub fn meetings(&self) -> MeetingScope {
        self.scope.as_ref().map(meeting_scope).unwrap_or_default()
    }

    pub fn spaces(&self) -> &[String] {
        self.scope
            .as_ref()
            .map(|s| s.space_ids.as_slice())
            .unwrap_or_default()
    }

    pub fn reads_annotations(&self) -> bool {
        self.scope.as_ref().is_some_and(|s| s.annotations)
    }

    pub fn writes_notes(&self) -> bool {
        self.scope.as_ref().is_some_and(|s| s.write_notes)
    }
}

pub fn meeting_scope(scope: &McpScope) -> MeetingScope {
    MeetingScope {
        all_meetings: scope.all_meetings,
        folders: scope.folders.clone(),
        tags: scope.tags.clone(),
    }
}

/// The key a connection's settings are kept under.
pub fn connection_key(caller: &Caller) -> String {
    match &caller.kind {
        TokenKind::OAuth { client_id } => client_id.clone(),
        TokenKind::Personal => format!("token:{}", caller.token_id.clone().unwrap_or_default()),
        TokenKind::Device => format!("device:{}", caller.device_id.clone().unwrap_or_default()),
    }
}

/// How long an agent's labels are remembered after its last call.
const KEEP_LABELS: Duration = Duration::from_secs(12 * 60 * 60);

/// The labels each connection was given for private data. Only in memory, so
/// the values are never stored twice; an agent whose labels are gone is told
/// to read again.
#[derive(Default)]
pub struct Labels(Mutex<HashMap<(String, String), (Instant, SharedRedactor)>>);

pub type SharedRedactor = Arc<Mutex<anlg_pii::Redactor>>;

impl Labels {
    fn of(&self, connection: &Connection) -> SharedRedactor {
        let now = Instant::now();
        let mut all = self.0.lock().unwrap();
        all.retain(|_, (used, _)| now.duration_since(*used) < KEEP_LABELS);
        let (used, redactor) = all
            .entry((connection.user_id.clone(), connection.key.clone()))
            .or_insert_with(|| {
                // An agent that goes on after a restart still writes the
                // labels it had, which must not stand for another value.
                let first = 1000 + u32::from(u16::from_le_bytes(random_bytes())) % 9000;
                (
                    now,
                    Arc::new(Mutex::new(
                        anlg_pii::Redactor::default().numbered_from(first),
                    )),
                )
            });
        *used = now;
        redactor.clone()
    }
}

/// Hides from a connection the private data its person chose.
pub async fn redactor(state: &AppState, connection: &Connection) -> Result<SharedRedactor> {
    let kinds = hidden_kinds(state, &connection.user_id).await?;
    let redactor = state.labels.of(connection);
    redactor.lock().unwrap().set_kinds(kinds);
    Ok(redactor)
}

async fn hidden_kinds(state: &AppState, user_id: &str) -> Result<Vec<anlg_pii::Kind>> {
    let stored: Option<String> =
        sqlx::query_scalar("SELECT hide FROM mcp_privacy WHERE user_id = $1")
            .bind(user_id)
            .fetch_optional(state.db.pool())
            .await?;
    anlg_pii::kinds_from_setting(stored.as_deref()).map_err(Error::internal)
}

async fn privacy(State(state): State<AppState>, caller: Caller) -> Result<Json<McpPrivacy>> {
    caller.require(TokenScope::Read)?;
    let hide = hidden_kinds(&state, &caller.user_id)
        .await?
        .iter()
        .map(enum_str)
        .collect();
    Ok(Json(McpPrivacy { hide }))
}

async fn set_privacy(
    State(state): State<AppState>,
    caller: Caller,
    Json(body): Json<McpPrivacy>,
) -> Result<StatusCode> {
    caller.require(TokenScope::Write)?;
    let hide = serde_json::to_string(&body.hide)?;
    anlg_pii::kinds_from_setting(Some(&hide)).map_err(Error::bad_request)?;
    sqlx::query(
        "INSERT INTO mcp_privacy (user_id, hide, updated_at) VALUES ($1, $2, $3)
         ON CONFLICT (user_id) DO UPDATE SET hide = excluded.hide, updated_at = excluded.updated_at",
    )
    .bind(&caller.user_id)
    .bind(&hide)
    .bind(now_ms())
    .execute(state.db.pool())
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// A scope must name a space it may read, and say which meetings.
pub fn validate_scope(scope: &McpScope) -> Result<()> {
    if scope.space_ids.is_empty() {
        return Err(Error::bad_request(
            "Choose at least one space for this agent.",
        ));
    }
    if !scope.all_meetings
        && scope.folders.is_empty()
        && scope.tags.is_empty()
        && !scope.annotations
    {
        return Err(Error::bad_request(
            "Choose the folders or tags this agent reads, all meetings, or annotations.",
        ));
    }
    Ok(())
}

async fn connection_name(state: &AppState, caller: &Caller, key: &str) -> Result<String> {
    let name: Option<String> = match &caller.kind {
        TokenKind::OAuth { client_id } => {
            sqlx::query_scalar("SELECT name FROM oauth_clients WHERE id = $1")
                .bind(client_id)
                .fetch_optional(state.db.pool())
                .await?
        }
        TokenKind::Personal => {
            sqlx::query_scalar("SELECT name FROM api_tokens WHERE id = $1")
                .bind(&caller.token_id)
                .fetch_optional(state.db.pool())
                .await?
        }
        TokenKind::Device => {
            sqlx::query_scalar("SELECT name FROM devices WHERE id = $1")
                .bind(&caller.device_id)
                .fetch_optional(state.db.pool())
                .await?
        }
    };
    Ok(name.unwrap_or_else(|| key.to_string()))
}

/// The caller's connection, created (with no scope) the first time a
/// personal token or device uses MCP, so the app can list and scope it.
pub async fn connection(state: &AppState, caller: &Caller) -> Result<(Connection, bool)> {
    let key = connection_key(caller);
    let row = sqlx::query(
        "SELECT enabled, scope, last_checked_at FROM mcp_grants WHERE user_id = $1 AND client_id = $2",
    )
    .bind(&caller.user_id)
    .bind(&key)
    .fetch_optional(state.db.pool())
    .await?;
    let (enabled, scope, last_checked_at) = match row {
        Some(row) => (
            row.get::<i64, _>("enabled") != 0,
            row.get::<Option<String>, _>("scope")
                .and_then(|s| serde_json::from_str(&s).ok()),
            row.get("last_checked_at"),
        ),
        None => {
            sqlx::query(
                "INSERT INTO mcp_grants (user_id, client_id, enabled, scope, updated_at)
                 VALUES ($1, $2, 1, NULL, $3) ON CONFLICT (user_id, client_id) DO NOTHING",
            )
            .bind(&caller.user_id)
            .bind(&key)
            .bind(now_ms())
            .execute(state.db.pool())
            .await?;
            (true, None, None)
        }
    };
    Ok((
        Connection {
            name: connection_name(state, caller, &key).await?,
            key,
            user_id: caller.user_id.clone(),
            scope,
            last_checked_at,
        },
        enabled,
    ))
}

/// Saves the scope approved for an OAuth agent; the next token carries it.
pub async fn grant(
    state: &AppState,
    user_id: &str,
    client_id: &str,
    scope: &McpScope,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO mcp_grants (user_id, client_id, enabled, scope, updated_at)
         VALUES ($1, $2, 1, $3, $4)
         ON CONFLICT (user_id, client_id) DO UPDATE SET enabled = 1, scope = excluded.scope,
           updated_at = excluded.updated_at",
    )
    .bind(user_id)
    .bind(client_id)
    .bind(serde_json::to_string(scope)?)
    .bind(now_ms())
    .execute(state.db.pool())
    .await?;
    Ok(())
}

pub async fn set_last_checked(state: &AppState, connection: &Connection, at: i64) -> Result<()> {
    sqlx::query("UPDATE mcp_grants SET last_checked_at = $1 WHERE user_id = $2 AND client_id = $3")
        .bind(at)
        .bind(&connection.user_id)
        .bind(&connection.key)
        .execute(state.db.pool())
        .await?;
    Ok(())
}

/// What undoing a write puts back.
#[derive(Debug, Clone, serde::Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Undo {
    Records {
        space_id: String,
        records: Vec<Written>,
    },
    AnnotationStatus {
        annotation_id: String,
        status: String,
        resolved_at: Option<i64>,
        resolved_by: Option<String>,
    },
    AnnotationReply {
        reply_id: String,
    },
}

pub struct Entry<'a> {
    pub tool: &'a str,
    pub kind: McpActivityKind,
    pub space_id: Option<&'a str>,
    pub target: Option<&'a str>,
    pub summary: String,
    pub undo: Option<Undo>,
}

/// Records one thing an agent did. History never stops the agent's call.
pub async fn log(state: &AppState, connection: &Connection, entry: Entry<'_>) {
    let undo = entry
        .undo
        .as_ref()
        .and_then(|u| serde_json::to_string(u).ok());
    let result = sqlx::query(
        "INSERT INTO mcp_activity (id, user_id, client_id, client_name, tool, kind, space_id, target, summary, undo, created_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
    )
    .bind(new_id())
    .bind(&connection.user_id)
    .bind(&connection.key)
    .bind(&connection.name)
    .bind(entry.tool)
    .bind(enum_str(&entry.kind))
    .bind(entry.space_id)
    .bind(entry.target)
    .bind(entry.summary.chars().take(500).collect::<String>())
    .bind(undo)
    .bind(now_ms())
    .execute(state.db.pool())
    .await;
    if let Err(error) = result {
        tracing::warn!(%error, "could not record an agent's activity");
    }
}

/// The agents that may use MCP on the caller's account.
async fn clients(State(state): State<AppState>, caller: Caller) -> Result<Json<Vec<McpClient>>> {
    caller.require(TokenScope::Read)?;
    let mut out: Vec<McpClient> = Vec::new();
    let oauth = sqlx::query(
        "SELECT c.id, c.name, c.redirect_uris, c.created_at, t.scopes, t.last_used_at
         FROM api_tokens t JOIN oauth_clients c ON c.id = t.client_id
         WHERE t.user_id = $1 AND t.revoked_at IS NULL
         ORDER BY t.last_used_at DESC",
    )
    .bind(&caller.user_id)
    .fetch_all(state.db.pool())
    .await?;
    let mut seen = std::collections::HashSet::new();
    for row in &oauth {
        let id: String = row.get("id");
        if !seen.insert(id.clone()) {
            continue;
        }
        out.push(McpClient {
            name: row.get("name"),
            redirect_uris: serde_json::from_str(&row.get::<String, _>("redirect_uris"))
                .unwrap_or_default(),
            created_at: row.get("created_at"),
            approved: true,
            scopes: serde_json::from_str(&row.get::<String, _>("scopes")).unwrap_or_default(),
            last_used_at: row.get("last_used_at"),
            enabled: true,
            scope: None,
            id,
        });
    }
    // Personal tokens and devices that used MCP have a grant but no OAuth client.
    let others = sqlx::query(
        "SELECT g.client_id, g.updated_at,
           COALESCE(t.name, d.name) AS name, COALESCE(t.created_at, d.created_at) AS created_at,
           t.scopes, COALESCE(t.last_used_at, d.last_seen_at) AS last_used_at
         FROM mcp_grants g
         LEFT JOIN api_tokens t ON g.client_id = 'token:' || t.id AND t.revoked_at IS NULL
         LEFT JOIN devices d ON g.client_id = 'device:' || d.id
         WHERE g.user_id = $1 AND (t.id IS NOT NULL OR d.id IS NOT NULL)",
    )
    .bind(&caller.user_id)
    .fetch_all(state.db.pool())
    .await?;
    for row in &others {
        out.push(McpClient {
            id: row.get("client_id"),
            name: row.get("name"),
            redirect_uris: Vec::new(),
            created_at: row.get("created_at"),
            approved: true,
            scopes: row
                .get::<Option<String>, _>("scopes")
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_else(|| vec![TokenScope::Mcp]),
            last_used_at: row.get("last_used_at"),
            enabled: true,
            scope: None,
        });
    }
    let grants = sqlx::query("SELECT client_id, enabled, scope FROM mcp_grants WHERE user_id = $1")
        .bind(&caller.user_id)
        .fetch_all(state.db.pool())
        .await?;
    for client in &mut out {
        if let Some(row) = grants
            .iter()
            .find(|r| r.get::<String, _>("client_id") == client.id)
        {
            client.enabled = row.get::<i64, _>("enabled") != 0;
            client.scope = row
                .get::<Option<String>, _>("scope")
                .and_then(|s| serde_json::from_str(&s).ok());
        }
    }
    Ok(Json(out))
}

async fn update_client(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
    Json(body): Json<UpdateMcpClient>,
) -> Result<StatusCode> {
    caller.require(TokenScope::Write)?;
    if let Some(scope) = &body.scope {
        validate_scope(scope)?;
        for space in &scope.space_ids {
            crate::auth::space_role(&state, &caller, space).await?;
        }
    }
    let now = now_ms();
    sqlx::query(
        "INSERT INTO mcp_grants (user_id, client_id, enabled, scope, updated_at)
         VALUES ($1, $2, 1, NULL, $3) ON CONFLICT (user_id, client_id) DO NOTHING",
    )
    .bind(&caller.user_id)
    .bind(&id)
    .bind(now)
    .execute(state.db.pool())
    .await?;
    if let Some(enabled) = body.enabled {
        sqlx::query(
            "UPDATE mcp_grants SET enabled = $1, updated_at = $2 WHERE user_id = $3 AND client_id = $4",
        )
        .bind(i64::from(enabled))
        .bind(now)
        .bind(&caller.user_id)
        .bind(&id)
        .execute(state.db.pool())
        .await?;
    }
    if let Some(scope) = &body.scope {
        sqlx::query(
            "UPDATE mcp_grants SET scope = $1, updated_at = $2 WHERE user_id = $3 AND client_id = $4",
        )
        .bind(serde_json::to_string(scope)?)
        .bind(now)
        .bind(&caller.user_id)
        .bind(&id)
        .execute(state.db.pool())
        .await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn revoke_client(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> Result<StatusCode> {
    caller.require(TokenScope::Write)?;
    let now = now_ms();
    if let Some(token) = id.strip_prefix("token:") {
        sqlx::query("UPDATE api_tokens SET revoked_at = $1 WHERE id = $2 AND user_id = $3")
            .bind(now)
            .bind(token)
            .bind(&caller.user_id)
            .execute(state.db.pool())
            .await?;
    } else if !id.starts_with("device:") {
        sqlx::query(
            "UPDATE api_tokens SET revoked_at = $1
             WHERE client_id = $2 AND user_id = $3 AND revoked_at IS NULL",
        )
        .bind(now)
        .bind(&id)
        .bind(&caller.user_id)
        .execute(state.db.pool())
        .await?;
    }
    sqlx::query("DELETE FROM mcp_grants WHERE user_id = $1 AND client_id = $2")
        .bind(&caller.user_id)
        .bind(&id)
        .execute(state.db.pool())
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct ActivityQuery {
    client_id: Option<String>,
    /// Only writes, the ones that can be undone.
    #[serde(default)]
    writes: bool,
    before: Option<i64>,
    limit: Option<i64>,
}

fn activity_from_row(row: &sqlx::any::AnyRow) -> McpActivity {
    let undone_at: Option<i64> = row.get("undone_at");
    let undo: Option<String> = row.get("undo");
    McpActivity {
        id: row.get("id"),
        client_id: row.get("client_id"),
        client_name: row.get("client_name"),
        tool: row.get("tool"),
        kind: parse_enum(&row.get::<String, _>("kind")).unwrap_or(McpActivityKind::Read),
        space_id: row.get("space_id"),
        target: row.get("target"),
        summary: row.get("summary"),
        can_undo: undo.is_some() && undone_at.is_none(),
        undone_at,
        created_at: row.get("created_at"),
    }
}

async fn activity(
    State(state): State<AppState>,
    caller: Caller,
    Query(query): Query<ActivityQuery>,
) -> Result<Json<Vec<McpActivity>>> {
    caller.require(TokenScope::Read)?;
    let rows = sqlx::query(
        "SELECT * FROM mcp_activity WHERE user_id = $1 AND ($2 IS NULL OR client_id = $2)
           AND ($3 = 0 OR kind = 'write') AND created_at < $4
         ORDER BY created_at DESC LIMIT $5",
    )
    .bind(&caller.user_id)
    .bind(&query.client_id)
    .bind(i64::from(query.writes))
    .bind(query.before.unwrap_or(i64::MAX))
    .bind(query.limit.unwrap_or(100).clamp(1, 500))
    .fetch_all(state.db.pool())
    .await?;
    Ok(Json(rows.iter().map(activity_from_row).collect()))
}

async fn undo(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> Result<Json<McpActivity>> {
    caller.require(TokenScope::Write)?;
    let row = sqlx::query("SELECT * FROM mcp_activity WHERE id = $1 AND user_id = $2")
        .bind(&id)
        .bind(&caller.user_id)
        .fetch_optional(state.db.pool())
        .await?
        .ok_or_else(|| Error::not_found("activity"))?;
    if row.get::<Option<i64>, _>("undone_at").is_some() {
        return Err(Error::conflict("This was already undone."));
    }
    let undo: Undo = row
        .get::<Option<String>, _>("undo")
        .and_then(|u| serde_json::from_str(&u).ok())
        .ok_or_else(|| Error::bad_request("This can't be undone."))?;
    match undo {
        Undo::Records { space_id, records } => {
            crate::auth::require_space_write(&state, &caller, &space_id).await?;
            undo_records(&state, &space_id, caller.device_id.as_deref(), &records).await?;
        }
        Undo::AnnotationStatus {
            annotation_id,
            status,
            resolved_at,
            resolved_by,
        } => {
            crate::routes::annotations::restore_status(
                &state,
                &caller,
                &annotation_id,
                &status,
                resolved_at,
                resolved_by,
            )
            .await?;
        }
        Undo::AnnotationReply { reply_id } => {
            crate::routes::annotations::remove_reply(&state, &caller, &reply_id).await?;
        }
    }
    sqlx::query("UPDATE mcp_activity SET undone_at = $1 WHERE id = $2")
        .bind(now_ms())
        .bind(&id)
        .execute(state.db.pool())
        .await?;
    let row = sqlx::query("SELECT * FROM mcp_activity WHERE id = $1")
        .bind(&id)
        .fetch_one(state.db.pool())
        .await?;
    Ok(Json(activity_from_row(&row)))
}

/// Puts each record back to the version before the agent's write, or
/// deletes it when the agent created it.
async fn undo_records(
    state: &AppState,
    space_id: &str,
    device_id: Option<&str>,
    records: &[Written],
) -> Result<()> {
    let now = now_ms();
    let mut changes = Vec::with_capacity(records.len());
    // Children before parents, so a note's document goes before the note.
    for record in records.iter().rev() {
        let change = match record.previous_seq {
            Some(seq) => {
                let row = sqlx::query(
                    "SELECT payload, deleted FROM changes WHERE space_id = $1 AND record_id = $2 AND seq = $3",
                )
                .bind(space_id)
                .bind(&record.record_id)
                .bind(seq)
                .fetch_optional(state.db.pool())
                .await?
                .ok_or_else(|| {
                    Error::conflict("An earlier version was pruned; restore it from the note's history.")
                })?;
                SyncChange {
                    record_id: record.record_id.clone(),
                    table: Some(record.table.clone()),
                    row_id: Some(record.row_id.clone()),
                    deleted: row.get::<i64, _>("deleted") != 0,
                    payload: row.get("payload"),
                    edited_at: now,
                }
            }
            None => SyncChange {
                record_id: record.record_id.clone(),
                table: Some(record.table.clone()),
                row_id: Some(record.row_id.clone()),
                deleted: true,
                payload: String::new(),
                edited_at: now,
            },
        };
        changes.push(change);
    }
    crate::routes::sync::append(state, space_id, device_id, changes).await?;
    Ok(())
}
