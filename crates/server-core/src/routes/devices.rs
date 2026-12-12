//! Pairing, devices, people on the server and personal tokens.

use std::time::Duration;

use anlg_server_protocol::{
    ApiToken, CreateApiToken, CreatePairingCode, CreatedApiToken, Device, Event, PairRequest,
    PairResponse, PairingCode, TokenScope, UpdateUser, User, UserRole, enum_str,
};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum::{Json, Router, routing::delete, routing::get, routing::post};
use sqlx::Row;

use crate::auth::{
    self, Caller, PERSONAL_TOKEN_PREFIX, Redeemed, create_device, create_user, device_from_row,
    load_user, user_from_row,
};
use crate::events::Audience;
use crate::util::{new_id, new_secret, now_ms, sha256_hex};
use crate::{AppState, Error, Result};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/v1/pair", post(pair))
        .route("/v1/pairing-codes", post(create_code))
        .route("/v1/me", get(me).patch(update_me))
        .route("/v1/devices", get(list_devices))
        .route("/v1/devices/{id}", delete(revoke_device))
        .route("/v1/users", get(list_users))
        .route(
            "/v1/users/{id}",
            axum::routing::patch(update_user).delete(delete_user),
        )
        .route("/v1/tokens", get(list_tokens).post(create_token))
        .route("/v1/tokens/{id}", delete(revoke_token))
}

async fn pair(
    State(state): State<AppState>,
    parts: Parts,
    Json(body): Json<PairRequest>,
) -> Result<Json<PairResponse>> {
    let ip = auth::client_ip(&state, &parts)
        .map(|ip| ip.to_string())
        .unwrap_or_default();
    state
        .limiter
        .check(&format!("pair:{ip}"), 10, Duration::from_secs(60))?;
    if body.device_name.trim().is_empty() {
        return Err(Error::bad_request("Name this device."));
    }
    let user_id = match auth::redeem_pairing_code(&state, &body.code).await? {
        Redeemed::Device { user_id } => user_id,
        Redeemed::NewUser { role, quota_bytes } => {
            let name = body
                .user_name
                .clone()
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| body.device_name.clone());
            let user_id = create_user(&state, &name, None, role, quota_bytes).await?;
            if role == UserRole::Owner {
                auth::ensure_owner_code(&state).await?;
            }
            user_id
        }
    };
    let (token, device) = create_device(
        &state,
        &user_id,
        &body.device_name,
        &body.platform,
        body.public_key.as_deref(),
    )
    .await?;
    state
        .events
        .send(Audience::User(user_id.clone()), Event::Devices);
    Ok(Json(PairResponse {
        token,
        device,
        user: load_user(&state, &user_id).await?,
        server: super::info::server_info(&state).await?,
    }))
}

async fn create_code(
    State(state): State<AppState>,
    caller: Caller,
    Json(body): Json<CreatePairingCode>,
) -> Result<Json<PairingCode>> {
    caller.require(TokenScope::Write)?;
    let (code, expires_at) = match body.new_user {
        None => {
            auth::create_pairing_code(
                &state,
                Some(&caller.user_id),
                None,
                None,
                Some(&caller.user_id),
                auth::PAIRING_CODE_TTL_MS,
            )
            .await?
        }
        Some(invite) => {
            caller.require_admin()?;
            if invite.role == UserRole::Owner {
                return Err(Error::bad_request("A server has one owner."));
            }
            auth::create_pairing_code(
                &state,
                None,
                Some(invite.role),
                invite.quota_bytes,
                Some(&caller.user_id),
                7 * 24 * 60 * 60 * 1000,
            )
            .await?
        }
    };
    let server = state.config.api_url.clone().unwrap_or_default();
    let link = format!(
        "librelog://pair?server={}&code={}",
        url::form_urlencoded::byte_serialize(server.as_bytes()).collect::<String>(),
        code
    );
    Ok(Json(PairingCode {
        code,
        expires_at,
        link,
    }))
}

async fn me(State(state): State<AppState>, caller: Caller) -> Result<Json<User>> {
    Ok(Json(load_user(&state, &caller.user_id).await?))
}

async fn update_me(
    State(state): State<AppState>,
    caller: Caller,
    Json(body): Json<UpdateUser>,
) -> Result<Json<User>> {
    caller.require(TokenScope::Write)?;
    if body.role.is_some() || body.quota_bytes.is_some() || body.disabled.is_some() {
        return Err(Error::forbidden(
            "Ask an admin to change your role or quota.",
        ));
    }
    apply_user_update(&state, &caller.user_id, body).await?;
    Ok(Json(load_user(&state, &caller.user_id).await?))
}

async fn apply_user_update(state: &AppState, user_id: &str, body: UpdateUser) -> Result<()> {
    if let Some(name) = body.name.filter(|n| !n.trim().is_empty()) {
        sqlx::query("UPDATE users SET name = $1 WHERE id = $2")
            .bind(name.trim())
            .bind(user_id)
            .execute(state.db.pool())
            .await?;
    }
    if let Some(key) = body.identity_public_key {
        sqlx::query("UPDATE users SET identity_public_key = $1 WHERE id = $2")
            .bind(key)
            .bind(user_id)
            .execute(state.db.pool())
            .await?;
    }
    if let Some(role) = body.role {
        sqlx::query("UPDATE users SET role = $1 WHERE id = $2")
            .bind(enum_str(&role))
            .bind(user_id)
            .execute(state.db.pool())
            .await?;
    }
    if let Some(quota) = body.quota_bytes {
        sqlx::query("UPDATE users SET quota_bytes = $1 WHERE id = $2")
            .bind(quota)
            .bind(user_id)
            .execute(state.db.pool())
            .await?;
    }
    if let Some(disabled) = body.disabled {
        sqlx::query("UPDATE users SET disabled = $1 WHERE id = $2")
            .bind(i64::from(disabled))
            .bind(user_id)
            .execute(state.db.pool())
            .await?;
    }
    Ok(())
}

async fn list_devices(State(state): State<AppState>, caller: Caller) -> Result<Json<Vec<Device>>> {
    caller.require(TokenScope::Read)?;
    let rows = if caller.is_admin() {
        sqlx::query("SELECT * FROM devices WHERE revoked_at IS NULL ORDER BY user_id, created_at")
            .fetch_all(state.db.pool())
            .await?
    } else {
        sqlx::query(
            "SELECT * FROM devices WHERE user_id = $1 AND revoked_at IS NULL ORDER BY created_at",
        )
        .bind(&caller.user_id)
        .fetch_all(state.db.pool())
        .await?
    };
    Ok(Json(
        rows.iter()
            .map(|r| device_from_row(r, caller.device_id.as_deref()))
            .collect(),
    ))
}

async fn revoke_device(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> Result<StatusCode> {
    caller.require(TokenScope::Write)?;
    let owner: Option<String> =
        sqlx::query_scalar("SELECT user_id FROM devices WHERE id = $1 AND revoked_at IS NULL")
            .bind(&id)
            .fetch_optional(state.db.pool())
            .await?;
    let owner = owner.ok_or_else(|| Error::not_found("device"))?;
    if owner != caller.user_id {
        caller.require_admin()?;
    }
    sqlx::query("UPDATE devices SET revoked_at = $1 WHERE id = $2")
        .bind(now_ms())
        .bind(&id)
        .execute(state.db.pool())
        .await?;
    state.events.send(Audience::User(owner), Event::Devices);
    Ok(StatusCode::NO_CONTENT)
}

async fn list_users(State(state): State<AppState>, caller: Caller) -> Result<Json<Vec<User>>> {
    caller.require_admin()?;
    let rows = sqlx::query(
        "SELECT id, name, email, role, quota_bytes, identity_public_key, disabled, created_at
         FROM users ORDER BY created_at",
    )
    .fetch_all(state.db.pool())
    .await?;
    let mut users = Vec::with_capacity(rows.len());
    for row in &rows {
        users.push(user_from_row(&state, row).await?);
    }
    Ok(Json(users))
}

async fn update_user(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
    Json(body): Json<UpdateUser>,
) -> Result<Json<User>> {
    caller.require_admin()?;
    let target = load_user(&state, &id).await?;
    if target.role == UserRole::Owner && (body.role.is_some() || body.disabled == Some(true)) {
        return Err(Error::forbidden("The owner's role cannot change."));
    }
    if body.role == Some(UserRole::Owner) {
        return Err(Error::bad_request("A server has one owner."));
    }
    apply_user_update(&state, &id, body).await?;
    if load_user(&state, &id).await?.disabled {
        sqlx::query("UPDATE devices SET revoked_at = $1 WHERE user_id = $2 AND revoked_at IS NULL")
            .bind(now_ms())
            .bind(&id)
            .execute(state.db.pool())
            .await?;
    }
    Ok(Json(load_user(&state, &id).await?))
}

async fn delete_user(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> Result<StatusCode> {
    // Anyone may leave a server with their data; removing others takes an admin.
    if caller.user_id != id {
        caller.require_admin()?;
    }
    let target = load_user(&state, &id).await?;
    if target.role == UserRole::Owner {
        return Err(Error::forbidden("The owner cannot be removed."));
    }
    super::spaces::remove_user_everywhere(&state, &id).await?;
    let now = now_ms();
    sqlx::query("UPDATE devices SET revoked_at = $1 WHERE user_id = $2 AND revoked_at IS NULL")
        .bind(now)
        .bind(&id)
        .execute(state.db.pool())
        .await?;
    sqlx::query("UPDATE api_tokens SET revoked_at = $1 WHERE user_id = $2 AND revoked_at IS NULL")
        .bind(now)
        .bind(&id)
        .execute(state.db.pool())
        .await?;
    sqlx::query("UPDATE users SET disabled = 1 WHERE id = $1")
        .bind(&id)
        .execute(state.db.pool())
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

fn token_from_row(row: &sqlx::any::AnyRow) -> ApiToken {
    let scopes: String = row.get("scopes");
    ApiToken {
        id: row.get("id"),
        name: row.get("name"),
        scopes: serde_json::from_str(&scopes).unwrap_or_default(),
        created_at: row.get("created_at"),
        last_used_at: row.get("last_used_at"),
        expires_at: row.get("expires_at"),
    }
}

async fn list_tokens(State(state): State<AppState>, caller: Caller) -> Result<Json<Vec<ApiToken>>> {
    caller.require(TokenScope::Read)?;
    let rows = sqlx::query(
        "SELECT * FROM api_tokens WHERE user_id = $1 AND client_id IS NULL AND revoked_at IS NULL
         ORDER BY created_at",
    )
    .bind(&caller.user_id)
    .fetch_all(state.db.pool())
    .await?;
    Ok(Json(rows.iter().map(token_from_row).collect()))
}

async fn create_token(
    State(state): State<AppState>,
    caller: Caller,
    Json(body): Json<CreateApiToken>,
) -> Result<Json<CreatedApiToken>> {
    if caller.kind != auth::TokenKind::Device {
        return Err(Error::forbidden("Create tokens from a paired device."));
    }
    if body.scopes.is_empty() {
        return Err(Error::bad_request("Pick what the token may do."));
    }
    if body.scopes.contains(&TokenScope::Admin) && !caller.is_admin() {
        return Err(Error::forbidden("Only admins can make admin tokens."));
    }
    let token = new_secret(PERSONAL_TOKEN_PREFIX);
    let id = new_id();
    let now = now_ms();
    sqlx::query(
        "INSERT INTO api_tokens (id, user_id, name, token_hash, scopes, created_at, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(&id)
    .bind(&caller.user_id)
    .bind(body.name.trim())
    .bind(sha256_hex(&token))
    .bind(serde_json::to_string(&body.scopes)?)
    .bind(now)
    .bind(body.expires_at)
    .execute(state.db.pool())
    .await?;
    Ok(Json(CreatedApiToken {
        token,
        info: ApiToken {
            id,
            name: body.name.trim().into(),
            scopes: body.scopes,
            created_at: now,
            last_used_at: None,
            expires_at: body.expires_at,
        },
    }))
}

async fn revoke_token(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> Result<StatusCode> {
    caller.require(TokenScope::Write)?;
    let result = sqlx::query(
        "UPDATE api_tokens SET revoked_at = $1 WHERE id = $2 AND user_id = $3 AND revoked_at IS NULL",
    )
    .bind(now_ms())
    .bind(&id)
    .bind(&caller.user_id)
    .execute(state.db.pool())
    .await?;
    if result.rows_affected() == 0 {
        return Err(Error::not_found("token"));
    }
    Ok(StatusCode::NO_CONTENT)
}
