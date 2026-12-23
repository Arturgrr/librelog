//! What differs between the self-hosted server and Librelog Cloud: quotas,
//! limits and who may do what. The core asks; each binary answers.

use anlg_server_protocol::{AccountAccess, JobKind, PrivacyStatement, ServerKind};
use async_trait::async_trait;

use crate::{AppState, Error, Result};

/// A brand shown on the public pages of a custom domain.
#[derive(Debug, Clone)]
pub struct Branding {
    pub user_id: String,
    pub name: Option<String>,
    pub color: Option<String>,
}

#[async_trait]
pub trait Policy: Send + Sync + 'static {
    fn kind(&self) -> ServerKind;

    fn e2ee_default(&self) -> bool;

    fn privacy(&self, state: &AppState) -> PrivacyStatement;

    fn features(&self) -> Vec<String> {
        Vec::new()
    }

    /// What the account may do: everything, read and download only while a
    /// failed payment's grace period runs, or nothing but subscribing.
    async fn account_access(&self, _state: &AppState, _user_id: &str) -> Result<AccountAccess> {
        Ok(AccountAccess::Full)
    }

    /// Refuses a request the account's access does not cover.
    async fn check_access(&self, state: &AppState, user_id: &str, write: bool) -> Result<()> {
        match self.account_access(state, user_id).await? {
            AccountAccess::Full => Ok(()),
            AccountAccess::ReadOnly if !write => Ok(()),
            AccountAccess::ReadOnly => Err(Error::subscription(
                "The last payment failed: until it is paid, this account can read and download only.",
            )),
            AccountAccess::None => Err(Error::subscription(
                "Subscribe to a plan to use this server.",
            )),
        }
    }

    /// Bytes the user may keep on the server; `None` is no limit.
    async fn storage_quota(&self, state: &AppState, user_id: &str) -> Result<Option<i64>>;

    /// Bytes counted against [`Policy::storage_quota`]: the user's, and those of
    /// everyone else the same plan pays for.
    async fn storage_used(&self, state: &AppState, user_id: &str) -> Result<i64> {
        used_bytes(state, user_id).await
    }

    /// Refuses a new space the account's plan does not cover.
    async fn check_new_space(&self, _state: &AppState, _user_id: &str, _team: bool) -> Result<()> {
        Ok(())
    }

    /// Refuses a new device past the user's limit.
    async fn check_new_device(&self, _state: &AppState, _user_id: &str) -> Result<()> {
        Ok(())
    }

    /// Refuses a processing job the user's plan does not cover.
    async fn check_compute(&self, _state: &AppState, _user_id: &str, _kind: JobKind) -> Result<()> {
        Ok(())
    }

    async fn check_publication(
        &self,
        _state: &AppState,
        _user_id: &str,
        _size: Option<i64>,
    ) -> Result<()> {
        Ok(())
    }

    /// Refuses a member past the space owner's team size.
    async fn check_new_member(&self, _state: &AppState, _owner_id: &str) -> Result<()> {
        Ok(())
    }

    /// Lets webhooks and integrations call addresses on private networks: a
    /// homelab wants that, a shared service must not.
    fn allow_private_targets(&self) -> bool {
        true
    }

    /// Lets a destination write to a folder on the server's own disk.
    fn allow_server_folders(&self) -> bool {
        true
    }

    /// Checks a finished upload that will be published.
    async fn scan_publication(&self, _state: &AppState, _sha256: &str) -> Result<()> {
        Ok(())
    }

    /// The account a custom domain serves, when the host is one.
    async fn branding_for_host(&self, _state: &AppState, _host: &str) -> Option<Branding> {
        None
    }
}

/// The self-hosted server: the machine is the owner's, limits are the owner's.
pub struct SelfHosted;

#[async_trait]
impl Policy for SelfHosted {
    fn kind(&self) -> ServerKind {
        ServerKind::SelfHosted
    }

    fn e2ee_default(&self) -> bool {
        false
    }

    fn privacy(&self, state: &AppState) -> PrivacyStatement {
        PrivacyStatement {
            reads_plaintext_spaces: true,
            reads_encrypted_spaces: false,
            processing_location: match state.engine.executor_kind() {
                anlg_server_protocol::ExecutorKind::Local => "this server".into(),
                anlg_server_protocol::ExecutorKind::RunPod => {
                    "RunPod GPUs, sent from this server for each job".into()
                }
            },
            data_region: state.config.data_region.clone(),
        }
    }

    async fn storage_quota(&self, state: &AppState, user_id: &str) -> Result<Option<i64>> {
        let own: Option<Option<i64>> =
            sqlx::query_scalar("SELECT quota_bytes FROM users WHERE id = $1")
                .bind(user_id)
                .fetch_optional(state.db.pool())
                .await?;
        match own.flatten() {
            Some(quota) => Ok(Some(quota)),
            None => Ok(state.settings().await?.default_quota_bytes),
        }
    }
}

/// Bytes a user keeps on the server: files and published copies.
pub async fn used_bytes(state: &AppState, user_id: &str) -> Result<i64> {
    let files: i64 = sqlx::query_scalar(
        "SELECT CAST(COALESCE(SUM(size_bytes), 0) AS BIGINT) FROM files WHERE user_id = $1",
    )
    .bind(user_id)
    .fetch_one(state.db.pool())
    .await?;
    let published: i64 = sqlx::query_scalar(
        "SELECT CAST(COALESCE(SUM(size_bytes), 0) AS BIGINT) FROM publications
         WHERE user_id = $1 AND revoked_at IS NULL",
    )
    .bind(user_id)
    .fetch_one(state.db.pool())
    .await?;
    Ok(files + published)
}

pub async fn ensure_room(state: &AppState, user_id: &str, extra: i64) -> Result<()> {
    if let Some(quota) = state.policy.storage_quota(state, user_id).await? {
        let used = state.policy.storage_used(state, user_id).await?;
        if used + extra > quota {
            return Err(Error::quota(format!(
                "This needs {extra} bytes and {} of the {quota} bytes allowed are free.",
                (quota - used).max(0)
            )));
        }
    }
    Ok(())
}

/// Paths an account without a plan still reaches: signing in, its devices,
/// the server's description and subscribing.
fn ungated(path: &str) -> bool {
    const OPEN: &[&str] = &[
        "/healthz",
        "/v1/info",
        "/v1/status",
        "/v1/openapi.json",
        "/v1/pair",
        "/v1/me",
        "/v1/devices",
        // Joining a team is what gives a member access to its plan.
        "/v1/invitations/",
        "/v1/events",
        "/v1/cloud/",
        "/internal/",
        "/admin/",
        "/oauth/",
        "/.well-known/",
        "/mcp",
    ];
    if path.starts_with("/v1/files/") && path.ends_with("/signed") {
        return true;
    }
    OPEN.iter()
        .any(|p| path == p.trim_end_matches('/') || path.starts_with(p))
}

/// Applies [`Policy::check_access`] to every signed-in request: reads while
/// the account may read, writes while it may write. Deleting stays allowed so
/// a person can always clean up.
pub async fn access_gate(
    axum::extract::State(state): axum::extract::State<AppState>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    let path = request.uri().path().to_string();
    if ungated(&path) {
        return next.run(request).await;
    }
    let token = request
        .headers()
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| {
            v.strip_prefix("Bearer ")
                .or_else(|| v.strip_prefix("bearer "))
        })
        .map(|v| v.trim().to_string());
    let Some(token) = token else {
        return next.run(request).await;
    };
    let caller = match crate::auth::resolve(&state, &token).await {
        Ok(Some(caller)) => caller,
        _ => return next.run(request).await,
    };
    let method = request.method();
    let write = !(method == axum::http::Method::GET
        || method == axum::http::Method::HEAD
        || method == axum::http::Method::DELETE);
    if let Err(error) = state
        .policy
        .check_access(&state, &caller.user_id, write)
        .await
    {
        return error.into_response();
    }
    next.run(request).await
}
