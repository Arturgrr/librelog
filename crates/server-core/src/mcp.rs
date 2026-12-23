//! Remote MCP: OAuth for agents on other machines, approved in the app.
//!
//! An agent registers itself, opens `/oauth/authorize` in a browser and the
//! page shows a short code. The person types that code in the Librelog app,
//! sees who is asking and approves. The browser then returns to the agent
//! with an authorization code, which the agent trades (with PKCE) for a
//! token. Approving means choosing what the agent reads: spaces, then all
//! meetings or some folders and tags, annotations, and whether it may create
//! and edit notes. Every call is kept in the agent's history, and its writes
//! can be undone from the app.
//!
//! Paired devices on a private network (LAN or Tailscale) may also use their
//! own token, when the owner allows it in the server's settings.

use std::time::Duration;

use anlg_agent_access as access;
use anlg_server_protocol::{
    AnnotationStatus, ApproveMcp, Event, McpActivityKind, McpApproval, McpScope, TokenScope,
    enum_str, parse_enum,
};
use axum::extract::{Path, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Form, Json, Router};
use rmcp::handler::server::tool::ToolCallContext;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::*;
use rmcp::service::RequestContext;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{
    ErrorData as McpError, RoleServer, ServerHandler, prompt, prompt_handler, prompt_router, tool,
    tool_handler, tool_router,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::Row;

use crate::agents::Connection;
use crate::auth::{Caller, OAUTH_TOKEN_PREFIX, TokenKind};
use crate::events::Audience;
use crate::util::{
    b64, html_escape, human_code, new_id, new_secret, normalize_code, now_ms, sha256_hex,
};
use crate::{AppState, Error, Result};

const REQUEST_TTL_MS: i64 = 10 * 60 * 1000;
const ACCESS_TTL_SECS: i64 = 60 * 60;
/// A refresh token unused for this long stops working.
const REFRESH_IDLE_MS: i64 = 90 * 24 * 60 * 60 * 1000;

pub fn router(state: AppState) -> Router<AppState> {
    let factory_state = state.clone();
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        // Every request carries a bearer token, so DNS rebinding cannot borrow
        // a browser's ambient access; the server is reached by any host name.
        .disable_allowed_hosts();
    let service = StreamableHttpService::new(
        move || {
            Ok(LibrelogRemoteMcp {
                state: factory_state.clone(),
                tool_router: LibrelogRemoteMcp::tool_router(),
                prompt_router: LibrelogRemoteMcp::prompt_router(),
            })
        },
        std::sync::Arc::new(LocalSessionManager::default()),
        config,
    );
    let mcp = Router::new()
        .nest_service("/mcp", service)
        .layer(axum::middleware::from_fn_with_state(state, require_mcp));
    Router::new()
        .route(
            "/.well-known/oauth-protected-resource",
            get(protected_resource),
        )
        .route(
            "/.well-known/oauth-protected-resource/mcp",
            get(protected_resource),
        )
        .route(
            "/.well-known/oauth-authorization-server",
            get(authorization_server),
        )
        .route("/oauth/register", post(register))
        .route("/oauth/authorize", get(authorize))
        .route("/oauth/authorize/{id}/status", get(authorize_status))
        .route("/oauth/token", post(token))
        .route("/v1/mcp/approvals", get(approvals))
        .route("/v1/mcp/approvals/claim", post(claim))
        .route("/v1/mcp/approvals/{id}", post(decide))
        .merge(crate::agents::router())
        .merge(mcp)
}

/// The address agents reach this server at.
pub async fn base_url(state: &AppState, headers: &HeaderMap) -> String {
    if let Some(url) = state.config.api_url.as_deref() {
        return url.trim_end_matches('/').to_string();
    }
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("localhost");
    let proto = if state.config.trust_proxy {
        headers
            .get("x-forwarded-proto")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("https")
    } else if host.starts_with("localhost") || host.starts_with("127.") {
        "http"
    } else {
        "https"
    };
    format!("{proto}://{host}")
}

async fn protected_resource(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Json<serde_json::Value> {
    let base = base_url(&state, &headers).await;
    Json(json!({
        "resource": format!("{base}/mcp"),
        "authorization_servers": [base],
        "scopes_supported": ["read", "mcp"],
        "bearer_methods_supported": ["header"],
        "resource_name": "Librelog",
    }))
}

async fn authorization_server(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Json<serde_json::Value> {
    let base = base_url(&state, &headers).await;
    Json(json!({
        "issuer": base,
        "authorization_endpoint": format!("{base}/oauth/authorize"),
        "token_endpoint": format!("{base}/oauth/token"),
        "registration_endpoint": format!("{base}/oauth/register"),
        "response_types_supported": ["code"],
        "grant_types_supported": ["authorization_code", "refresh_token"],
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": ["none"],
        "scopes_supported": ["read", "mcp"],
    }))
}

/// OAuth's own error shape, for the endpoints agents call directly.
fn oauth_error(status: StatusCode, error: &str, description: &str) -> Response {
    (
        status,
        Json(json!({ "error": error, "error_description": description })),
    )
        .into_response()
}

fn redirect_allowed(uri: &str) -> bool {
    let Ok(url) = url::Url::parse(uri) else {
        return false;
    };
    match url.scheme() {
        "https" => url.host_str().is_some(),
        "http" => matches!(
            url.host_str(),
            Some("localhost" | "127.0.0.1" | "[::1]" | "::1")
        ),
        "javascript" | "data" | "file" | "vbscript" | "blob" => false,
        // Desktop agents such as editors return through their own scheme.
        _ => url.fragment().is_none(),
    }
}

#[derive(Deserialize)]
struct RegisterRequest {
    client_name: Option<String>,
    #[serde(default)]
    redirect_uris: Vec<String>,
}

async fn register(
    State(state): State<AppState>,
    parts: axum::http::request::Parts,
    Json(body): Json<RegisterRequest>,
) -> Response {
    let ip = crate::auth::client_ip(&state, &parts)
        .map(|ip| ip.to_string())
        .unwrap_or_default();
    if state
        .limiter
        .check(
            &format!("oauth-register:{ip}"),
            20,
            Duration::from_secs(3600),
        )
        .is_err()
    {
        return oauth_error(
            StatusCode::TOO_MANY_REQUESTS,
            "slow_down",
            "Too many registrations.",
        );
    }
    if body.redirect_uris.is_empty()
        || body.redirect_uris.len() > 10
        || !body.redirect_uris.iter().all(|uri| redirect_allowed(uri))
    {
        return oauth_error(
            StatusCode::BAD_REQUEST,
            "invalid_redirect_uri",
            "Give one to ten redirect URIs: https, a loopback http address or an app scheme.",
        );
    }
    let name: String = body
        .client_name
        .unwrap_or_else(|| "MCP client".into())
        .chars()
        .take(80)
        .collect();
    let id = new_id();
    let saved = sqlx::query(
        "INSERT INTO oauth_clients (id, name, redirect_uris, created_at) VALUES ($1, $2, $3, $4)",
    )
    .bind(&id)
    .bind(&name)
    .bind(serde_json::to_string(&body.redirect_uris).unwrap_or_default())
    .bind(now_ms())
    .execute(state.db.pool())
    .await;
    if let Err(error) = saved {
        return Error::from(error).into_response();
    }
    (
        StatusCode::CREATED,
        Json(json!({
            "client_id": id,
            "client_name": name,
            "redirect_uris": body.redirect_uris,
            "token_endpoint_auth_method": "none",
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
        })),
    )
        .into_response()
}

struct ClientRow {
    name: String,
    redirect_uris: Vec<String>,
}

async fn load_client(state: &AppState, id: &str) -> Result<Option<ClientRow>> {
    let row = sqlx::query(
        "SELECT name, redirect_uris FROM oauth_clients WHERE id = $1 AND revoked_at IS NULL",
    )
    .bind(id)
    .fetch_optional(state.db.pool())
    .await?;
    Ok(row.map(|row| ClientRow {
        name: row.get("name"),
        redirect_uris: serde_json::from_str(&row.get::<String, _>("redirect_uris"))
            .unwrap_or_default(),
    }))
}

/// MCP is read only: whatever scope is asked, a token reads and talks MCP.
fn granted_scopes() -> Vec<TokenScope> {
    vec![TokenScope::Read, TokenScope::Mcp]
}

fn scopes_json(scopes: &[TokenScope]) -> String {
    serde_json::to_string(scopes).unwrap_or_else(|_| "[]".into())
}

fn scope_words(scopes: &[TokenScope]) -> String {
    scopes.iter().map(enum_str).collect::<Vec<_>>().join(" ")
}

#[derive(Deserialize)]
struct AuthorizeQuery {
    response_type: Option<String>,
    client_id: Option<String>,
    redirect_uri: Option<String>,
    state: Option<String>,
    code_challenge: Option<String>,
    code_challenge_method: Option<String>,
}

fn page(title: &str, body: &str) -> Html<String> {
    Html(format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><meta name="referrer" content="no-referrer"><title>{title}</title>
<style>body{{font-family:Inter,system-ui,sans-serif;background:#fafafa;color:#171717;display:flex;min-height:100vh;align-items:center;justify-content:center;margin:0}}main{{background:#fff;border:1px solid #e5e5e5;border-radius:12px;padding:32px;max-width:420px;text-align:center}}h1{{font-size:18px;margin:0 0 8px}}p{{color:#525252;font-size:14px;line-height:1.5}}.code{{font:600 32px ui-monospace,monospace;letter-spacing:4px;margin:20px 0;color:#171717}}.muted{{color:#a3a3a3;font-size:12px}}</style></head><body><main>{body}</main></body></html>"#
    ))
}

fn error_page(message: &str) -> Response {
    (
        StatusCode::BAD_REQUEST,
        page(
            "Librelog",
            &format!(
                "<h1>This link does not work</h1><p>{}</p>",
                html_escape(message)
            ),
        ),
    )
        .into_response()
}

async fn authorize(
    State(state): State<AppState>,
    axum::extract::Query(query): axum::extract::Query<AuthorizeQuery>,
) -> Response {
    let Some(client_id) = query.client_id.as_deref() else {
        return error_page("The agent did not say who it is.");
    };
    let client = match load_client(&state, client_id).await {
        Ok(Some(client)) => client,
        Ok(None) => return error_page("This agent is not registered with the server."),
        Err(error) => return error.into_response(),
    };
    let redirect_uri = match query.redirect_uri.as_deref() {
        Some(uri) if client.redirect_uris.iter().any(|known| known == uri) => uri.to_string(),
        None if client.redirect_uris.len() == 1 => client.redirect_uris[0].clone(),
        _ => return error_page("The agent's return address does not match its registration."),
    };
    if query.response_type.as_deref() != Some("code")
        || query.code_challenge_method.as_deref() != Some("S256")
        || query.code_challenge.as_deref().is_none_or(|c| c.len() < 43)
    {
        return error_page("The agent must use the authorization code flow with PKCE (S256).");
    }
    let scopes = granted_scopes();
    let id = new_id();
    let user_code = human_code(8);
    let now = now_ms();
    let saved = sqlx::query(
        "INSERT INTO oauth_requests (id, client_id, redirect_uri, state, code_challenge, scopes,
           user_code, status, created_at, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, 'pending', $8, $9)",
    )
    .bind(&id)
    .bind(client_id)
    .bind(&redirect_uri)
    .bind(&query.state)
    .bind(query.code_challenge.as_deref().unwrap_or_default())
    .bind(scopes_json(&scopes))
    .bind(normalize_code(&user_code))
    .bind(now)
    .bind(now + REQUEST_TTL_MS)
    .execute(state.db.pool())
    .await;
    if let Err(error) = saved {
        return Error::from(error).into_response();
    }
    let body = format!(
        r#"<h1>Connect {name} to Librelog</h1>
<p>Open Librelog on your computer, go to Settings, Servers, MCP, and enter this code to approve read-only access to your notes.</p>
<div class="code">{code}</div>
<p id="status" class="muted">Waiting for approval. This code works for 10 minutes.</p>
<script>
const statusEl = document.getElementById("status");
async function poll() {{
  try {{
    const res = await fetch("/oauth/authorize/{id}/status", {{ cache: "no-store" }});
    const data = await res.json();
    if (data.redirect) {{ window.location.replace(data.redirect); return; }}
    if (data.status === "expired") {{ statusEl.textContent = "The code expired. Start again from the agent."; return; }}
    if (data.status === "issued") {{ statusEl.textContent = "Approved. You can close this page."; return; }}
  }} catch (e) {{}}
  setTimeout(poll, 2000);
}}
poll();
</script>"#,
        name = html_escape(&client.name),
        code = html_escape(&user_code),
        id = id,
    );
    let mut response = page("Connect to Librelog", &body).into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn with_query(uri: &str, pairs: &[(&str, &str)]) -> String {
    match url::Url::parse(uri) {
        Ok(mut url) => {
            {
                let mut query = url.query_pairs_mut();
                for (key, value) in pairs {
                    query.append_pair(key, value);
                }
            }
            url.to_string()
        }
        Err(_) => uri.to_string(),
    }
}

/// The browser page polls this; the code is issued once, on the first poll
/// after approval.
async fn authorize_status(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>> {
    let row = sqlx::query(
        "SELECT status, redirect_uri, state, expires_at FROM oauth_requests WHERE id = $1",
    )
    .bind(&id)
    .fetch_optional(state.db.pool())
    .await?
    .ok_or_else(|| Error::not_found("request"))?;
    let status: String = row.get("status");
    let redirect_uri: String = row.get("redirect_uri");
    let oauth_state: Option<String> = row.get("state");
    let expires_at: i64 = row.get("expires_at");
    let now = now_ms();
    let mut pairs: Vec<(&str, &str)> = Vec::new();
    if let Some(value) = oauth_state.as_deref() {
        pairs.push(("state", value));
    }
    match status.as_str() {
        "pending" if now > expires_at => Ok(Json(json!({ "status": "expired" }))),
        "pending" => Ok(Json(json!({ "status": "pending" }))),
        "approved" => {
            let code = new_secret("llc");
            let updated = sqlx::query(
                "UPDATE oauth_requests SET status = 'issued', code_hash = $1, expires_at = $2
                 WHERE id = $3 AND status = 'approved'",
            )
            .bind(sha256_hex(&code))
            .bind(now + REQUEST_TTL_MS)
            .bind(&id)
            .execute(state.db.pool())
            .await?;
            if updated.rows_affected() == 0 {
                return Ok(Json(json!({ "status": "issued" })));
            }
            pairs.insert(0, ("code", &code));
            Ok(Json(json!({
                "status": "approved",
                "redirect": with_query(&redirect_uri, &pairs),
            })))
        }
        "denied" => {
            sqlx::query("UPDATE oauth_requests SET status = 'closed' WHERE id = $1")
                .bind(&id)
                .execute(state.db.pool())
                .await?;
            pairs.insert(0, ("error", "access_denied"));
            Ok(Json(json!({
                "status": "denied",
                "redirect": with_query(&redirect_uri, &pairs),
            })))
        }
        _ => Ok(Json(json!({ "status": "issued" }))),
    }
}

#[derive(Deserialize)]
struct TokenRequest {
    grant_type: String,
    code: Option<String>,
    redirect_uri: Option<String>,
    client_id: Option<String>,
    code_verifier: Option<String>,
    refresh_token: Option<String>,
}

#[derive(Serialize)]
struct TokenResponse {
    access_token: String,
    token_type: &'static str,
    expires_in: i64,
    refresh_token: String,
    scope: String,
}

pub fn pkce_challenge(verifier: &str) -> String {
    use sha2::Digest;
    b64(&sha2::Sha256::digest(verifier.as_bytes()))
}

async fn token(State(state): State<AppState>, Form(body): Form<TokenRequest>) -> Response {
    let result = match body.grant_type.as_str() {
        "authorization_code" => exchange_code(&state, body).await,
        "refresh_token" => refresh(&state, body).await,
        _ => Err(oauth_error(
            StatusCode::BAD_REQUEST,
            "unsupported_grant_type",
            "Use authorization_code or refresh_token.",
        )),
    };
    match result {
        Ok(tokens) => {
            let mut response = Json(tokens).into_response();
            response
                .headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            response
        }
        Err(response) => response,
    }
}

fn invalid_grant(description: &str) -> Response {
    oauth_error(StatusCode::BAD_REQUEST, "invalid_grant", description)
}

async fn exchange_code(
    state: &AppState,
    body: TokenRequest,
) -> std::result::Result<TokenResponse, Response> {
    let (Some(code), Some(verifier), Some(client_id)) = (
        body.code.as_deref(),
        body.code_verifier.as_deref(),
        body.client_id.as_deref(),
    ) else {
        return Err(oauth_error(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "code, code_verifier and client_id are required.",
        ));
    };
    // Mark the code used first, so a replay never gets a second token.
    let row = sqlx::query(
        "UPDATE oauth_requests SET status = 'used'
         WHERE code_hash = $1 AND status = 'issued' AND expires_at > $2
         RETURNING client_id, redirect_uri, code_challenge, user_id, granted_scopes, scope",
    )
    .bind(sha256_hex(code))
    .bind(now_ms())
    .fetch_optional(state.db.pool())
    .await
    .map_err(|e| Error::from(e).into_response())?
    .ok_or_else(|| invalid_grant("The code is wrong, used or expired."))?;
    let stored_client: String = row.get("client_id");
    let redirect_uri: String = row.get("redirect_uri");
    let challenge: String = row.get("code_challenge");
    if stored_client != client_id
        || body
            .redirect_uri
            .as_deref()
            .is_some_and(|uri| uri != redirect_uri)
        || !crate::util::constant_eq(pkce_challenge(verifier).as_bytes(), challenge.as_bytes())
    {
        return Err(invalid_grant("The code does not belong to this request."));
    }
    let user_id: String = row.get("user_id");
    let scopes: Vec<TokenScope> =
        serde_json::from_str(&row.get::<String, _>("granted_scopes")).unwrap_or_default();
    let client = load_client(state, client_id)
        .await
        .map_err(IntoResponse::into_response)?
        .ok_or_else(|| invalid_grant("The agent was removed."))?;
    if let Some(scope) = row
        .get::<Option<String>, _>("scope")
        .and_then(|s| serde_json::from_str::<anlg_server_protocol::McpScope>(&s).ok())
    {
        crate::agents::grant(state, &user_id, client_id, &scope)
            .await
            .map_err(IntoResponse::into_response)?;
    }
    let access = new_secret(OAUTH_TOKEN_PREFIX);
    let refresh_token = new_secret("llr");
    let now = now_ms();
    sqlx::query(
        "INSERT INTO api_tokens (id, user_id, name, token_hash, scopes, client_id, refresh_hash,
           created_at, last_used_at, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $8, $9)",
    )
    .bind(new_id())
    .bind(&user_id)
    .bind(&client.name)
    .bind(sha256_hex(&access))
    .bind(scopes_json(&scopes))
    .bind(client_id)
    .bind(sha256_hex(&refresh_token))
    .bind(now)
    .bind(now + ACCESS_TTL_SECS * 1000)
    .execute(state.db.pool())
    .await
    .map_err(|e| Error::from(e).into_response())?;
    state.events.send(
        Audience::User(user_id),
        Event::McpApproval { approval: None },
    );
    Ok(TokenResponse {
        access_token: access,
        token_type: "Bearer",
        expires_in: ACCESS_TTL_SECS,
        refresh_token,
        scope: scope_words(&scopes),
    })
}

async fn refresh(
    state: &AppState,
    body: TokenRequest,
) -> std::result::Result<TokenResponse, Response> {
    let Some(refresh_token) = body.refresh_token.as_deref() else {
        return Err(oauth_error(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "refresh_token is required.",
        ));
    };
    let access = new_secret(OAUTH_TOKEN_PREFIX);
    let next_refresh = new_secret("llr");
    let now = now_ms();
    // Rotation: the old refresh token stops working the moment it is used.
    let row = sqlx::query(
        "UPDATE api_tokens SET token_hash = $1, refresh_hash = $2, expires_at = $3
         WHERE refresh_hash = $4 AND revoked_at IS NULL AND client_id IS NOT NULL
           AND last_used_at > $5
           AND ($6 IS NULL OR client_id = $6)
         RETURNING scopes",
    )
    .bind(sha256_hex(&access))
    .bind(sha256_hex(&next_refresh))
    .bind(now + ACCESS_TTL_SECS * 1000)
    .bind(sha256_hex(refresh_token))
    .bind(now - REFRESH_IDLE_MS)
    .bind(body.client_id.as_deref())
    .fetch_optional(state.db.pool())
    .await
    .map_err(|e| Error::from(e).into_response())?
    .ok_or_else(|| invalid_grant("The refresh token is wrong, used or revoked."))?;
    let scopes: Vec<TokenScope> =
        serde_json::from_str(&row.get::<String, _>("scopes")).unwrap_or_default();
    Ok(TokenResponse {
        access_token: access,
        token_type: "Bearer",
        expires_in: ACCESS_TTL_SECS,
        refresh_token: next_refresh,
        scope: scope_words(&scopes),
    })
}

fn approval_from_row(row: &sqlx::any::AnyRow) -> McpApproval {
    McpApproval {
        id: row.get("id"),
        client_id: row.get("client_id"),
        client_name: row.get("client_name"),
        requested_scopes: serde_json::from_str(&row.get::<String, _>("scopes")).unwrap_or_default(),
        user_code: row.get("user_code"),
        created_at: row.get("created_at"),
        expires_at: row.get("expires_at"),
    }
}

const APPROVAL_SELECT: &str = "SELECT r.id, r.client_id, c.name AS client_name, r.scopes,
    r.user_code, r.created_at, r.expires_at
    FROM oauth_requests r JOIN oauth_clients c ON c.id = r.client_id";

/// Requests the caller claimed and has not answered yet.
async fn approvals(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<Vec<McpApproval>>> {
    require_device(&caller)?;
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
        "{APPROVAL_SELECT} WHERE r.user_id = $1 AND r.status = 'pending' AND r.expires_at > $2
         ORDER BY r.created_at DESC"
    )))
    .bind(&caller.user_id)
    .bind(now_ms())
    .fetch_all(state.db.pool())
    .await?;
    Ok(Json(rows.iter().map(approval_from_row).collect()))
}

/// Approving an agent is done in the app, on a paired device.
fn require_device(caller: &Caller) -> Result<()> {
    if caller.kind == TokenKind::Device {
        Ok(())
    } else {
        Err(Error::forbidden("Approve agents from the Librelog app."))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClaimBody {
    user_code: String,
}

async fn claim(
    State(state): State<AppState>,
    caller: Caller,
    Json(body): Json<ClaimBody>,
) -> Result<Json<McpApproval>> {
    require_device(&caller)?;
    state.limiter.check(
        &format!("mcp-claim:{}", caller.user_id),
        10,
        Duration::from_secs(60),
    )?;
    let code = normalize_code(&body.user_code);
    let row = sqlx::query(
        "UPDATE oauth_requests SET user_id = $1
         WHERE user_code = $2 AND status = 'pending' AND expires_at > $3
           AND (user_id IS NULL OR user_id = $1)
         RETURNING id",
    )
    .bind(&caller.user_id)
    .bind(&code)
    .bind(now_ms())
    .fetch_optional(state.db.pool())
    .await?
    .ok_or_else(|| Error::not_found("code"))?;
    let id: String = row.get("id");
    let row = sqlx::query(sqlx::AssertSqlSafe(format!(
        "{APPROVAL_SELECT} WHERE r.id = $1"
    )))
    .bind(&id)
    .fetch_one(state.db.pool())
    .await?;
    let approval = approval_from_row(&row);
    state.events.send(
        Audience::User(caller.user_id.clone()),
        Event::McpApproval {
            approval: Some(approval.clone()),
        },
    );
    Ok(Json(approval))
}

async fn decide(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
    Json(body): Json<ApproveMcp>,
) -> Result<StatusCode> {
    require_device(&caller)?;
    let row = sqlx::query(
        "SELECT scopes FROM oauth_requests
         WHERE id = $1 AND user_id = $2 AND status = 'pending' AND expires_at > $3",
    )
    .bind(&id)
    .bind(&caller.user_id)
    .bind(now_ms())
    .fetch_optional(state.db.pool())
    .await?
    .ok_or_else(|| Error::not_found("request"))?;
    let requested: Vec<TokenScope> =
        serde_json::from_str(&row.get::<String, _>("scopes")).unwrap_or_default();
    if body.approve {
        let scope = body.scope.as_ref().ok_or_else(|| {
            Error::bad_request("Choose what this agent may read before approving it.")
        })?;
        crate::agents::validate_scope(scope)?;
        for space in &scope.space_ids {
            crate::auth::space_role(&state, &caller, space).await?;
        }
        let mut granted: Vec<TokenScope> = if body.scopes.is_empty() {
            requested.clone()
        } else {
            requested
                .iter()
                .copied()
                .filter(|scope| body.scopes.contains(scope))
                .collect()
        };
        if !granted.contains(&TokenScope::Mcp) {
            granted.push(TokenScope::Mcp);
        }
        sqlx::query(
            "UPDATE oauth_requests SET status = 'approved', granted_scopes = $1, scope = $2 WHERE id = $3",
        )
        .bind(scopes_json(&granted))
        .bind(serde_json::to_string(scope)?)
        .bind(&id)
        .execute(state.db.pool())
        .await?;
    } else {
        sqlx::query("UPDATE oauth_requests SET status = 'denied' WHERE id = $1")
            .bind(&id)
            .execute(state.db.pool())
            .await?;
    }
    state.events.send(
        Audience::User(caller.user_id.clone()),
        Event::McpApproval { approval: None },
    );
    Ok(StatusCode::NO_CONTENT)
}

/// Lets an OAuth token with the MCP scope in, a personal token made for
/// MCP, or a paired device on a private network when the owner allows it.
async fn require_mcp(State(state): State<AppState>, mut request: Request, next: Next) -> Response {
    let (mut parts, body) = request.into_parts();
    let token = parts
        .headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| {
            v.strip_prefix("Bearer ")
                .or_else(|| v.strip_prefix("bearer "))
        })
        .map(|v| v.trim().to_string());
    let caller = match token {
        Some(token) => match crate::auth::resolve(&state, &token).await {
            Ok(caller) => caller,
            Err(error) => return error.into_response(),
        },
        None => None,
    };
    let allowed = match &caller {
        Some(caller) if caller.has(TokenScope::Mcp) => match caller.kind {
            TokenKind::OAuth { .. } | TokenKind::Personal => true,
            TokenKind::Device => {
                let private =
                    crate::auth::client_ip(&state, &parts).is_some_and(crate::auth::is_private);
                private
                    && state
                        .settings()
                        .await
                        .map(|s| s.mcp_private_network)
                        .unwrap_or(false)
            }
        },
        _ => false,
    };
    let caller = caller.filter(|_| allowed);
    let connection = match &caller {
        Some(caller) => match crate::agents::connection(&state, caller).await {
            Ok((_, false)) => {
                return (
                    StatusCode::FORBIDDEN,
                    Json(json!({ "error": "access_denied", "error_description": "This agent is turned off in the Librelog app." })),
                )
                    .into_response();
            }
            Ok((connection, true)) => Some(connection),
            Err(error) => return error.into_response(),
        },
        None => None,
    };
    if let Some(caller) = &caller
        && let Err(error) = state
            .policy
            .check_access(&state, &caller.user_id, false)
            .await
    {
        return error.into_response();
    }
    let (Some(caller), Some(connection)) = (caller, connection) else {
        let base = base_url(&state, &parts.headers).await;
        let mut response = (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "invalid_token", "error_description": "Connect this agent from the Librelog app." })),
        )
            .into_response();
        if let Ok(value) = HeaderValue::from_str(&format!(
            r#"Bearer resource_metadata="{base}/.well-known/oauth-protected-resource""#
        )) {
            response
                .headers_mut()
                .insert(header::WWW_AUTHENTICATE, value);
        }
        return response;
    };
    parts.extensions.insert(caller);
    parts.extensions.insert(connection);
    request = Request::from_parts(parts, body);
    next.run(request).await
}

#[derive(Clone)]
struct LibrelogRemoteMcp {
    state: AppState,
    #[allow(dead_code)]
    tool_router: rmcp::handler::server::router::tool::ToolRouter<Self>,
    #[allow(dead_code)]
    prompt_router: rmcp::handler::server::router::prompt::PromptRouter<Self>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct SpaceInput<T> {
    #[schemars(
        description = "Space id from list_spaces; defaults to the first space this connection reads"
    )]
    space_id: Option<String>,
    #[serde(flatten)]
    input: T,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct EmptyInput {}

#[derive(Debug, Serialize, schemars::JsonSchema)]
struct SpaceSummary {
    id: String,
    name: String,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
struct ScopeSummary {
    all_meetings: bool,
    folders: Vec<String>,
    tags: Vec<String>,
    annotations: bool,
    write_notes: bool,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
struct SpaceList {
    spaces: Vec<SpaceSummary>,
    /// What this connection was allowed to read when the person connected it.
    scope: ScopeSummary,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct ListJobsInput {
    #[schemars(description = "Maximum results; defaults to 20 and is capped at 100")]
    limit: Option<u32>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
struct JobSummary {
    id: String,
    kind: String,
    status: String,
    created_at: i64,
    finished_at: Option<i64>,
    error: Option<String>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
struct JobList {
    jobs: Vec<JobSummary>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct GetJobInput {
    #[schemars(description = "Job id from list_jobs")]
    job_id: String,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
struct JobTranscript {
    job_id: String,
    #[schemars(with = "serde_json::Value")]
    transcript: serde_json::Value,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct ListAnnotationsInput {
    #[schemars(description = "open (default), resolved or all")]
    status: Option<String>,
    #[schemars(description = "Maximum results; defaults to 20 and is capped at 100")]
    limit: Option<u32>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
struct AnnotationSummary {
    id: String,
    space_id: String,
    created_at: i64,
    duration_ms: i64,
    app: Option<String>,
    window_title: Option<String>,
    /// What the person said while annotating.
    narration: String,
    status: String,
    replies: usize,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
struct AnnotationList {
    annotations: Vec<AnnotationSummary>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct AnnotationIdInput {
    #[schemars(description = "Annotation id from list_annotations")]
    annotation_id: String,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
struct AnnotationFileLink {
    /// The path inside the annotation, such as frames/03.png or recording.mp4.
    name: String,
    mime: String,
    size_bytes: i64,
    /// A download link valid for one hour, for videos and audio.
    url: Option<String>,
}

/// What an annotation's manifest (version 2 on) says beyond its summary.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct AnnotationExtras {
    gestures: Vec<ManifestGesture>,
    gaps: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct ManifestGesture {
    kind: String,
    t0: u64,
    t1: u64,
    at: [f32; 2],
    label: Option<String>,
    role: Option<String>,
    said: Option<String>,
    #[serde(default)]
    description: String,
    frame: Option<String>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
struct AnnotationGesture {
    /// click, point (shown without drawing) or rest (the pointer stayed there).
    kind: String,
    start_ms: u64,
    end_ms: u64,
    /// Where on the screen, from 0 to 1.
    x: f32,
    y: f32,
    /// The name of what was clicked or pointed at.
    label: Option<String>,
    role: Option<String>,
    /// The words said with it.
    said: Option<String>,
    description: String,
    /// The key frame that shows it, for get_annotation_frame.
    key_frame: Option<String>,
}

impl From<ManifestGesture> for AnnotationGesture {
    fn from(gesture: ManifestGesture) -> Self {
        Self {
            kind: gesture.kind,
            start_ms: gesture.t0,
            end_ms: gesture.t1,
            x: gesture.at[0],
            y: gesture.at[1],
            label: gesture.label,
            role: gesture.role,
            said: gesture.said,
            description: gesture.description,
            key_frame: gesture.frame,
        }
    }
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
struct AnnotationDetail {
    id: String,
    space_id: String,
    created_at: i64,
    duration_ms: i64,
    app: Option<String>,
    window_title: Option<String>,
    narration: String,
    /// What was said and marked on each numbered key frame.
    summary: String,
    status: String,
    resolved_by: Option<String>,
    files: Vec<AnnotationFileLink>,
    /// Clicks, pointing and rests, in time order.
    gestures: Vec<AnnotationGesture>,
    /// What was not recorded, so its absence isn't read as nothing having
    /// happened.
    not_captured: Vec<String>,
    #[schemars(with = "Vec<serde_json::Value>")]
    replies: Vec<anlg_server_protocol::AnnotationReply>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct AnnotationFrameInput {
    #[schemars(description = "Annotation id from list_annotations")]
    annotation_id: String,
    #[schemars(description = "The frame's name from get_annotation, such as frames/03.png")]
    name: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct ResolveAnnotationInput {
    #[schemars(description = "Annotation id from list_annotations")]
    annotation_id: String,
    #[schemars(description = "true (default) marks it resolved; false opens it again")]
    resolved: Option<bool>,
    #[schemars(description = "Optional reply saying what was done")]
    comment: Option<String>,
    #[schemars(description = "Optional link for the reply, such as the pull request")]
    link: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct ReplyInput {
    #[schemars(description = "Annotation id from list_annotations")]
    annotation_id: String,
    #[schemars(description = "The reply, in Markdown: what you found or did")]
    body: String,
    #[schemars(description = "Optional link, such as a pull request or issue")]
    link: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct CompleteNextStepInput {
    #[schemars(description = "Next step id from list_next_steps")]
    next_step_id: String,
    #[schemars(description = "true (default) marks it done; false opens it again")]
    done: Option<bool>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct CreateNoteInput {
    #[schemars(description = "The note's title")]
    title: String,
    #[schemars(description = "The note's text in Markdown")]
    markdown: Option<String>,
    #[schemars(description = "Folder path for the note, inside this connection's folders")]
    folder_path: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct AppendInput {
    #[schemars(description = "Meeting or note id")]
    meeting_id: String,
    #[schemars(description = "Markdown added to the end of the note")]
    markdown: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct RenameNoteInput {
    #[schemars(description = "Meeting or note id")]
    meeting_id: String,
    #[schemars(description = "The new title")]
    title: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct MoveNoteInput {
    #[schemars(description = "Meeting or note id")]
    meeting_id: String,
    #[schemars(description = "The folder it goes to; empty takes it out of its folder")]
    folder_path: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct WhatsNewInput {
    #[schemars(
        description = "ISO 8601 time; defaults to this connection's last whats_new call, or seven days ago"
    )]
    since: Option<String>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
struct SpaceNews {
    space_id: String,
    space_name: String,
    #[schemars(with = "Vec<serde_json::Value>")]
    meetings: Vec<access::MeetingListItem>,
    annotations: Vec<AnnotationSummary>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
struct WhatsNew {
    since: String,
    checked_at: String,
    spaces: Vec<SpaceNews>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
struct WriteResult {
    #[schemars(with = "serde_json::Value")]
    result: serde_json::Value,
    /// The person can undo this from the agent's history in the Librelog app.
    undoable: bool,
}

const MAX_FRAME_BYTES: i64 = 4 * 1024 * 1024;
const FILE_LINK_TTL_MS: i64 = 60 * 60 * 1000;

fn structured(value: &impl Serialize) -> std::result::Result<CallToolResult, McpError> {
    serde_json::to_value(value)
        .map(CallToolResult::structured)
        .map_err(internal_error)
}

fn internal_error(error: impl std::fmt::Display) -> McpError {
    McpError::internal_error(error.to_string(), None)
}

fn api_error(error: Error) -> McpError {
    if error.status.is_client_error() {
        McpError::invalid_params(error.message, None)
    } else {
        internal_error(error)
    }
}

fn caller_of(parts: &http::request::Parts) -> std::result::Result<Caller, McpError> {
    parts
        .extensions
        .get::<Caller>()
        .cloned()
        .ok_or_else(|| McpError::invalid_request("not signed in", None))
}

fn connection_of(parts: &http::request::Parts) -> std::result::Result<Connection, McpError> {
    parts
        .extensions
        .get::<Connection>()
        .cloned()
        .ok_or_else(|| McpError::invalid_request("not connected", None))
}

fn command_error(error: access::Error) -> McpError {
    match error {
        access::Error::NotFound(what) => {
            McpError::invalid_params(format!("{what} not found"), None)
        }
        access::Error::Invalid(reason) | access::Error::Conflict(reason) => {
            McpError::invalid_params(reason, None)
        }
        other => internal_error(other),
    }
}

fn annotation_summary(a: &anlg_server_protocol::AnnotationInfo) -> AnnotationSummary {
    AnnotationSummary {
        id: a.id.clone(),
        space_id: a.space_id.clone(),
        created_at: a.created_at,
        duration_ms: a.duration_ms,
        app: a.app.clone(),
        window_title: a.window_title.clone(),
        narration: a.narration.chars().take(500).collect(),
        status: enum_str(&a.status),
        replies: a.replies.len(),
    }
}

/// What a tool works on: the connection, its caller and one space.
struct Ctx {
    caller: Caller,
    connection: Connection,
    space_id: String,
}

impl LibrelogRemoteMcp {
    /// The plain spaces the connection reads: those its scope names that the
    /// person can still read.
    async fn spaces(
        &self,
        parts: &http::request::Parts,
    ) -> std::result::Result<(Caller, Connection, Vec<(String, String)>), McpError> {
        let caller = caller_of(parts)?;
        let connection = connection_of(parts)?;
        if connection.scope.is_none() {
            return Err(McpError::invalid_request(
                "This agent has no access yet: in the Librelog app, open the server's agents and choose what it may read.",
                None,
            ));
        }
        let spaces = crate::replica::readable_spaces(&self.state, &caller.user_id)
            .await
            .map_err(api_error)?
            .into_iter()
            .filter(|(id, _)| connection.spaces().contains(id))
            .collect();
        Ok((caller, connection, spaces))
    }

    async fn ctx(
        &self,
        parts: &http::request::Parts,
        space_id: Option<String>,
    ) -> std::result::Result<Ctx, McpError> {
        let (caller, connection, spaces) = self.spaces(parts).await?;
        let space_id = match space_id {
            Some(id) if spaces.iter().any(|(s, _)| *s == id) => id,
            Some(_) => {
                return Err(McpError::invalid_params(
                    "space not found, or this connection does not read it",
                    None,
                ));
            }
            None => spaces.first().map(|(s, _)| s.clone()).ok_or_else(|| {
                McpError::invalid_params(
                    "this connection reads no space the server can read; encrypted spaces are searched in the app",
                    None,
                )
            })?,
        };
        Ok(Ctx {
            caller,
            connection,
            space_id,
        })
    }

    async fn replica(
        &self,
        ctx: &Ctx,
    ) -> std::result::Result<std::sync::Arc<crate::replica::Replica>, McpError> {
        self.state
            .replicas
            .get(&ctx.space_id)
            .await
            .map_err(api_error)
    }

    async fn read(&self, ctx: &Ctx, tool: &str, target: Option<&str>, summary: String) {
        crate::agents::log(
            &self.state,
            &ctx.connection,
            crate::agents::Entry {
                tool,
                kind: McpActivityKind::Read,
                space_id: Some(&ctx.space_id),
                target,
                summary,
                undo: None,
            },
        )
        .await;
    }

    async fn wrote(
        &self,
        ctx: &Ctx,
        tool: &str,
        target: Option<&str>,
        summary: String,
        undo: Option<crate::agents::Undo>,
    ) {
        crate::agents::log(
            &self.state,
            &ctx.connection,
            crate::agents::Entry {
                tool,
                kind: McpActivityKind::Write,
                space_id: Some(&ctx.space_id),
                target,
                summary,
                undo,
            },
        )
        .await;
    }

    async fn annotation(
        &self,
        parts: &http::request::Parts,
        id: &str,
    ) -> std::result::Result<(Ctx, anlg_server_protocol::AnnotationInfo), McpError> {
        let (_, connection, _) = self.spaces(parts).await?;
        if !connection.reads_annotations() {
            return Err(McpError::invalid_params(
                "this connection does not read annotations; the person can allow it in the Librelog app",
                None,
            ));
        }
        let annotation = crate::routes::annotations::load(&self.state, id)
            .await
            .map_err(|_| McpError::invalid_params("annotation not found", None))?;
        let ctx = self
            .ctx(parts, Some(annotation.space_id.clone()))
            .await
            .map_err(|_| McpError::invalid_params("annotation not found", None))?;
        Ok((ctx, annotation))
    }

    fn require_writes(ctx: &Ctx) -> std::result::Result<(), McpError> {
        if ctx.connection.writes_notes() {
            Ok(())
        } else {
            Err(McpError::invalid_params(
                "this connection reads only; the person can let it create and edit notes in the Librelog app",
                None,
            ))
        }
    }

    /// Runs a note write on the space and records it for the history and undo.
    async fn write_notes<T: Serialize>(
        &self,
        ctx: &Ctx,
        tool: &str,
        target: Option<&str>,
        summary: String,
        write: impl AsyncFnOnce(&sqlx::SqlitePool) -> access::Result<T>,
    ) -> std::result::Result<CallToolResult, McpError> {
        Self::require_writes(ctx)?;
        if let Err(error) = self
            .state
            .policy
            .check_access(&self.state, &ctx.caller.user_id, true)
            .await
        {
            return Err(api_error(error));
        }
        let (value, written) = self
            .state
            .replicas
            .write(&self.state, &ctx.space_id, write)
            .await
            .map_err(api_error)?
            .map_err(command_error)?;
        let undoable = !written.is_empty();
        self.wrote(
            ctx,
            tool,
            target,
            summary,
            undoable.then(|| crate::agents::Undo::Records {
                space_id: ctx.space_id.clone(),
                records: written,
            }),
        )
        .await;
        structured(&WriteResult {
            result: serde_json::to_value(value).map_err(internal_error)?,
            undoable,
        })
    }
}

type Http = rmcp::handler::server::common::Extension<http::request::Parts>;

#[tool_router]
impl LibrelogRemoteMcp {
    #[tool(
        title = "List spaces",
        description = "List the Librelog spaces this connection reads, and what the person allowed it: all meetings or only some folders and tags, annotations, and writing notes. Pass an id as space_id to the other tools; without one they use the first space.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<SpaceList>(),
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn list_spaces(
        &self,
        rmcp::handler::server::common::Extension(parts): Http,
        Parameters(_): Parameters<EmptyInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let (_, connection, spaces) = self.spaces(&parts).await?;
        let scope = connection.scope.clone().unwrap_or(McpScope {
            space_ids: vec![],
            all_meetings: false,
            folders: vec![],
            tags: vec![],
            annotations: false,
            write_notes: false,
        });
        structured(&SpaceList {
            spaces: spaces
                .into_iter()
                .map(|(id, name)| SpaceSummary { id, name })
                .collect(),
            scope: ScopeSummary {
                all_meetings: scope.all_meetings,
                folders: scope.folders,
                tags: scope.tags,
                annotations: scope.annotations,
                write_notes: scope.write_notes,
            },
        })
    }

    #[tool(
        title = "List meetings",
        description = "List recent meetings of a space that this connection reads, with pagination metadata. Use query to narrow by title or meeting id and folder_path to scope to a folder and its subfolders, then pass next_offset as offset to continue.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::MeetingPage>(),
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn list_meetings(
        &self,
        rmcp::handler::server::common::Extension(parts): Http,
        Parameters(input): Parameters<SpaceInput<access::ListMeetingsInput>>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let ctx = self.ctx(&parts, input.space_id).await?;
        let replica = self.replica(&ctx).await?;
        let mut page = access::list_meetings(replica.pool(), input.input)
            .await
            .map_err(command_error)?;
        ctx.connection
            .meetings()
            .retain(replica.pool(), &mut page.meetings, |m| &m.id)
            .await
            .map_err(command_error)?;
        page.pagination.returned = page.meetings.len();
        self.read(
            &ctx,
            "list_meetings",
            None,
            format!("Listed {} meetings", page.meetings.len()),
        )
        .await;
        structured(&page)
    }

    #[tool(
        title = "Search meetings",
        description = "Find meetings of a space by words in their title, notes, summaries or transcript (every word must appear), by a participant or speaker (person), and by date (from and to, YYYY-MM-DD in UTC). Each result says where it matched. Pass next_offset as offset to continue.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::MeetingSearchPage>(),
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn search_meetings(
        &self,
        rmcp::handler::server::common::Extension(parts): Http,
        Parameters(input): Parameters<SpaceInput<access::SearchMeetingsInput>>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let ctx = self.ctx(&parts, input.space_id).await?;
        let replica = self.replica(&ctx).await?;
        let mut page = access::search_meetings(replica.pool(), input.input)
            .await
            .map_err(command_error)?;
        ctx.connection
            .meetings()
            .retain(replica.pool(), &mut page.meetings, |m| &m.meeting.id)
            .await
            .map_err(command_error)?;
        page.pagination.returned = page.meetings.len();
        self.read(
            &ctx,
            "search_meetings",
            None,
            format!("Searched meetings, {} found", page.meetings.len()),
        )
        .await;
        structured(&page)
    }

    #[tool(
        title = "Search meetings by meaning",
        description = "Find meetings of a space by meaning rather than exact words, in any language, best first, with their closest passages. Narrow with from, to and folder_path. Use search_meetings for exact words, people or dates alone.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::SemanticSearchPage>(),
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn semantic_search(
        &self,
        rmcp::handler::server::common::Extension(parts): Http,
        Parameters(input): Parameters<SpaceInput<access::SemanticSearchInput>>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let ctx = self.ctx(&parts, input.space_id).await?;
        let replica = self.replica(&ctx).await?;
        let mut page = crate::routes::jobs::semantic(&self.state, &ctx.space_id, input.input)
            .await
            .map_err(api_error)?;
        ctx.connection
            .meetings()
            .retain(replica.pool(), &mut page.meetings, |m| &m.meeting.id)
            .await
            .map_err(command_error)?;
        self.read(
            &ctx,
            "semantic_search",
            None,
            format!("Searched by meaning, {} found", page.meetings.len()),
        )
        .await;
        structured(&page)
    }

    #[tool(
        title = "List folders",
        description = "List the meeting folders of a space that this connection reads, with pagination metadata. Pass a returned path as folder_path.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::FolderPage>(),
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn list_folders(
        &self,
        rmcp::handler::server::common::Extension(parts): Http,
        Parameters(input): Parameters<SpaceInput<access::ListFoldersInput>>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let ctx = self.ctx(&parts, input.space_id).await?;
        let replica = self.replica(&ctx).await?;
        let mut page = access::list_folders(replica.pool(), input.input)
            .await
            .map_err(command_error)?;
        let scope = ctx.connection.meetings();
        if scope.tags.is_empty() {
            page.folders.retain(|f| scope.shows_folder(&f.path));
            page.pagination.returned = page.folders.len();
        }
        self.read(
            &ctx,
            "list_folders",
            None,
            format!("Listed {} folders", page.folders.len()),
        )
        .await;
        structured(&page)
    }

    #[tool(
        title = "Get meeting",
        description = "Get one meeting with its note, summaries, participants, next steps (action items), chapters and highlights. Use get_meeting_transcript for transcript words.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::LocalMeeting>(),
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn get_meeting(
        &self,
        rmcp::handler::server::common::Extension(parts): Http,
        Parameters(input): Parameters<SpaceInput<access::GetMeetingInput>>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let ctx = self.ctx(&parts, input.space_id).await?;
        let replica = self.replica(&ctx).await?;
        ctx.connection
            .meetings()
            .require_meeting(replica.pool(), &input.input.meeting_id)
            .await
            .map_err(command_error)?;
        let meeting = access::get_meeting(replica.pool(), input.input)
            .await
            .map_err(command_error)?;
        self.read(
            &ctx,
            "get_meeting",
            Some(&meeting.id.clone()),
            format!("Read {}", meeting.title),
        )
        .await;
        structured(
            &access::local_meeting(replica.pool(), meeting)
                .await
                .map_err(command_error)?,
        )
    }

    #[tool(
        title = "Get meeting transcript",
        description = "Get a bounded page of transcript words and readable text for a meeting. Pass pagination.next_offset as offset to continue.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::TranscriptPage>(),
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn get_meeting_transcript(
        &self,
        rmcp::handler::server::common::Extension(parts): Http,
        Parameters(input): Parameters<SpaceInput<access::GetMeetingTranscriptInput>>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let ctx = self.ctx(&parts, input.space_id).await?;
        let replica = self.replica(&ctx).await?;
        let id = input.input.meeting_id.clone();
        ctx.connection
            .meetings()
            .require_meeting(replica.pool(), &id)
            .await
            .map_err(command_error)?;
        let page = access::get_meeting_transcript(replica.pool(), input.input)
            .await
            .map_err(command_error)?;
        self.read(
            &ctx,
            "get_meeting_transcript",
            Some(&id),
            "Read a transcript page".into(),
        )
        .await;
        structured(&page)
    }

    #[tool(
        title = "Export meeting",
        description = "Get a complete meeting export with notes, summaries, participants, next steps and transcripts.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::MeetingExport>(),
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn export_meeting(
        &self,
        rmcp::handler::server::common::Extension(parts): Http,
        Parameters(input): Parameters<SpaceInput<access::GetMeetingInput>>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let ctx = self.ctx(&parts, input.space_id).await?;
        let replica = self.replica(&ctx).await?;
        let id = input.input.meeting_id;
        ctx.connection
            .meetings()
            .require_meeting(replica.pool(), &id)
            .await
            .map_err(command_error)?;
        let export = access::get_meeting_export(replica.pool(), id.clone())
            .await
            .map_err(command_error)?;
        self.read(
            &ctx,
            "export_meeting",
            Some(&id),
            "Exported a meeting".into(),
        )
        .await;
        structured(&export)
    }

    #[tool(
        title = "List next steps",
        description = "List next steps (action items) from the meetings this connection reads, newest meeting first: open ones by default, or done or all. Narrow to one meeting or by words.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::NextStepList>(),
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn list_next_steps(
        &self,
        rmcp::handler::server::common::Extension(parts): Http,
        Parameters(input): Parameters<SpaceInput<access::ListNextStepsInput>>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let ctx = self.ctx(&parts, input.space_id).await?;
        let replica = self.replica(&ctx).await?;
        let list = access::list_next_steps(replica.pool(), &ctx.connection.meetings(), input.input)
            .await
            .map_err(command_error)?;
        self.read(
            &ctx,
            "list_next_steps",
            None,
            format!("Listed {} next steps", list.next_steps.len()),
        )
        .await;
        structured(&list)
    }

    #[tool(
        title = "Complete next step",
        description = "Mark a next step done, or open again with done=false. Needs the person's permission to edit notes on this connection. The person can undo it in the app.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<WriteResult>(),
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn complete_next_step(
        &self,
        rmcp::handler::server::common::Extension(parts): Http,
        Parameters(input): Parameters<SpaceInput<CompleteNextStepInput>>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let ctx = self.ctx(&parts, input.space_id).await?;
        let scope = ctx.connection.meetings();
        let id = input.input.next_step_id;
        let done = input.input.done.unwrap_or(true);
        let summary = if done {
            "Marked a next step done"
        } else {
            "Opened a next step again"
        };
        self.write_notes(
            &ctx,
            "complete_next_step",
            Some(&id.clone()),
            summary.into(),
            async |pool| access::set_next_step_done(pool, &scope, &id, done).await,
        )
        .await
    }

    #[tool(
        title = "Create note",
        description = "Create a note from Markdown in one of this connection's folders. Needs the person's permission to create notes on this connection. The person can undo it in the app.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<WriteResult>(),
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    async fn create_note(
        &self,
        rmcp::handler::server::common::Extension(parts): Http,
        Parameters(input): Parameters<SpaceInput<CreateNoteInput>>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let ctx = self.ctx(&parts, input.space_id).await?;
        let scope = ctx.connection.meetings();
        let input = input.input;
        scope
            .require_writable_folder(input.folder_path.as_deref())
            .map_err(command_error)?;
        let title = input.title.clone();
        self.write_notes(
            &ctx,
            "create_note",
            None,
            format!("Created the note {title}"),
            async |pool| {
                if let Some(folder) = input
                    .folder_path
                    .as_deref()
                    .filter(|f| !f.trim().is_empty())
                {
                    access::create_folder(pool, folder).await?;
                }
                access::create_note(
                    pool,
                    access::CreateNoteInput {
                        title: input.title,
                        markdown: input.markdown,
                        folder_path: input.folder_path,
                    },
                )
                .await
            },
        )
        .await
    }

    #[tool(
        title = "Add to note",
        description = "Add Markdown to the end of a note or meeting note this connection reads. Needs the person's permission to edit notes on this connection. The person can undo it in the app.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<WriteResult>(),
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    async fn append_to_note(
        &self,
        rmcp::handler::server::common::Extension(parts): Http,
        Parameters(input): Parameters<SpaceInput<AppendInput>>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let ctx = self.ctx(&parts, input.space_id).await?;
        let scope = ctx.connection.meetings();
        let input = input.input;
        let id = input.meeting_id.clone();
        self.write_notes(
            &ctx,
            "append_to_note",
            Some(&id.clone()),
            "Added to a note".into(),
            async |pool| {
                scope.require_meeting(pool, &input.meeting_id).await?;
                access::append_to_note(pool, &input.meeting_id, &input.markdown).await
            },
        )
        .await
    }

    #[tool(
        title = "Rename note",
        description = "Rename a note or meeting this connection reads. Needs the person's permission to edit notes on this connection. The person can undo it in the app.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<WriteResult>(),
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn rename_note(
        &self,
        rmcp::handler::server::common::Extension(parts): Http,
        Parameters(input): Parameters<SpaceInput<RenameNoteInput>>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let ctx = self.ctx(&parts, input.space_id).await?;
        let scope = ctx.connection.meetings();
        let RenameNoteInput { meeting_id, title } = input.input;
        self.write_notes(
            &ctx,
            "rename_note",
            Some(&meeting_id),
            format!("Renamed a note to {}", title.trim()),
            async |pool| {
                scope.require_meeting(pool, &meeting_id).await?;
                access::rename_note(pool, &meeting_id, &title).await
            },
        )
        .await
    }

    #[tool(
        title = "Move note",
        description = "Move a note or meeting this connection reads to another folder, which is created when missing. Needs the person's permission to edit notes on this connection; a connection limited to folders moves notes only within them. The person can undo it in the app.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<WriteResult>(),
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn move_note(
        &self,
        rmcp::handler::server::common::Extension(parts): Http,
        Parameters(input): Parameters<SpaceInput<MoveNoteInput>>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let ctx = self.ctx(&parts, input.space_id).await?;
        let scope = ctx.connection.meetings();
        let MoveNoteInput {
            meeting_id,
            folder_path,
        } = input.input;
        let folder = folder_path.trim();
        self.write_notes(
            &ctx,
            "move_note",
            Some(&meeting_id),
            if folder.is_empty() {
                "Moved a note out of its folder".into()
            } else {
                format!("Moved a note to {folder}")
            },
            async |pool| {
                scope.require_meeting(pool, &meeting_id).await?;
                scope.require_writable_folder(Some(folder))?;
                if !folder.is_empty() {
                    access::create_folder(pool, folder).await?;
                }
                access::move_note(pool, &meeting_id, folder).await
            },
        )
        .await
    }

    #[tool(
        title = "Get context",
        description = "Everything about a person or a project at once: their meetings newest first with participants and the start of each summary, and the next steps still open. Name a person, a folder_path (the project) or a tag; several narrow it.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::Context>(),
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn get_context(
        &self,
        rmcp::handler::server::common::Extension(parts): Http,
        Parameters(input): Parameters<SpaceInput<access::GetContextInput>>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let ctx = self.ctx(&parts, input.space_id).await?;
        let replica = self.replica(&ctx).await?;
        let context = access::get_context(replica.pool(), &ctx.connection.meetings(), input.input)
            .await
            .map_err(command_error)?;
        self.read(
            &ctx,
            "get_context",
            None,
            format!("Read the context of {}", context.subject),
        )
        .await;
        structured(&context)
    }

    #[tool(
        title = "What's new",
        description = "What changed since this connection last asked (or since a time): new or edited meetings and, when allowed, annotations, in every space it reads. Call it at the start of a session to catch up without reading everything.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<WhatsNew>(),
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    async fn whats_new(
        &self,
        rmcp::handler::server::common::Extension(parts): Http,
        Parameters(input): Parameters<WhatsNewInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let (_, connection, spaces) = self.spaces(&parts).await?;
        let now = now_ms();
        let since_ms = connection
            .last_checked_at
            .unwrap_or(now - 7 * 24 * 60 * 60 * 1000);
        let since = input
            .since
            .clone()
            .unwrap_or_else(|| access::iso_from_ms(since_ms));
        let since_ms = parse_iso_ms(&since).unwrap_or(since_ms);
        let scope = connection.meetings();
        let mut out = Vec::new();
        for (space_id, space_name) in spaces {
            let replica = self
                .state
                .replicas
                .get(&space_id)
                .await
                .map_err(api_error)?;
            let meetings = access::meetings_changed_since(replica.pool(), &scope, &since, 100)
                .await
                .map_err(command_error)?;
            let annotations = if connection.reads_annotations() {
                crate::routes::annotations::list_in(
                    &self.state,
                    std::slice::from_ref(&space_id),
                    None,
                    Some(since_ms),
                    None,
                    100,
                )
                .await
                .map_err(api_error)?
                .iter()
                .map(annotation_summary)
                .collect()
            } else {
                Vec::new()
            };
            out.push(SpaceNews {
                space_id,
                space_name,
                meetings,
                annotations,
            });
        }
        crate::agents::set_last_checked(&self.state, &connection, now)
            .await
            .map_err(api_error)?;
        crate::agents::log(
            &self.state,
            &connection,
            crate::agents::Entry {
                tool: "whats_new",
                kind: McpActivityKind::Read,
                space_id: None,
                target: None,
                summary: format!("Caught up since {since}"),
                undo: None,
            },
        )
        .await;
        structured(&WhatsNew {
            since,
            checked_at: access::iso_from_ms(now),
            spaces: out,
        })
    }

    #[tool(
        title = "List annotations",
        description = "List the screen annotations sent to the server in the spaces this connection reads, newest first: open ones by default (each is a task), or resolved or all. Only when the person allowed annotations on this connection.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<AnnotationList>(),
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn list_annotations(
        &self,
        rmcp::handler::server::common::Extension(parts): Http,
        Parameters(input): Parameters<SpaceInput<ListAnnotationsInput>>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let ctx = self.ctx(&parts, input.space_id).await?;
        if !ctx.connection.reads_annotations() {
            return Err(McpError::invalid_params(
                "this connection does not read annotations; the person can allow it in the Librelog app",
                None,
            ));
        }
        let status = match input.input.status.as_deref().unwrap_or("open") {
            "open" => Some(AnnotationStatus::Open),
            "resolved" => Some(AnnotationStatus::Resolved),
            "all" => None,
            _ => {
                return Err(McpError::invalid_params(
                    "status is open, resolved or all",
                    None,
                ));
            }
        };
        let limit = i64::from(input.input.limit.unwrap_or(20).clamp(1, 100));
        let list = crate::routes::annotations::list_in(
            &self.state,
            std::slice::from_ref(&ctx.space_id),
            status,
            None,
            None,
            limit,
        )
        .await
        .map_err(api_error)?;
        self.read(
            &ctx,
            "list_annotations",
            None,
            format!("Listed {} annotations", list.len()),
        )
        .await;
        structured(&AnnotationList {
            annotations: list.iter().map(annotation_summary).collect(),
        })
    }

    #[tool(
        title = "Get annotation",
        description = "Get one screen annotation: its summary (what was said, marked, clicked and pointed at on each numbered key frame), the narration, the gestures with the names of what was clicked, what was not captured, its replies, the contact sheet as an image, its files, and one-hour links to its video and audio. Read the summary beside the image; get_annotation_frame returns one key frame.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<AnnotationDetail>(),
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn get_annotation(
        &self,
        rmcp::handler::server::common::Extension(parts): Http,
        Parameters(input): Parameters<AnnotationIdInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let (ctx, annotation) = self.annotation(&parts, &input.annotation_id).await?;
        let mut files = Vec::new();
        for file in &annotation.files {
            let media = file.mime.starts_with("video/") || file.mime.starts_with("audio/");
            files.push(AnnotationFileLink {
                url: if media {
                    crate::routes::files::signed_url(&self.state, &file.id, FILE_LINK_TTL_MS)
                        .await
                        .map_err(api_error)?
                } else {
                    None
                },
                name: file.name.clone(),
                mime: file.mime.clone(),
                size_bytes: file.size_bytes,
            });
        }
        let sheet = annotation
            .files
            .iter()
            .find(|f| f.name.ends_with("contact-sheet.png"))
            .cloned();
        let extras = crate::routes::annotations::stored_manifest(&self.state, &annotation.id)
            .await
            .map_err(api_error)?;
        // One a newer app wrote differently still opens, without these.
        let extras: AnnotationExtras = serde_json::from_str(&extras).unwrap_or_default();
        let detail = AnnotationDetail {
            id: annotation.id.clone(),
            space_id: annotation.space_id.clone(),
            created_at: annotation.created_at,
            duration_ms: annotation.duration_ms,
            app: annotation.app.clone(),
            window_title: annotation.window_title.clone(),
            narration: annotation.narration.clone(),
            summary: annotation.summary.clone(),
            status: enum_str(&annotation.status),
            resolved_by: annotation.resolved_by.clone(),
            files,
            gestures: extras.gestures.into_iter().map(Into::into).collect(),
            not_captured: extras.gaps,
            replies: annotation.replies.clone(),
        };
        let mut result = structured(&detail)?;
        if let Some(sheet) = sheet {
            match crate::routes::files::read_all(&self.state, &sheet, MAX_FRAME_BYTES).await {
                Ok(bytes) => result
                    .content
                    .push(ContentBlock::image(b64_std(&bytes), "image/png")),
                Err(error) => result.content.push(ContentBlock::text(error.message)),
            }
        }
        self.read(
            &ctx,
            "get_annotation",
            Some(&annotation.id),
            "Read an annotation".into(),
        )
        .await;
        Ok(result)
    }

    #[tool(
        title = "Get annotation frame",
        description = "Get one image of an annotation, such as a numbered key frame or its enlarged detail (a name ending in -detail.png, for small text), by the name get_annotation lists.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn get_annotation_frame(
        &self,
        rmcp::handler::server::common::Extension(parts): Http,
        Parameters(input): Parameters<AnnotationFrameInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let (ctx, annotation) = self.annotation(&parts, &input.annotation_id).await?;
        let file = annotation
            .files
            .iter()
            .find(|f| f.name == input.name)
            .ok_or_else(|| {
                McpError::invalid_params("no file with that name in this annotation", None)
            })?;
        if !file.mime.starts_with("image/") {
            return Err(McpError::invalid_params(
                "that file is not an image; get_annotation gives links to videos and audio",
                None,
            ));
        }
        let bytes = crate::routes::files::read_all(&self.state, file, MAX_FRAME_BYTES)
            .await
            .map_err(api_error)?;
        self.read(
            &ctx,
            "get_annotation_frame",
            Some(&annotation.id),
            format!("Read {}", file.name),
        )
        .await;
        Ok(CallToolResult::success(vec![ContentBlock::image(
            b64_std(&bytes),
            file.mime.clone(),
        )]))
    }

    #[tool(
        title = "Resolve annotation",
        description = "Mark an annotation resolved once its task is done, with an optional reply saying what was done (and a link, such as the pull request); resolved=false opens it again. The person sees it in the app and can undo it.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn resolve_annotation(
        &self,
        rmcp::handler::server::common::Extension(parts): Http,
        Parameters(input): Parameters<ResolveAnnotationInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let (ctx, annotation) = self.annotation(&parts, &input.annotation_id).await?;
        self.state
            .policy
            .check_access(&self.state, &ctx.caller.user_id, true)
            .await
            .map_err(api_error)?;
        let actor = crate::routes::annotations::Actor {
            user_id: &ctx.caller.user_id,
            name: ctx.connection.name.clone(),
            agent: Some(&ctx.connection.key),
        };
        if let Some(comment) = input.comment.as_deref().filter(|c| !c.trim().is_empty()) {
            let reply = crate::routes::annotations::add_reply(
                &self.state,
                &annotation,
                &anlg_server_protocol::CreateAnnotationReply {
                    body: comment.to_string(),
                    link: input.link.clone(),
                },
                &actor,
            )
            .await
            .map_err(api_error)?;
            self.wrote(
                &ctx,
                "resolve_annotation",
                Some(&annotation.id),
                "Replied to an annotation".into(),
                Some(crate::agents::Undo::AnnotationReply { reply_id: reply.id }),
            )
            .await;
        }
        let status = if input.resolved.unwrap_or(true) {
            AnnotationStatus::Resolved
        } else {
            AnnotationStatus::Open
        };
        let undo = crate::agents::Undo::AnnotationStatus {
            annotation_id: annotation.id.clone(),
            status: enum_str(&annotation.status),
            resolved_at: annotation.resolved_at,
            resolved_by: annotation.resolved_by.clone(),
        };
        let updated =
            crate::routes::annotations::set_status(&self.state, &annotation, status, &actor)
                .await
                .map_err(api_error)?;
        self.wrote(
            &ctx,
            "resolve_annotation",
            Some(&annotation.id),
            if status == AnnotationStatus::Resolved {
                "Resolved an annotation".into()
            } else {
                "Opened an annotation again".into()
            },
            Some(undo),
        )
        .await;
        structured(&annotation_summary(&updated))
    }

    #[tool(
        title = "Reply to annotation",
        description = "Reply on an annotation with what you found or did, optionally with a link (a pull request, an issue). The person sees it in the app.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn reply_to_annotation(
        &self,
        rmcp::handler::server::common::Extension(parts): Http,
        Parameters(input): Parameters<ReplyInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let (ctx, annotation) = self.annotation(&parts, &input.annotation_id).await?;
        self.state
            .policy
            .check_access(&self.state, &ctx.caller.user_id, true)
            .await
            .map_err(api_error)?;
        let actor = crate::routes::annotations::Actor {
            user_id: &ctx.caller.user_id,
            name: ctx.connection.name.clone(),
            agent: Some(&ctx.connection.key),
        };
        let reply = crate::routes::annotations::add_reply(
            &self.state,
            &annotation,
            &anlg_server_protocol::CreateAnnotationReply {
                body: input.body,
                link: input.link,
            },
            &actor,
        )
        .await
        .map_err(api_error)?;
        self.wrote(
            &ctx,
            "reply_to_annotation",
            Some(&annotation.id),
            "Replied to an annotation".into(),
            Some(crate::agents::Undo::AnnotationReply {
                reply_id: reply.id.clone(),
            }),
        )
        .await;
        structured(&reply)
    }

    #[tool(
        title = "List jobs",
        description = "List this account's recent processing jobs on the server (transcriptions sent through the API, summaries, published videos), newest first. Only for connections that read all meetings.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<JobList>(),
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn list_jobs(
        &self,
        rmcp::handler::server::common::Extension(parts): Http,
        Parameters(input): Parameters<ListJobsInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let ctx = self.ctx(&parts, None).await?;
        require_everything(&ctx)?;
        let limit = i64::from(input.limit.unwrap_or(20).clamp(1, 100));
        let rows = sqlx::query(
            "SELECT * FROM jobs WHERE user_id = $1 AND ephemeral = 0
             ORDER BY created_at DESC LIMIT $2",
        )
        .bind(&ctx.caller.user_id)
        .bind(limit)
        .fetch_all(self.state.db.pool())
        .await
        .map_err(internal_error)?;
        let jobs = rows
            .iter()
            .map(crate::jobs::job_from_row)
            .map(|job| JobSummary {
                id: job.id,
                kind: enum_str(&job.kind),
                status: enum_str(&job.status),
                created_at: job.created_at,
                finished_at: job.finished_at,
                error: job.error,
            })
            .collect();
        self.read(&ctx, "list_jobs", None, "Listed jobs".into())
            .await;
        structured(&JobList { jobs })
    }

    #[tool(
        title = "Get job transcript",
        description = "Get the transcript a finished transcription job produced, with segments, speakers and word times. Only for connections that read all meetings.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<JobTranscript>(),
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn get_job_transcript(
        &self,
        rmcp::handler::server::common::Extension(parts): Http,
        Parameters(input): Parameters<GetJobInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let ctx = self.ctx(&parts, None).await?;
        require_everything(&ctx)?;
        let (job, owner) = crate::jobs::load(&self.state, &input.job_id)
            .await
            .map_err(api_error)?;
        if owner != ctx.caller.user_id {
            return Err(McpError::invalid_params("job not found", None));
        }
        let transcript = job
            .result
            .filter(|_| parse_enum::<anlg_server_protocol::JobKind>("transcribe") == Some(job.kind))
            .ok_or_else(|| McpError::invalid_params("this job has no transcript yet", None))?;
        self.read(
            &ctx,
            "get_job_transcript",
            Some(&job.id),
            "Read a job's transcript".into(),
        )
        .await;
        structured(&JobTranscript {
            job_id: job.id,
            transcript,
        })
    }
}

fn require_everything(ctx: &Ctx) -> std::result::Result<(), McpError> {
    if ctx.connection.meetings().all_meetings {
        Ok(())
    } else {
        Err(McpError::invalid_params(
            "jobs are read only by connections that read all meetings",
            None,
        ))
    }
}

fn b64_std(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// Unix milliseconds from `YYYY-MM-DDTHH:MM:SS(.sss)Z` or `YYYY-MM-DD`.
fn parse_iso_ms(value: &str) -> Option<i64> {
    let value = value.trim();
    let (date, time) = value.split_once('T').unwrap_or((value, "00:00:00Z"));
    let mut d = date.splitn(3, '-').map(|p| p.parse::<i64>().ok());
    let (y, m, day) = (d.next()??, d.next()??, d.next()??);
    let time = time.trim_end_matches('Z');
    let mut t = time.splitn(3, ':');
    let h: i64 = t.next()?.parse().ok()?;
    let min: i64 = t.next().unwrap_or("0").parse().ok()?;
    let sec: f64 = t.next().unwrap_or("0").parse().ok()?;
    let (y2, m2) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * m2 + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some((days * 86_400 + h * 3600 + min * 60) * 1000 + (sec * 1000.0) as i64)
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct FixAnnotationArgs {
    /// The annotation to fix; the newest open one when left out.
    annotation_id: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct PrepareMeetingArgs {
    /// Who the meeting is with, or what it is about.
    with: String,
}

#[prompt_router]
impl LibrelogRemoteMcp {
    #[prompt(
        name = "fix_annotation",
        description = "Fix the bug or change a screen annotation shows, then reply on it and resolve it."
    )]
    async fn fix_annotation(
        &self,
        Parameters(args): Parameters<FixAnnotationArgs>,
    ) -> Vec<PromptMessage> {
        let which = match args.annotation_id {
            Some(id) => format!("the annotation {id} (get_annotation)"),
            None => "the newest open annotation (list_annotations, then get_annotation)".into(),
        };
        vec![PromptMessage::new_text(
            Role::User,
            format!(
                "Read {which} from Librelog: its summary, the contact sheet and any key frame you need (get_annotation_frame). \
                 Work out what I pointed at and said, find it in this project's code and fix it. \
                 When done, call resolve_annotation with a short comment on what changed and the link to the pull request or commit. \
                 If you cannot fix it, reply_to_annotation with what you found and leave it open."
            ),
        )]
    }

    #[prompt(
        name = "review_open_annotations",
        description = "Go through every open annotation, fix what you can and answer each one."
    )]
    async fn review_open_annotations(&self) -> Vec<PromptMessage> {
        vec![PromptMessage::new_text(
            Role::User,
            "List my open annotations in Librelog (list_annotations). For each one, read it (get_annotation), \
             group the ones about the same problem, and fix them in this project one at a time. \
             Resolve each fixed annotation with a comment and the link to the change; reply on the others with what is blocking them."
                .to_string(),
        )]
    }

    #[prompt(
        name = "prepare_meeting",
        description = "Prepare for a meeting with a person or about a project from earlier meetings."
    )]
    async fn prepare_meeting(
        &self,
        Parameters(args): Parameters<PrepareMeetingArgs>,
    ) -> Vec<PromptMessage> {
        vec![PromptMessage::new_text(
            Role::User,
            format!(
                "I have a meeting with or about \"{}\". Use get_context in Librelog (as a person, then as a folder or tag if that finds nothing) \
                 and read the latest meetings it returns. Give me: what we decided before, the open next steps and who owns them, \
                 questions still unanswered, and three points to raise. Cite each meeting by title and date.",
                args.with
            ),
        )]
    }

    #[prompt(
        name = "catch_up",
        description = "Summarize what changed in my meetings and annotations since the last time."
    )]
    async fn catch_up(&self) -> Vec<PromptMessage> {
        vec![PromptMessage::new_text(
            Role::User,
            "Call whats_new in Librelog. Summarize the new and edited meetings (decisions and next steps) and any new or answered annotations, \
             newest first, and list the next steps that are now mine (list_next_steps)."
                .to_string(),
        )]
    }
}

/// Tools whose text is kept, so a label they carry must be a known one.
const WRITE_TOOLS: &[&str] = &[
    "append_to_note",
    "create_note",
    "move_note",
    "rename_note",
    "reply_to_annotation",
    "resolve_annotation",
];

/// Hides private data in what a tool answers. Images are returned as they are.
fn hide_in_result(
    redactor: &mut anlg_pii::Redactor,
    result: &mut CallToolResult,
    put_back: &[anlg_pii::Replacement],
) {
    for block in &mut result.content {
        if let ContentBlock::Text(content) = block {
            let mut text = serde_json::Value::String(std::mem::take(&mut content.text));
            redactor.redact_json_after(&mut text, put_back);
            if let serde_json::Value::String(text) = text {
                content.text = text;
            }
        }
    }
    if let Some(value) = &mut result.structured_content {
        redactor.redact_json_after(value, put_back);
    }
}

#[tool_handler(router = self.tool_router)]
#[prompt_handler(router = self.prompt_router)]
impl ServerHandler for LibrelogRemoteMcp {
    /// Agents read labels for the private data their person hides, and what
    /// they write with a label gets the real value back.
    async fn call_tool(
        &self,
        mut request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> std::result::Result<CallToolResponse, McpError> {
        let connection = context
            .extensions
            .get::<http::request::Parts>()
            .ok_or_else(|| McpError::internal_error("no connection", None))
            .and_then(connection_of)?;
        let redactor = crate::agents::redactor(&self.state, &connection)
            .await
            .map_err(api_error)?;
        let mut put_back = Vec::new();
        if let Some(arguments) = request.arguments.take() {
            let mut arguments = serde_json::Value::Object(arguments);
            let written = arguments.to_string();
            let redactor = redactor.lock().unwrap();
            if WRITE_TOOLS.contains(&&*request.name)
                && let Some(label) = redactor.unknown_label(&written)
            {
                return Err(McpError::invalid_params(
                    format!(
                        "{label} stands for no value now, so it would be written as it is. Read the text again to get the current label, or write it without the brackets if it is not a label"
                    ),
                    None,
                ));
            }
            put_back = redactor.labels_in(&written);
            redactor.restore_json(&mut arguments);
            if let serde_json::Value::Object(arguments) = arguments {
                request.arguments = Some(arguments);
            }
        }
        let answer = self
            .tool_router
            .call(ToolCallContext::new(self, request, context))
            .await;
        let mut redactor = redactor.lock().unwrap();
        match answer {
            Ok(CallToolResponse::Complete(mut result)) => {
                hide_in_result(&mut redactor, &mut result, &put_back);
                Ok(result.into())
            }
            Ok(other) => Ok(other),
            Err(mut error) => {
                let mut message = serde_json::Value::String(error.message.into_owned());
                redactor.redact_json_after(&mut message, &put_back);
                error.message = message.as_str().unwrap_or_default().to_owned().into();
                if let Some(data) = &mut error.data {
                    redactor.redact_json_after(data, &put_back);
                }
                Err(error)
            }
        }
    }

    fn get_info(&self) -> ServerInfo {
        ServerInfo::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_prompts()
                .build(),
        )
        .with_protocol_version(ProtocolVersion::V_2026_07_28)
        .with_server_info(Implementation::new("librelog-server", env!("CARGO_PKG_VERSION")))
        .with_instructions(
            "Librelog meetings and screen annotations kept on a Librelog server. This connection reads only what the person allowed: call list_spaces to see its spaces and scope. Start with whats_new to catch up. Use list_meetings or search_meetings to resolve a meeting_id, semantic_search to find meetings by meaning, get_context for a person or project, and list_next_steps for open tasks; then get_meeting and get_meeting_transcript page by page. Annotations are tasks: read one with get_annotation, fix it, then resolve_annotation with a comment and link, or reply_to_annotation. create_note, append_to_note, rename_note, move_note and complete_next_step work only when the person allowed editing notes; every change shows in the app and can be undone. Labels such as [CPF 1] or [EMAIL 2] stand for private values the person hides from you: keep them exactly as written, also when you write to a note, where they become the real values again. End-to-end encrypted spaces cannot be read here. Never invent meeting titles, dates or ids.",
        )
    }
}
