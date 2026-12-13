//! What differs between the self-hosted server and Librelog Cloud: quotas,
//! limits and who may do what. The core asks; each binary answers.

use anlg_server_protocol::{JobKind, PrivacyStatement, ServerKind};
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

    /// Bytes the user may keep on the server; `None` is no limit.
    async fn storage_quota(&self, state: &AppState, user_id: &str) -> Result<Option<i64>>;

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
        let used = used_bytes(state, user_id).await?;
        if used + extra > quota {
            return Err(Error::quota(format!(
                "This needs {extra} bytes and {} of the {quota} bytes allowed are free.",
                (quota - used).max(0)
            )));
        }
    }
    Ok(())
}
