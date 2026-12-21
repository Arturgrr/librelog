//! What only Librelog Cloud has: sign-in by e-mail, custom domains for public links, and moderation by the operator.

use std::time::Duration;

use anlg_server_core::auth::{Caller, create_device, create_user, load_user};
use anlg_server_core::events::Audience;
use anlg_server_core::util::{constant_eq, hex, now_ms, random_bytes, sha256_hex};
use anlg_server_core::{AppState, Error, Result};
use anlg_server_protocol::{
    CustomDomain, Event, PairResponse, ReportStatus, SetCustomDomain, StartLogin, TokenScope,
    UserRole, VerifyLogin, parse_enum,
};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::Value;

use crate::policy;

type DomainRow = (String, String, i64, Option<String>, Option<String>);

const LOGIN_TTL_MS: i64 = 10 * 60 * 1000;
const LOGIN_MAX_ATTEMPTS: i64 = 5;

/// Settings only the cloud has, read once at start.
#[derive(Clone, Default)]
pub struct CloudConfig {
    pub billing: crate::billing::BillingConfig,
    /// Where the browser lands when there is no payment page to open.
    pub billing_return_url: String,
    /// The host custom domains point a CNAME at.
    pub links_host: String,
    pub admin_token: Option<String>,
}

#[derive(Clone)]
pub struct Cloud {
    pub state: AppState,
    pub config: CloudConfig,
}

pub fn router(cloud: Cloud) -> Router {
    Router::new()
        .route("/v1/cloud/login", post(start_login))
        .route("/v1/cloud/login/verify", post(verify_login))
        .merge(crate::billing::router())
        .route(
            "/v1/cloud/domain",
            get(get_domain).put(set_domain).delete(delete_domain),
        )
        .route("/v1/cloud/domain/verify", post(verify_domain))
        .route("/internal/tls-allowed", get(tls_allowed))
        .route("/admin/v1/reports", get(admin_reports))
        .route("/admin/v1/reports/{id}", post(admin_resolve))
        .route(
            "/admin/v1/publications/{id}/take-down",
            post(admin_take_down),
        )
        .route("/admin/v1/users/{id}/disable", post(admin_disable))
        .with_state(cloud)
}

pub async fn caller(cloud: &Cloud, headers: &HeaderMap) -> Result<Caller> {
    let token = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .ok_or_else(Error::unauthorized)?;
    anlg_server_core::auth::resolve_for_api(&cloud.state, token.trim())
        .await?
        .ok_or_else(Error::unauthorized)
}

fn normalize_email(email: &str) -> Result<String> {
    let email = email.trim().to_ascii_lowercase();
    let valid = email.len() <= 254
        && email
            .split_once('@')
            .is_some_and(|(user, domain)| !user.is_empty() && domain.contains('.'));
    if valid {
        Ok(email)
    } else {
        Err(Error::bad_request("Enter a valid e-mail address."))
    }
}

fn six_digits() -> String {
    let bytes = random_bytes::<4>();
    format!("{:06}", u32::from_le_bytes(bytes) % 1_000_000)
}

async fn start_login(
    State(cloud): State<Cloud>,
    Json(body): Json<StartLogin>,
) -> Result<StatusCode> {
    let email = normalize_email(&body.email)?;
    cloud
        .state
        .limiter
        .check(&format!("login:{email}"), 5, Duration::from_secs(15 * 60))?;
    let mailer = cloud
        .state
        .mailer
        .clone()
        .ok_or_else(|| Error::unavailable("E-mail is not set up on this server."))?;
    let code = six_digits();
    sqlx::query(
        "INSERT INTO login_codes (email, code_hash, attempts, expires_at) VALUES ($1, $2, 0, $3)
         ON CONFLICT (email) DO UPDATE SET code_hash = $2, attempts = 0, expires_at = $3",
    )
    .bind(&email)
    .bind(sha256_hex(format!("{email}:{code}")))
    .bind(now_ms() + LOGIN_TTL_MS)
    .execute(cloud.state.db.pool())
    .await?;
    let body = format!(
        "Your Librelog sign-in code is {code}. It works for 10 minutes.\n\n\
         Seu código para entrar no Librelog é {code}. Ele vale por 10 minutos.\n\n\
         If you did not ask for it, ignore this e-mail. / Se não foi você, ignore este e-mail."
    );
    mailer
        .send(&email, &format!("Librelog: {code}"), &body)
        .await
        .map_err(|error| {
            tracing::warn!(%error, "the sign-in e-mail failed");
            Error::unavailable("The e-mail could not be sent. Try again in a minute.")
        })?;
    Ok(StatusCode::NO_CONTENT)
}

async fn verify_login(
    State(cloud): State<Cloud>,
    Json(body): Json<VerifyLogin>,
) -> Result<Json<PairResponse>> {
    let state = &cloud.state;
    let email = normalize_email(&body.email)?;
    let row: Option<(String, i64, i64)> = sqlx::query_as(
        "UPDATE login_codes SET attempts = attempts + 1 WHERE email = $1
         RETURNING code_hash, attempts, expires_at",
    )
    .bind(&email)
    .fetch_optional(state.db.pool())
    .await?;
    let Some((hash, attempts, expires_at)) = row else {
        return Err(Error::bad_request("Ask for a new code."));
    };
    let given = sha256_hex(format!("{email}:{}", body.code.trim()));
    if attempts > LOGIN_MAX_ATTEMPTS || expires_at < now_ms() {
        return Err(Error::bad_request("This code expired. Ask for a new one."));
    }
    if !constant_eq(given.as_bytes(), hash.as_bytes()) {
        return Err(Error::bad_request("The code is wrong."));
    }
    sqlx::query("DELETE FROM login_codes WHERE email = $1")
        .bind(&email)
        .execute(state.db.pool())
        .await?;
    let existing: Option<(String, i64)> =
        sqlx::query_as("SELECT id, disabled FROM users WHERE email = $1")
            .bind(&email)
            .fetch_optional(state.db.pool())
            .await?;
    let user_id = match existing {
        Some((_, 1)) => return Err(Error::forbidden("This account is suspended.")),
        Some((id, _)) => id,
        None => {
            let name = email.split('@').next().unwrap_or("Librelog").to_string();
            create_user(state, &name, Some(&email), UserRole::Member, None).await?
        }
    };
    let (token, device) = create_device(
        state,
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
        user: load_user(state, &user_id).await?,
        server: anlg_server_core::routes::info::server_info(state).await?,
    }))
}

fn domain_view(
    cloud: &Cloud,
    domain: String,
    token: String,
    verified: bool,
    name: Option<String>,
    color: Option<String>,
) -> CustomDomain {
    CustomDomain {
        verification_record: format!(
            "{domain} CNAME {}  (then check: http://{domain}/.well-known/librelog-domain/{token})",
            cloud.config.links_host
        ),
        domain,
        verified,
        brand_name: name,
        brand_color: color,
    }
}

async fn get_domain(
    State(cloud): State<Cloud>,
    headers: HeaderMap,
) -> Result<Json<Option<CustomDomain>>> {
    let caller = caller(&cloud, &headers).await?;
    let row: Option<DomainRow> = sqlx::query_as(
        "SELECT domain, token, verified, brand_name, brand_color FROM custom_domains WHERE user_id = $1",
    )
    .bind(&caller.user_id)
    .fetch_optional(cloud.state.db.pool())
    .await?;
    Ok(Json(row.map(|(domain, token, verified, name, color)| {
        domain_view(&cloud, domain, token, verified == 1, name, color)
    })))
}

fn valid_domain(domain: &str) -> bool {
    domain.len() <= 253
        && domain.contains('.')
        && domain.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
}

fn valid_color(color: &str) -> bool {
    color.len() == 7 && color.starts_with('#') && color[1..].chars().all(|c| c.is_ascii_hexdigit())
}

async fn set_domain(
    State(cloud): State<Cloud>,
    headers: HeaderMap,
    Json(body): Json<SetCustomDomain>,
) -> Result<Json<CustomDomain>> {
    let caller = caller(&cloud, &headers).await?;
    caller.require(TokenScope::Write)?;
    if !policy::plan(&cloud.state, &caller.user_id)
        .await?
        .is_some_and(|plan| policy::limits(plan).custom_domain)
    {
        return Err(Error::quota(
            "Custom domains come with the Personal and Team plans.",
        ));
    }
    let domain = body
        .domain
        .trim()
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if !valid_domain(&domain) || domain.ends_with(&cloud.config.links_host) {
        return Err(Error::bad_request(
            "Enter a domain such as links.example.com.",
        ));
    }
    if body.brand_color.as_deref().is_some_and(|c| !valid_color(c)) {
        return Err(Error::bad_request("Use a color such as #1f2937."));
    }
    let brand_name: Option<String> = body
        .brand_name
        .map(|n| n.trim().chars().take(60).collect())
        .filter(|n: &String| !n.is_empty());
    let token = hex(&random_bytes::<16>());
    let saved = sqlx::query(
        "INSERT INTO custom_domains (user_id, domain, token, verified, brand_name, brand_color)
         VALUES ($1, $2, $3, 0, $4, $5)
         ON CONFLICT (user_id) DO UPDATE SET domain = $2, token = $3, verified = 0, brand_name = $4, brand_color = $5",
    )
    .bind(&caller.user_id)
    .bind(&domain)
    .bind(&token)
    .bind(&brand_name)
    .bind(&body.brand_color)
    .execute(cloud.state.db.pool())
    .await;
    match saved {
        Ok(_) => {}
        Err(error) if anlg_server_core::db::is_unique_violation(&error) => {
            return Err(Error::conflict("Another account uses this domain."));
        }
        Err(error) => return Err(error.into()),
    }
    Ok(Json(domain_view(
        &cloud,
        domain,
        token,
        false,
        brand_name,
        body.brand_color,
    )))
}

async fn delete_domain(State(cloud): State<Cloud>, headers: HeaderMap) -> Result<StatusCode> {
    let caller = caller(&cloud, &headers).await?;
    caller.require(TokenScope::Write)?;
    sqlx::query("DELETE FROM custom_domains WHERE user_id = $1")
        .bind(&caller.user_id)
        .execute(cloud.state.db.pool())
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Fetches the domain's check address: when it answers with the token, the
/// CNAME points here and the domain is the caller's.
async fn verify_domain(
    State(cloud): State<Cloud>,
    headers: HeaderMap,
) -> Result<Json<CustomDomain>> {
    let caller = caller(&cloud, &headers).await?;
    let (domain, token, name, color): (String, String, Option<String>, Option<String>) =
        sqlx::query_as(
            "SELECT domain, token, brand_name, brand_color FROM custom_domains WHERE user_id = $1",
        )
        .bind(&caller.user_id)
        .fetch_optional(cloud.state.db.pool())
        .await?
        .ok_or_else(|| Error::not_found("domain"))?;
    let answer = cloud
        .state
        .http
        .get(format!(
            "http://{domain}/.well-known/librelog-domain/{token}"
        ))
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .ok()
        .filter(|r| r.status().is_success());
    let verified = match answer {
        Some(response) => response.text().await.is_ok_and(|text| text.trim() == token),
        None => false,
    };
    if verified {
        sqlx::query("UPDATE custom_domains SET verified = 1 WHERE user_id = $1")
            .bind(&caller.user_id)
            .execute(cloud.state.db.pool())
            .await?;
    }
    Ok(Json(domain_view(
        &cloud, domain, token, verified, name, color,
    )))
}

#[derive(Deserialize)]
struct AskQuery {
    domain: String,
}

/// Caddy's on-demand TLS asks here before getting a certificate for a host,
/// so certificates are only issued for domains an account claimed.
async fn tls_allowed(State(cloud): State<Cloud>, Query(query): Query<AskQuery>) -> StatusCode {
    let domain = query.domain.to_ascii_lowercase();
    let known: Option<String> =
        sqlx::query_scalar("SELECT domain FROM custom_domains WHERE domain = $1")
            .bind(&domain)
            .fetch_optional(cloud.state.db.pool())
            .await
            .ok()
            .flatten();
    if known.is_some() {
        StatusCode::OK
    } else {
        StatusCode::NOT_FOUND
    }
}

fn require_operator(cloud: &Cloud, headers: &HeaderMap) -> Result<()> {
    let Some(expected) = cloud.config.admin_token.as_deref() else {
        return Err(Error::not_found("page"));
    };
    let given = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or_default();
    if constant_eq(
        sha256_hex(given).as_bytes(),
        sha256_hex(expected).as_bytes(),
    ) {
        Ok(())
    } else {
        Err(Error::unauthorized())
    }
}

async fn admin_reports(State(cloud): State<Cloud>, headers: HeaderMap) -> Result<Json<Value>> {
    require_operator(&cloud, &headers)?;
    let rows: Vec<(String, String, String, Option<String>, String, i64)> = sqlx::query_as(
        "SELECT r.id, r.publication_id, r.reason, r.details, r.status, r.created_at
         FROM reports r WHERE r.status = 'open' ORDER BY r.created_at",
    )
    .fetch_all(cloud.state.db.pool())
    .await?;
    Ok(Json(Value::Array(
        rows.into_iter()
            .map(
                |(id, publication_id, reason, details, status, created_at)| {
                    serde_json::json!({
                        "id": id, "publicationId": publication_id, "reason": reason,
                        "details": details, "status": status, "createdAt": created_at,
                    })
                },
            )
            .collect(),
    )))
}

#[derive(Deserialize)]
struct ResolveBody {
    status: String,
}

async fn admin_resolve(
    State(cloud): State<Cloud>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<ResolveBody>,
) -> Result<Json<anlg_server_protocol::Report>> {
    require_operator(&cloud, &headers)?;
    let status: ReportStatus =
        parse_enum(&body.status).ok_or_else(|| Error::bad_request("unknown status"))?;
    Ok(Json(
        anlg_server_core::publish::resolve(&cloud.state, &id, status).await?,
    ))
}

async fn admin_take_down(
    State(cloud): State<Cloud>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<StatusCode> {
    require_operator(&cloud, &headers)?;
    anlg_server_core::publish::take_down(&cloud.state, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn admin_disable(
    State(cloud): State<Cloud>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<StatusCode> {
    require_operator(&cloud, &headers)?;
    sqlx::query("UPDATE users SET disabled = 1 WHERE id = $1")
        .bind(&id)
        .execute(cloud.state.db.pool())
        .await?;
    sqlx::query(
        "UPDATE publications SET revoked_at = $1 WHERE user_id = $2 AND revoked_at IS NULL",
    )
    .bind(now_ms())
    .bind(&id)
    .execute(cloud.state.db.pool())
    .await?;
    Ok(StatusCode::NO_CONTENT)
}
