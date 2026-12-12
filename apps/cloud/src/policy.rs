//! Librelog Cloud's rules: what each plan allows.

use std::collections::HashSet;

use anlg_server_core::policy::{Branding, Policy, used_bytes};
use anlg_server_core::{AppState, Error, Result};
use anlg_server_protocol::{JobKind, Plan, PlanLimits, PrivacyStatement, ServerKind, parse_enum};
use async_trait::async_trait;

const GB: i64 = 1024 * 1024 * 1024;
const MB: i64 = 1024 * 1024;

/// The limits of each plan. Prices live in Stripe; these are what the server enforces.
pub fn limits(plan: Plan) -> PlanLimits {
    match plan {
        Plan::Free => PlanLimits {
            storage_bytes: 2 * GB,
            devices: 2,
            gpu_minutes: 60,
            publications: 10,
            publication_bytes: 200 * MB,
            team_members: 0,
            custom_domain: false,
        },
        Plan::Personal => PlanLimits {
            storage_bytes: 100 * GB,
            devices: 10,
            gpu_minutes: 1_200,
            publications: 200,
            publication_bytes: 2 * GB,
            team_members: 5,
            custom_domain: true,
        },
        Plan::Team => PlanLimits {
            storage_bytes: 1_000 * GB,
            devices: 50,
            gpu_minutes: 6_000,
            publications: 2_000,
            publication_bytes: 5 * GB,
            team_members: 50,
            custom_domain: true,
        },
    }
}

/// The plan a user pays for, Free when nothing active.
pub async fn plan(state: &AppState, user_id: &str) -> Result<Plan> {
    let row: Option<(String, String)> =
        sqlx::query_as("SELECT plan, status FROM subscriptions WHERE user_id = $1")
            .bind(user_id)
            .fetch_optional(state.db.pool())
            .await?;
    Ok(match row {
        Some((plan, status)) if matches!(status.as_str(), "active" | "trialing" | "past_due") => {
            parse_enum(&plan).unwrap_or(Plan::Free)
        }
        _ => Plan::Free,
    })
}

pub async fn device_count(state: &AppState, user_id: &str) -> Result<i64> {
    Ok(
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM devices WHERE user_id = $1 AND revoked_at IS NULL",
        )
        .bind(user_id)
        .fetch_one(state.db.pool())
        .await?,
    )
}

pub async fn publication_count(state: &AppState, user_id: &str) -> Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT COUNT(*) FROM publications WHERE user_id = $1 AND revoked_at IS NULL",
    )
    .bind(user_id)
    .fetch_one(state.db.pool())
    .await?)
}

pub struct Cloud {
    /// SHA-256 of files that must never be published (known abuse material),
    /// one hex digest per line, from the file `LIBRELOG_BLOCKLIST_PATH` names.
    pub blocklist: HashSet<String>,
    pub data_region: String,
}

fn upgrade(message: &str) -> Error {
    Error::quota(format!(
        "{message} Upgrade your plan in Settings, Servers, Librelog Cloud."
    ))
}

#[async_trait]
impl Policy for Cloud {
    fn kind(&self) -> ServerKind {
        ServerKind::Cloud
    }

    fn e2ee_default(&self) -> bool {
        true
    }

    fn privacy(&self, _state: &AppState) -> PrivacyStatement {
        PrivacyStatement {
            reads_plaintext_spaces: true,
            reads_encrypted_spaces: false,
            processing_location: "RunPod GPUs, only for spaces where you allow processing".into(),
            data_region: Some(self.data_region.clone()),
        }
    }

    fn features(&self) -> Vec<String> {
        vec!["cloud".into(), "billing".into(), "custom_domain".into()]
    }

    async fn storage_quota(&self, state: &AppState, user_id: &str) -> Result<Option<i64>> {
        Ok(Some(limits(plan(state, user_id).await?).storage_bytes))
    }

    async fn check_new_device(&self, state: &AppState, user_id: &str) -> Result<()> {
        let limit = limits(plan(state, user_id).await?).devices;
        if device_count(state, user_id).await? >= limit {
            return Err(upgrade(&format!("Your plan allows {limit} devices.")));
        }
        Ok(())
    }

    async fn check_compute(&self, state: &AppState, user_id: &str, kind: JobKind) -> Result<()> {
        if kind == JobKind::Embed {
            return Ok(());
        }
        let limit = limits(plan(state, user_id).await?).gpu_minutes;
        let used = anlg_server_core::jobs::compute_minutes_this_month(state, user_id).await?;
        if used >= limit {
            return Err(upgrade(&format!(
                "You used the {limit} processing minutes of this month."
            )));
        }
        Ok(())
    }

    async fn check_publication(
        &self,
        state: &AppState,
        user_id: &str,
        size: Option<i64>,
    ) -> Result<()> {
        let limits = limits(plan(state, user_id).await?);
        if size.is_some_and(|size| size > limits.publication_bytes) {
            return Err(upgrade(&format!(
                "Your plan publishes files up to {} MB.",
                limits.publication_bytes / MB
            )));
        }
        if publication_count(state, user_id).await? >= limits.publications {
            return Err(upgrade(&format!(
                "Your plan keeps {} public links at a time.",
                limits.publications
            )));
        }
        Ok(())
    }

    async fn check_new_member(&self, state: &AppState, owner_id: &str) -> Result<()> {
        let limit = limits(plan(state, owner_id).await?).team_members;
        let members: i64 = sqlx::query_scalar(
            "SELECT COUNT(DISTINCT m.user_id) FROM space_members m
             JOIN spaces s ON s.id = m.space_id
             WHERE s.owner_user_id = $1 AND s.deleted_at IS NULL AND m.user_id <> $1",
        )
        .bind(owner_id)
        .fetch_one(state.db.pool())
        .await?;
        if limit == 0 {
            return Err(upgrade("Sharing a space needs the Personal or Team plan."));
        }
        if members + 1 > limit {
            return Err(upgrade(&format!(
                "Your plan shares spaces with {limit} people."
            )));
        }
        Ok(())
    }

    fn allow_private_targets(&self) -> bool {
        false
    }

    fn allow_server_folders(&self) -> bool {
        false
    }

    async fn scan_publication(&self, _state: &AppState, sha256: &str) -> Result<()> {
        if self.blocklist.contains(&sha256.to_ascii_lowercase()) {
            return Err(Error::forbidden("This file cannot be published."));
        }
        Ok(())
    }

    async fn branding_for_host(&self, state: &AppState, host: &str) -> Option<Branding> {
        let row: Option<(String, Option<String>, Option<String>)> = sqlx::query_as(
            "SELECT user_id, brand_name, brand_color FROM custom_domains
             WHERE domain = $1 AND verified = 1",
        )
        .bind(host.to_ascii_lowercase())
        .fetch_optional(state.db.pool())
        .await
        .ok()
        .flatten();
        row.map(|(user_id, name, color)| Branding {
            user_id,
            name,
            color,
        })
    }
}

/// Storage a user uses, for the subscription screen.
pub async fn storage_used(state: &AppState, user_id: &str) -> Result<i64> {
    used_bytes(state, user_id).await
}
