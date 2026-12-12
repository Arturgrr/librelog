//! Remote MCP: OAuth for agents on other machines, approved in the app.
//!
//! An agent registers itself, opens `/oauth/authorize` in a browser and the
//! page shows a short code. The person types that code in the Librelog app,
//! sees who is asking and approves. The browser then returns to the agent
//! with an authorization code, which the agent trades (with PKCE) for a
//! read-only token. MCP never changes notes: every tool is read only.
//!
//! Paired devices on a private network (LAN or Tailscale) may also use their
//! own token, when the owner allows it in the server's settings.

use std::time::Duration;

use anlg_agent_access as access;
use anlg_server_protocol::{
    ApproveMcp, Event, McpApproval, McpClient, TokenScope, enum_str, parse_enum,
};
use axum::extract::{Path, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Form, Json, Router};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::*;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{ErrorData as McpError, ServerHandler, tool, tool_handler, tool_router};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::Row;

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
        .route("/v1/mcp/clients", get(clients))
        .route("/v1/mcp/clients/{id}", axum::routing::delete(revoke_client))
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

/// MCP is read only: whatever is asked, a token reads and talks MCP.
fn requested_scopes(scope: Option<&str>) -> Vec<TokenScope> {
    let _ = scope;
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
    scope: Option<String>,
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
    let scopes = requested_scopes(query.scope.as_deref());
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
         RETURNING client_id, redirect_uri, code_challenge, user_id, granted_scopes",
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
            "UPDATE oauth_requests SET status = 'approved', granted_scopes = $1 WHERE id = $2",
        )
        .bind(scopes_json(&granted))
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

/// The agents that hold a token for the caller's account.
async fn clients(State(state): State<AppState>, caller: Caller) -> Result<Json<Vec<McpClient>>> {
    caller.require(TokenScope::Read)?;
    let rows = sqlx::query(
        "SELECT c.id, c.name, c.redirect_uris, c.created_at, t.scopes, t.last_used_at
         FROM api_tokens t JOIN oauth_clients c ON c.id = t.client_id
         WHERE t.user_id = $1 AND t.revoked_at IS NULL
         ORDER BY t.last_used_at DESC",
    )
    .bind(&caller.user_id)
    .fetch_all(state.db.pool())
    .await?;
    let mut seen = std::collections::HashSet::new();
    let clients = rows
        .iter()
        .filter(|row| seen.insert(row.get::<String, _>("id")))
        .map(|row| McpClient {
            id: row.get("id"),
            name: row.get("name"),
            redirect_uris: serde_json::from_str(&row.get::<String, _>("redirect_uris"))
                .unwrap_or_default(),
            created_at: row.get("created_at"),
            approved: true,
            scopes: serde_json::from_str(&row.get::<String, _>("scopes")).unwrap_or_default(),
            last_used_at: row.get("last_used_at"),
        })
        .collect();
    Ok(Json(clients))
}

async fn revoke_client(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> Result<StatusCode> {
    caller.require(TokenScope::Write)?;
    sqlx::query(
        "UPDATE api_tokens SET revoked_at = $1
         WHERE client_id = $2 AND user_id = $3 AND revoked_at IS NULL",
    )
    .bind(now_ms())
    .bind(&id)
    .bind(&caller.user_id)
    .execute(state.db.pool())
    .await?;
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
    let Some(caller) = caller.filter(|_| allowed) else {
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
    request = Request::from_parts(parts, body);
    next.run(request).await
}

#[derive(Clone)]
struct LibrelogRemoteMcp {
    state: AppState,
    #[allow(dead_code)]
    tool_router: rmcp::handler::server::router::tool::ToolRouter<Self>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct SpaceInput<T> {
    #[schemars(description = "Space id from list_spaces; defaults to the caller's first space")]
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
struct SpaceList {
    spaces: Vec<SpaceSummary>,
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

impl LibrelogRemoteMcp {
    /// The plain space a tool reads, after checking the caller may read it.
    async fn space(
        &self,
        parts: &http::request::Parts,
        space_id: Option<String>,
    ) -> std::result::Result<std::sync::Arc<crate::replica::Replica>, McpError> {
        let caller = caller_of(parts)?;
        let spaces = crate::replica::readable_spaces(&self.state, &caller.user_id)
            .await
            .map_err(api_error)?;
        let id = match space_id {
            Some(id) => spaces
                .iter()
                .find(|(space, _)| *space == id)
                .map(|(space, _)| space.clone())
                .ok_or_else(|| {
                    McpError::invalid_params(
                        "space not found, or it is end-to-end encrypted and the server cannot read it",
                        None,
                    )
                })?,
            None => spaces
                .first()
                .map(|(space, _)| space.clone())
                .ok_or_else(|| {
                    McpError::invalid_params(
                        "this account has no space the server can read; encrypted spaces are searched in the app",
                        None,
                    )
                })?,
        };
        self.state.replicas.get(&id).await.map_err(api_error)
    }

    async fn space_id(
        &self,
        parts: &http::request::Parts,
        space_id: Option<String>,
    ) -> std::result::Result<String, McpError> {
        let caller = caller_of(parts)?;
        let spaces = crate::replica::readable_spaces(&self.state, &caller.user_id)
            .await
            .map_err(api_error)?;
        match space_id {
            Some(id) if spaces.iter().any(|(s, _)| *s == id) => Ok(id),
            Some(_) => Err(McpError::invalid_params("space not found", None)),
            None => spaces
                .first()
                .map(|(s, _)| s.clone())
                .ok_or_else(|| McpError::invalid_params("no readable space", None)),
        }
    }
}

fn command_error(error: access::Error) -> McpError {
    match error {
        access::Error::NotFound(what) => {
            McpError::invalid_params(format!("{what} not found"), None)
        }
        access::Error::Invalid(reason) => McpError::invalid_params(reason, None),
        other => internal_error(other),
    }
}

type Http = rmcp::handler::server::common::Extension<http::request::Parts>;

#[tool_router]
impl LibrelogRemoteMcp {
    #[tool(
        title = "List spaces",
        description = "List the Librelog spaces this account can read on the server, the caller's own first. Pass an id as space_id to the other tools; without one they read the first space. End-to-end encrypted spaces are not listed: the server cannot read them.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<SpaceList>(),
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn list_spaces(
        &self,
        rmcp::handler::server::common::Extension(parts): Http,
        Parameters(_): Parameters<EmptyInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let caller = caller_of(&parts)?;
        let spaces = crate::replica::readable_spaces(&self.state, &caller.user_id)
            .await
            .map_err(api_error)?;
        structured(&SpaceList {
            spaces: spaces
                .into_iter()
                .map(|(id, name)| SpaceSummary { id, name })
                .collect(),
        })
    }

    #[tool(
        title = "List meetings",
        description = "List recent meetings of a space with pagination metadata. Use query to narrow by title or meeting id and folder_path to scope to a folder and its subfolders, then pass next_offset as offset to continue.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::MeetingPage>(),
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn list_meetings(
        &self,
        rmcp::handler::server::common::Extension(parts): Http,
        Parameters(input): Parameters<SpaceInput<access::ListMeetingsInput>>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let replica = self.space(&parts, input.space_id).await?;
        structured(
            &access::list_meetings(replica.pool(), input.input)
                .await
                .map_err(command_error)?,
        )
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
        let replica = self.space(&parts, input.space_id).await?;
        structured(
            &access::search_meetings(replica.pool(), input.input)
                .await
                .map_err(command_error)?,
        )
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
        let space_id = self.space_id(&parts, input.space_id).await?;
        structured(
            &crate::routes::jobs::semantic(&self.state, &space_id, input.input)
                .await
                .map_err(api_error)?,
        )
    }

    #[tool(
        title = "List folders",
        description = "List the meeting folders of a space with pagination metadata. Pass a returned path as folder_path.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::FolderPage>(),
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn list_folders(
        &self,
        rmcp::handler::server::common::Extension(parts): Http,
        Parameters(input): Parameters<SpaceInput<access::ListFoldersInput>>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let replica = self.space(&parts, input.space_id).await?;
        structured(
            &access::list_folders(replica.pool(), input.input)
                .await
                .map_err(command_error)?,
        )
    }

    #[tool(
        title = "Get meeting",
        description = "Get one meeting with its note, summaries, participants, action items, chapters and highlights. Use get_meeting_transcript for transcript words.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::LocalMeeting>(),
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn get_meeting(
        &self,
        rmcp::handler::server::common::Extension(parts): Http,
        Parameters(input): Parameters<SpaceInput<access::GetMeetingInput>>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let replica = self.space(&parts, input.space_id).await?;
        let meeting = access::get_meeting(replica.pool(), input.input)
            .await
            .map_err(command_error)?;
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
        let replica = self.space(&parts, input.space_id).await?;
        structured(
            &access::get_meeting_transcript(replica.pool(), input.input)
                .await
                .map_err(command_error)?,
        )
    }

    #[tool(
        title = "Export meeting",
        description = "Get a complete meeting export with notes, summaries, participants, action items and transcripts.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<access::MeetingExport>(),
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn export_meeting(
        &self,
        rmcp::handler::server::common::Extension(parts): Http,
        Parameters(input): Parameters<SpaceInput<access::GetMeetingInput>>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let replica = self.space(&parts, input.space_id).await?;
        structured(
            &access::get_meeting_export(replica.pool(), input.input.meeting_id)
                .await
                .map_err(command_error)?,
        )
    }

    #[tool(
        title = "List jobs",
        description = "List this account's recent processing jobs on the server (transcriptions sent through the API, summaries, published videos), newest first. Pass a finished transcription's id to get_job_transcript.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<JobList>(),
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn list_jobs(
        &self,
        rmcp::handler::server::common::Extension(parts): Http,
        Parameters(input): Parameters<ListJobsInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let caller = caller_of(&parts)?;
        let limit = i64::from(input.limit.unwrap_or(20).clamp(1, 100));
        let rows = sqlx::query(
            "SELECT * FROM jobs WHERE user_id = $1 AND ephemeral = 0
             ORDER BY created_at DESC LIMIT $2",
        )
        .bind(&caller.user_id)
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
        structured(&JobList { jobs })
    }

    #[tool(
        title = "Get job transcript",
        description = "Get the transcript a finished transcription job produced, with segments, speakers and word times.",
        output_schema = rmcp::handler::server::tool::schema_for_type::<JobTranscript>(),
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    async fn get_job_transcript(
        &self,
        rmcp::handler::server::common::Extension(parts): Http,
        Parameters(input): Parameters<GetJobInput>,
    ) -> std::result::Result<CallToolResult, McpError> {
        let caller = caller_of(&parts)?;
        let (job, owner) = crate::jobs::load(&self.state, &input.job_id)
            .await
            .map_err(api_error)?;
        if owner != caller.user_id {
            return Err(McpError::invalid_params("job not found", None));
        }
        let transcript = job
            .result
            .filter(|_| parse_enum::<anlg_server_protocol::JobKind>("transcribe") == Some(job.kind))
            .ok_or_else(|| McpError::invalid_params("this job has no transcript yet", None))?;
        structured(&JobTranscript {
            job_id: job.id,
            transcript,
        })
    }
}

#[tool_handler]
impl ServerHandler for LibrelogRemoteMcp {
    fn get_info(&self) -> ServerInfo {
        ServerInfo::new(ServerCapabilities::builder().enable_tools().build())
            .with_protocol_version(ProtocolVersion::V_2026_07_28)
            .with_server_info(Implementation::new("librelog-server", env!("CARGO_PKG_VERSION")))
            .with_instructions(
                "Read-only access to Librelog meetings stored on a Librelog server. Call list_spaces first when the person has several spaces (personal, team) and pass space_id; without it tools read the first space. Use list_meetings or search_meetings to resolve a meeting_id, semantic_search to find meetings by meaning, and list_folders to scope by folder. Then call get_meeting, and get_meeting_transcript page by page. export_meeting returns everything at once. list_jobs and get_job_transcript return transcriptions made through the server's API. End-to-end encrypted spaces cannot be read here. Never invent meeting titles, dates or ids.",
            )
    }
}
