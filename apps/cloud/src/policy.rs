//! Librelog Cloud's rules: there is no free plan. An account that pays has
//! its plan's limits; one whose payment failed keeps reading and downloading
//! for a grace period; any other only signs in and subscribes.

use std::collections::HashSet;

use anlg_server_core::policy::{Branding, Policy, used_bytes};
use anlg_server_core::util::now_ms;
use anlg_server_core::{AppState, Error, Result};
use anlg_server_protocol::{
    AccountAccess, JobKind, Plan, PlanLimits, PlanUsage, PrivacyStatement, ServerKind, UsageKind,
    UsageWarning, parse_enum,
};
use async_trait::async_trait;

const GB: i64 = 1_000_000_000;
const MB: i64 = 1_000_000;
/// Processing minutes are counted in windows of this length.
pub const USAGE_WINDOW_MS: i64 = 30 * 24 * 60 * 60 * 1000;
/// Devices an account without a plan may sign in on, to subscribe.
const DEVICES_WITHOUT_PLAN: i64 = 2;

/// The limits of each plan. Prices are set by the operator; these are what
/// the server enforces.
pub fn limits(plan: Plan) -> PlanLimits {
    match plan {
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

/// A subscription as stored, with what it means for access.
#[derive(Debug, Clone)]
pub struct Standing {
    pub plan: Option<Plan>,
    pub status: String,
    pub access: AccountAccess,
    pub current_period_end: Option<i64>,
    pub cancel_at_period_end: bool,
    pub grace_until: Option<i64>,
}

/// What access a subscription's state gives at `now`.
pub fn access_for(
    status: &str,
    current_period_end: Option<i64>,
    grace_until: Option<i64>,
    now: i64,
) -> AccountAccess {
    match status {
        "active" => AccountAccess::Full,
        // What was paid runs to its end, cancelled or subscribing again.
        "canceled" | "pending" if current_period_end.is_some_and(|end| end > now) => {
            AccountAccess::Full
        }
        // Then a few days are left to pay, or to take the data out.
        "past_due" | "canceled" if grace_until.is_some_and(|until| until > now) => {
            AccountAccess::ReadOnly
        }
        _ => AccountAccess::None,
    }
}

type SubscriptionRow = (String, String, Option<i64>, i64, Option<i64>);

pub async fn standing(state: &AppState, user_id: &str) -> Result<Standing> {
    let row: Option<SubscriptionRow> = sqlx::query_as(
        "SELECT plan, status, current_period_end, cancel_at_period_end, grace_until
         FROM subscriptions WHERE user_id = $1",
    )
    .bind(user_id)
    .fetch_optional(state.db.pool())
    .await?;
    let Some((plan, status, current_period_end, cancel, grace_until)) = row else {
        return Ok(Standing {
            plan: None,
            status: "none".into(),
            access: AccountAccess::None,
            current_period_end: None,
            cancel_at_period_end: false,
            grace_until: None,
        });
    };
    let access = access_for(&status, current_period_end, grace_until, now_ms());
    Ok(Standing {
        plan: (access != AccountAccess::None)
            .then(|| parse_enum(&plan))
            .flatten(),
        status,
        access,
        current_period_end,
        cancel_at_period_end: cancel == 1,
        grace_until,
    })
}

/// Who pays for a user: the user, or without a plan of their own, the owner of
/// a team they are in who has the Team plan.
pub async fn payer(state: &AppState, user_id: &str) -> Result<String> {
    if standing(state, user_id).await?.access != AccountAccess::None {
        return Ok(user_id.into());
    }
    let owners: Vec<String> = sqlx::query_scalar(
        "SELECT s.owner_user_id FROM space_members m JOIN spaces s ON s.id = m.space_id
         WHERE m.user_id = $1 AND s.owner_user_id <> $1 AND s.team = 1 AND s.deleted_at IS NULL
         ORDER BY m.joined_at, s.id",
    )
    .bind(user_id)
    .fetch_all(state.db.pool())
    .await?;
    for owner in owners {
        if plan(state, &owner).await? == Some(Plan::Team) {
            return Ok(owner);
        }
    }
    Ok(user_id.into())
}

/// Everyone whose use counts against `payer`'s plan.
async fn covered(state: &AppState, payer: &str) -> Result<Vec<String>> {
    let mut users = vec![payer.to_string()];
    if plan(state, payer).await? != Some(Plan::Team) {
        return Ok(users);
    }
    let members: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT m.user_id FROM space_members m JOIN spaces s ON s.id = m.space_id
         WHERE s.owner_user_id = $1 AND m.user_id <> $1 AND s.team = 1 AND s.deleted_at IS NULL",
    )
    .bind(payer)
    .fetch_all(state.db.pool())
    .await?;
    for member in members {
        if self::payer(state, &member).await? == payer {
            users.push(member);
        }
    }
    Ok(users)
}

/// The plan a user pays for, if any.
pub async fn plan(state: &AppState, user_id: &str) -> Result<Option<Plan>> {
    Ok(standing(state, user_id).await?.plan)
}

pub fn usage_window(now: i64) -> i64 {
    now.div_euclid(USAGE_WINDOW_MS)
}

/// Minutes bought on top of the plan for the current window.
pub async fn extra_minutes(state: &AppState, user_id: &str) -> Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT CAST(COALESCE(SUM(minutes), 0) AS BIGINT) FROM minute_purchases
         WHERE user_id = $1 AND month = $2 AND status = 'paid'",
    )
    .bind(user_id)
    .bind(usage_window(now_ms()).to_string())
    .fetch_one(state.db.pool())
    .await?)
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

/// What the payer and everyone their plan covers use.
pub async fn usage(state: &AppState, payer: &str) -> Result<PlanUsage> {
    let mut usage = PlanUsage {
        storage_bytes: 0,
        devices: device_count(state, payer).await?,
        gpu_minutes: 0,
        publications: 0,
    };
    for user in covered(state, payer).await? {
        usage.storage_bytes += used_bytes(state, &user).await?;
        usage.gpu_minutes +=
            anlg_server_core::jobs::compute_minutes_this_month(state, &user).await?;
        usage.publications += publication_count(state, &user).await?;
    }
    Ok(usage)
}

/// Limits at 80% or more, so the app warns before they stop anything.
pub fn warnings(limits: &PlanLimits, usage: &PlanUsage, extra_minutes: i64) -> Vec<UsageWarning> {
    [
        (
            UsageKind::Storage,
            usage.storage_bytes,
            limits.storage_bytes,
        ),
        (
            UsageKind::GpuMinutes,
            usage.gpu_minutes,
            limits.gpu_minutes + extra_minutes,
        ),
        (UsageKind::Devices, usage.devices, limits.devices),
        (
            UsageKind::Publications,
            usage.publications,
            limits.publications,
        ),
    ]
    .into_iter()
    .filter(|(_, used, limit)| *limit > 0 && used * 5 >= limit * 4)
    .map(|(kind, used, limit)| UsageWarning { kind, used, limit })
    .collect()
}

pub struct Cloud {
    /// SHA-256 of files that must never be published (known abuse material),
    /// one hex digest per line, from the file `LIBRELOG_BLOCKLIST_PATH` names.
    pub blocklist: HashSet<String>,
    pub data_region: String,
}

fn upgrade(message: &str) -> Error {
    Error::quota(format!(
        "{message} Change your plan or buy more minutes in Settings, Servers, Librelog Cloud."
    ))
}

fn subscribe() -> Error {
    Error::subscription("Subscribe to a plan to use Librelog Cloud.")
}

async fn paid_limits(state: &AppState, user_id: &str) -> Result<PlanLimits> {
    plan(state, user_id)
        .await?
        .map(limits)
        .ok_or_else(subscribe)
}

#[async_trait]
impl Policy for Cloud {
    fn kind(&self) -> ServerKind {
        ServerKind::Cloud
    }

    /// Spaces the server can read, so search, MCP and processing work; a
    /// space can still be made end-to-end encrypted.
    fn e2ee_default(&self) -> bool {
        false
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
        vec![
            "cloud".into(),
            "billing".into(),
            "custom_domain".into(),
            "minute_packs".into(),
        ]
    }

    async fn account_access(&self, state: &AppState, user_id: &str) -> Result<AccountAccess> {
        Ok(standing(state, &payer(state, user_id).await?).await?.access)
    }

    async fn storage_quota(&self, state: &AppState, user_id: &str) -> Result<Option<i64>> {
        Ok(Some(
            plan(state, &payer(state, user_id).await?)
                .await?
                .map(|p| limits(p).storage_bytes)
                .unwrap_or(0),
        ))
    }

    async fn storage_used(&self, state: &AppState, user_id: &str) -> Result<i64> {
        let mut used = 0;
        for user in covered(state, &payer(state, user_id).await?).await? {
            used += used_bytes(state, &user).await?;
        }
        Ok(used)
    }

    async fn check_new_space(&self, state: &AppState, user_id: &str, _team: bool) -> Result<()> {
        if payer(state, user_id).await? != user_id {
            return Err(Error::subscription(
                "Your team's plan covers the team's notes. To keep your own notes here or create a team, subscribe to a plan.",
            ));
        }
        Ok(())
    }

    async fn check_new_device(&self, state: &AppState, user_id: &str) -> Result<()> {
        let limit = match plan(state, user_id).await? {
            Some(plan) => limits(plan).devices,
            // A team's plan covers each member's devices as a personal one would.
            None if payer(state, user_id).await? != user_id => limits(Plan::Personal).devices,
            None => DEVICES_WITHOUT_PLAN,
        };
        if device_count(state, user_id).await? >= limit {
            return Err(upgrade(&format!("Your plan allows {limit} devices.")));
        }
        Ok(())
    }

    async fn check_compute(&self, state: &AppState, user_id: &str, kind: JobKind) -> Result<()> {
        let payer = payer(state, user_id).await?;
        let limits = paid_limits(state, &payer).await?;
        if kind == JobKind::Embed {
            return Ok(());
        }
        let limit = limits.gpu_minutes + extra_minutes(state, &payer).await?;
        let used = usage(state, &payer).await?.gpu_minutes;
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
        let payer = payer(state, user_id).await?;
        let limits = paid_limits(state, &payer).await?;
        if size.is_some_and(|size| size > limits.publication_bytes) {
            return Err(upgrade(&format!(
                "Your plan publishes files up to {} MB.",
                limits.publication_bytes / MB
            )));
        }
        if usage(state, &payer).await?.publications >= limits.publications {
            return Err(upgrade(&format!(
                "Your plan keeps {} public links at a time.",
                limits.publications
            )));
        }
        Ok(())
    }

    async fn check_new_member(&self, state: &AppState, owner_id: &str) -> Result<()> {
        let limit = paid_limits(state, owner_id).await?.team_members;
        let members: i64 = sqlx::query_scalar(
            "SELECT COUNT(DISTINCT m.user_id) FROM space_members m
             JOIN spaces s ON s.id = m.space_id
             WHERE s.owner_user_id = $1 AND s.deleted_at IS NULL AND m.user_id <> $1",
        )
        .bind(owner_id)
        .fetch_one(state.db.pool())
        .await?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn access_follows_payment() {
        let now = 1_000;
        assert_eq!(access_for("active", None, None, now), AccountAccess::Full);
        assert_eq!(access_for("pending", None, None, now), AccountAccess::None);
        assert_eq!(
            access_for("past_due", None, Some(2_000), now),
            AccountAccess::ReadOnly
        );
        assert_eq!(
            access_for("past_due", None, Some(500), now),
            AccountAccess::None
        );
        assert_eq!(
            access_for("canceled", Some(2_000), None, now),
            AccountAccess::Full
        );
        assert_eq!(
            access_for("canceled", Some(500), Some(2_000), now),
            AccountAccess::ReadOnly
        );
        assert_eq!(
            access_for("canceled", Some(500), Some(900), now),
            AccountAccess::None
        );
        assert_eq!(
            access_for("pending", Some(2_000), None, now),
            AccountAccess::Full
        );
    }

    #[test]
    fn warnings_start_at_eighty_percent() {
        let limits = limits(Plan::Personal);
        let usage = PlanUsage {
            storage_bytes: limits.storage_bytes / 2,
            devices: 8,
            gpu_minutes: 1_000,
            publications: 0,
        };
        let kinds: Vec<UsageKind> = warnings(&limits, &usage, 0)
            .into_iter()
            .map(|w| w.kind)
            .collect();
        assert_eq!(kinds, vec![UsageKind::GpuMinutes, UsageKind::Devices]);
        // Bought minutes push the processing warning back.
        assert!(
            warnings(&limits, &usage, 600)
                .iter()
                .all(|w| w.kind != UsageKind::GpuMinutes)
        );
    }
}
