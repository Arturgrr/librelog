//! Who is calling: paired devices, personal tokens and MCP clients.
//!
//! Every secret is stored as its SHA-256 only. Revoking a device or a token
//! takes effect on the next request, since each request looks it up.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anlg_server_protocol::{Device, SpaceRole, TokenScope, User, UserRole, enum_str, parse_enum};
use axum::extract::{ConnectInfo, FromRequestParts};
use axum::http::request::Parts;
use sqlx::Row;

use crate::util::{new_id, new_secret, normalize_code, now_ms, sha256_hex};
use crate::{AppState, Error, Result};

pub const DEVICE_TOKEN_PREFIX: &str = "lld";
pub const PERSONAL_TOKEN_PREFIX: &str = "llp";
pub const OAUTH_TOKEN_PREFIX: &str = "llo";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenKind {
    Device,
    Personal,
    OAuth { client_id: String },
}

/// The authenticated caller of a request.
#[derive(Debug, Clone)]
pub struct Caller {
    pub user_id: String,
    pub role: UserRole,
    pub device_id: Option<String>,
    pub token_id: Option<String>,
    pub scopes: Vec<TokenScope>,
    pub kind: TokenKind,
}

impl Caller {
    pub fn has(&self, scope: TokenScope) -> bool {
        self.scopes.iter().any(|s| s.covers(scope))
    }

    pub fn require(&self, scope: TokenScope) -> Result<()> {
        if self.has(scope) {
            Ok(())
        } else {
            Err(Error::forbidden(format!(
                "This token cannot {}.",
                match scope {
                    TokenScope::Read => "read",
                    TokenScope::Write => "make changes",
                    TokenScope::Mcp => "use MCP",
                    TokenScope::Admin => "manage the server",
                }
            )))
        }
    }

    pub fn is_admin(&self) -> bool {
        matches!(self.role, UserRole::Owner | UserRole::Admin)
    }

    /// Server administration: an owner or admin on one of their devices.
    pub fn require_admin(&self) -> Result<()> {
        let allowed = self.is_admin()
            && match self.kind {
                TokenKind::Device => true,
                _ => self.has(TokenScope::Admin),
            };
        if allowed {
            Ok(())
        } else {
            Err(Error::forbidden(
                "Only the server's owner or an admin can do this.",
            ))
        }
    }
}

fn bearer(parts: &Parts) -> Option<String> {
    let header = parts
        .headers
        .get(http::header::AUTHORIZATION)?
        .to_str()
        .ok()?;
    let token = header
        .strip_prefix("Bearer ")
        .or_else(|| header.strip_prefix("bearer "))?;
    Some(token.trim().to_string())
}

impl FromRequestParts<AppState> for Caller {
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self> {
        if let Some(caller) = parts.extensions.get::<Caller>() {
            return Ok(caller.clone());
        }
        let token = bearer(parts).ok_or_else(Error::unauthorized)?;
        let caller = resolve_for_api(state, &token)
            .await?
            .ok_or_else(Error::unauthorized)?;
        parts.extensions.insert(caller.clone());
        Ok(caller)
    }
}

/// An optional caller: public pages and pairing accept anyone.
pub struct MaybeCaller(pub Option<Caller>);

impl FromRequestParts<AppState> for MaybeCaller {
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self> {
        match bearer(parts) {
            Some(token) => Ok(Self(resolve_for_api(state, &token).await?)),
            None => Ok(Self(None)),
        }
    }
}

/// The caller of anything but `/mcp`. An agent's token stops here: only the
/// MCP tools apply what the person let that agent read.
pub async fn resolve_for_api(state: &AppState, token: &str) -> Result<Option<Caller>> {
    let caller = resolve(state, token).await?;
    if let Some(caller) = &caller
        && matches!(caller.kind, TokenKind::OAuth { .. })
    {
        return Err(Error::forbidden(
            "This token is an agent's: it works only with MCP.",
        ));
    }
    Ok(caller)
}

pub async fn resolve(state: &AppState, token: &str) -> Result<Option<Caller>> {
    let hash = sha256_hex(token);
    let now = now_ms();
    if token.starts_with(DEVICE_TOKEN_PREFIX) {
        let row = sqlx::query(
            "SELECT d.id, d.user_id, d.last_seen_at, u.role FROM devices d
             JOIN users u ON u.id = d.user_id
             WHERE d.token_hash = $1 AND d.revoked_at IS NULL AND u.disabled = 0",
        )
        .bind(&hash)
        .fetch_optional(state.db.pool())
        .await?;
        let Some(row) = row else { return Ok(None) };
        let device_id: String = row.get("id");
        let last_seen: Option<i64> = row.get("last_seen_at");
        if last_seen.is_none_or(|seen| now - seen > 60_000) {
            sqlx::query("UPDATE devices SET last_seen_at = $1 WHERE id = $2")
                .bind(now)
                .bind(&device_id)
                .execute(state.db.pool())
                .await?;
        }
        let role: String = row.get("role");
        return Ok(Some(Caller {
            user_id: row.get("user_id"),
            role: parse_enum(&role).unwrap_or(UserRole::Member),
            device_id: Some(device_id),
            token_id: None,
            scopes: vec![TokenScope::Write, TokenScope::Mcp],
            kind: TokenKind::Device,
        }));
    }

    let row = sqlx::query(
        "SELECT t.id, t.user_id, t.scopes, t.client_id, t.last_used_at, u.role FROM api_tokens t
         JOIN users u ON u.id = t.user_id
         WHERE t.token_hash = $1 AND t.revoked_at IS NULL AND u.disabled = 0
           AND (t.expires_at IS NULL OR t.expires_at > $2)",
    )
    .bind(&hash)
    .bind(now)
    .fetch_optional(state.db.pool())
    .await?;
    let Some(row) = row else { return Ok(None) };
    let token_id: String = row.get("id");
    let last_used: Option<i64> = row.get("last_used_at");
    if last_used.is_none_or(|used| now - used > 60_000) {
        sqlx::query("UPDATE api_tokens SET last_used_at = $1 WHERE id = $2")
            .bind(now)
            .bind(&token_id)
            .execute(state.db.pool())
            .await?;
    }
    let scopes: String = row.get("scopes");
    let role: String = row.get("role");
    let client_id: Option<String> = row.get("client_id");
    Ok(Some(Caller {
        user_id: row.get("user_id"),
        role: parse_enum(&role).unwrap_or(UserRole::Member),
        device_id: None,
        token_id: Some(token_id),
        scopes: serde_json::from_str(&scopes).unwrap_or_default(),
        kind: match client_id {
            Some(client_id) => TokenKind::OAuth { client_id },
            None => TokenKind::Personal,
        },
    }))
}

/// The caller's address, honoring `X-Forwarded-For` only behind a trusted proxy.
pub fn client_ip(state: &AppState, parts: &Parts) -> Option<IpAddr> {
    if state.config.trust_proxy
        && let Some(forwarded) = parts
            .headers
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(',').next())
            .and_then(|v| v.trim().parse().ok())
    {
        return Some(forwarded);
    }
    parts
        .extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map(|info| info.0.ip())
}

/// LAN, loopback and Tailscale's 100.64.0.0/10.
pub fn is_private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || (a == 100 && (64..128).contains(&b))
        }
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || (v6.segments()[0] & 0xfe00) == 0xfc00
                || (v6.segments()[0] & 0xffc0) == 0xfe80
                || v6
                    .to_ipv4_mapped()
                    .is_some_and(|v4| is_private(IpAddr::V4(v4)))
        }
    }
}

/// A small fixed-window limiter for pairing, sign-in and public forms.
#[derive(Default)]
pub struct RateLimiter {
    hits: Mutex<HashMap<String, (Instant, u32)>>,
}

impl RateLimiter {
    pub fn check(&self, key: &str, max: u32, window: Duration) -> Result<()> {
        let mut hits = self.hits.lock().unwrap_or_else(|p| p.into_inner());
        let now = Instant::now();
        if hits.len() > 10_000 {
            hits.retain(|_, (start, _)| now.duration_since(*start) < window);
        }
        let entry = hits.entry(key.to_string()).or_insert((now, 0));
        if now.duration_since(entry.0) >= window {
            *entry = (now, 0);
        }
        entry.1 += 1;
        if entry.1 > max {
            return Err(Error::too_many(
                "Too many attempts. Wait a minute and try again.",
            ));
        }
        Ok(())
    }
}

pub async fn load_user(state: &AppState, user_id: &str) -> Result<User> {
    let row = sqlx::query(
        "SELECT id, name, email, role, quota_bytes, identity_public_key, disabled, created_at
         FROM users WHERE id = $1",
    )
    .bind(user_id)
    .fetch_optional(state.db.pool())
    .await?
    .ok_or_else(|| Error::not_found("user"))?;
    user_from_row(state, &row).await
}

pub async fn user_from_row(state: &AppState, row: &sqlx::any::AnyRow) -> Result<User> {
    let id: String = row.get("id");
    let role: String = row.get("role");
    let disabled: i64 = row.get("disabled");
    let quota = state.policy.storage_quota(state, &id).await?;
    Ok(User {
        used_bytes: crate::policy::used_bytes(state, &id).await?,
        id,
        name: row.get("name"),
        email: row.get("email"),
        role: parse_enum(&role).unwrap_or(UserRole::Member),
        quota_bytes: quota,
        identity_public_key: row.get("identity_public_key"),
        created_at: row.get("created_at"),
        disabled: disabled != 0,
    })
}

pub fn device_from_row(row: &sqlx::any::AnyRow, current: Option<&str>) -> Device {
    let id: String = row.get("id");
    Device {
        current: current == Some(id.as_str()),
        id,
        user_id: row.get("user_id"),
        name: row.get("name"),
        platform: row.get("platform"),
        public_key: row.get("public_key"),
        created_at: row.get("created_at"),
        last_seen_at: row.get("last_seen_at"),
    }
}

pub async fn create_user(
    state: &AppState,
    name: &str,
    email: Option<&str>,
    role: UserRole,
    quota_bytes: Option<i64>,
) -> Result<String> {
    let id = new_id();
    sqlx::query(
        "INSERT INTO users (id, name, email, role, quota_bytes, created_at)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(&id)
    .bind(name.trim())
    .bind(email)
    .bind(enum_str(&role))
    .bind(quota_bytes)
    .bind(now_ms())
    .execute(state.db.pool())
    .await?;
    Ok(id)
}

/// Registers a device for a user and returns its token, shown once.
pub async fn create_device(
    state: &AppState,
    user_id: &str,
    name: &str,
    platform: &str,
    public_key: Option<&str>,
) -> Result<(String, Device)> {
    state.policy.check_new_device(state, user_id).await?;
    let token = new_secret(DEVICE_TOKEN_PREFIX);
    let id = new_id();
    let now = now_ms();
    sqlx::query(
        "INSERT INTO devices (id, user_id, name, platform, public_key, token_hash, created_at, last_seen_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $7)",
    )
    .bind(&id)
    .bind(user_id)
    .bind(name.trim())
    .bind(platform)
    .bind(public_key)
    .bind(sha256_hex(&token))
    .bind(now)
    .execute(state.db.pool())
    .await?;
    let device = Device {
        id: id.clone(),
        user_id: user_id.into(),
        name: name.trim().into(),
        platform: platform.into(),
        public_key: public_key.map(str::to_string),
        created_at: now,
        last_seen_at: Some(now),
        current: true,
    };
    Ok((token, device))
}

pub const PAIRING_CODE_TTL_MS: i64 = 15 * 60 * 1000;
pub const OWNER_CODE_TTL_MS: i64 = 24 * 60 * 60 * 1000;

/// A pairing code: for another device of `user_id`, or for a new person.
pub async fn create_pairing_code(
    state: &AppState,
    user_id: Option<&str>,
    new_user_role: Option<UserRole>,
    quota_bytes: Option<i64>,
    created_by: Option<&str>,
    ttl_ms: i64,
) -> Result<(String, i64)> {
    let code = crate::util::human_code(8);
    let expires_at = now_ms() + ttl_ms;
    sqlx::query(
        "INSERT INTO pairing_codes (code_hash, user_id, new_user_role, quota_bytes, created_by, created_at, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(sha256_hex(normalize_code(&code)))
    .bind(user_id)
    .bind(new_user_role.map(|r| enum_str(&r)))
    .bind(quota_bytes)
    .bind(created_by)
    .bind(now_ms())
    .bind(expires_at)
    .execute(state.db.pool())
    .await?;
    Ok((code, expires_at))
}

pub async fn has_owner(state: &AppState) -> Result<bool> {
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE role = 'owner'")
        .fetch_one(state.db.pool())
        .await?;
    Ok(count > 0)
}

/// On a server nobody owns yet, a code that pairs the first device as owner.
/// It is logged and written to `pairing-code.txt` in the data folder.
pub async fn ensure_owner_code(state: &AppState) -> Result<Option<String>> {
    if has_owner(state).await? {
        let _ = tokio::fs::remove_file(state.config.data_dir.join("pairing-code.txt")).await;
        return Ok(None);
    }
    sqlx::query("DELETE FROM pairing_codes WHERE new_user_role = 'owner'")
        .execute(state.db.pool())
        .await?;
    let (code, _) = create_pairing_code(
        state,
        None,
        Some(UserRole::Owner),
        None,
        None,
        OWNER_CODE_TTL_MS,
    )
    .await?;
    let _ = tokio::fs::create_dir_all(&state.config.data_dir).await;
    let _ = tokio::fs::write(state.config.data_dir.join("pairing-code.txt"), &code).await;
    Ok(Some(code))
}

/// What a pairing code unlocks once checked and spent.
pub enum Redeemed {
    Device {
        user_id: String,
    },
    NewUser {
        role: UserRole,
        quota_bytes: Option<i64>,
    },
}

pub async fn redeem_pairing_code(state: &AppState, code: &str) -> Result<Redeemed> {
    let hash = sha256_hex(normalize_code(code));
    let now = now_ms();
    let row = sqlx::query(
        "UPDATE pairing_codes SET used_at = $1
         WHERE code_hash = $2 AND used_at IS NULL AND expires_at > $1
         RETURNING user_id, new_user_role, quota_bytes",
    )
    .bind(now)
    .bind(&hash)
    .fetch_optional(state.db.pool())
    .await?
    .ok_or_else(|| {
        Error::new(
            http::StatusCode::BAD_REQUEST,
            "invalid_code",
            "This pairing code is wrong, expired or already used.",
        )
    })?;
    let user_id: Option<String> = row.get("user_id");
    let role: Option<String> = row.get("new_user_role");
    match (user_id, role) {
        (Some(user_id), _) => Ok(Redeemed::Device { user_id }),
        (None, Some(role)) => {
            let role = parse_enum(&role).unwrap_or(UserRole::Member);
            if role == UserRole::Owner && has_owner(state).await? {
                return Err(Error::conflict("This server already has an owner."));
            }
            Ok(Redeemed::NewUser {
                role,
                quota_bytes: row.get("quota_bytes"),
            })
        }
        (None, None) => Err(Error::bad_request("This pairing code is not valid.")),
    }
}

/// The caller's role in a space, or 404 when they are not in it.
pub async fn space_role(state: &AppState, caller: &Caller, space_id: &str) -> Result<SpaceRole> {
    let role: Option<String> = sqlx::query_scalar(
        "SELECT m.role FROM space_members m JOIN spaces s ON s.id = m.space_id
         WHERE m.space_id = $1 AND m.user_id = $2 AND s.deleted_at IS NULL",
    )
    .bind(space_id)
    .bind(&caller.user_id)
    .fetch_optional(state.db.pool())
    .await?;
    role.and_then(|r| parse_enum(&r))
        .ok_or_else(|| Error::not_found("space"))
}

pub async fn require_space_write(
    state: &AppState,
    caller: &Caller,
    space_id: &str,
) -> Result<SpaceRole> {
    caller.require(TokenScope::Write)?;
    let role = space_role(state, caller, space_id).await?;
    if !role.can_write() {
        return Err(Error::forbidden(
            "Your role in this space can only read it.",
        ));
    }
    Ok(role)
}

pub async fn require_space_manage(
    state: &AppState,
    caller: &Caller,
    space_id: &str,
) -> Result<SpaceRole> {
    caller.require(TokenScope::Write)?;
    let role = space_role(state, caller, space_id).await?;
    if !role.can_manage() {
        return Err(Error::forbidden(
            "Only the space's owner or an admin can do this.",
        ));
    }
    Ok(role)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tailscale_and_lan_addresses_are_private() {
        for ip in [
            "100.101.1.2",
            "192.168.1.5",
            "10.0.0.1",
            "127.0.0.1",
            "::1",
            "fd7a:115c:a1e0::1",
        ] {
            assert!(is_private(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["8.8.8.8", "100.128.0.1", "2606:4700::1111"] {
            assert!(!is_private(ip.parse().unwrap()), "{ip}");
        }
    }
}
