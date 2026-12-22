//! Plans and payments through Asaas: a monthly subscription per account and
//! one-off packs of processing minutes. There is no free plan.
//!
//! Subscribing creates an Asaas customer (once) and a subscription whose
//! first charge the person pays on Asaas's own page (Pix, boleto or card).
//! Asaas tells the server by webhook: a paid charge makes the plan active, an
//! overdue one starts a grace period with read and download access only, and
//! a removed subscription ends at the end of what was paid.

use anlg_server_core::auth::{Caller, load_user};
use anlg_server_core::util::{constant_eq, new_id, now_ms, sha256_hex};
use anlg_server_core::{AppState, Error, Result};
use anlg_server_protocol::{
    BuyMinutes, CheckoutSession, CloudPlan, MinutePack, Plan, StartCheckout, Subscription,
    TokenScope, enum_str,
};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{Value, json};

use crate::account::{Cloud, caller};
use crate::policy;

const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// The billing settings, from the environment.
#[derive(Clone, Default)]
pub struct BillingConfig {
    pub asaas_api_key: Option<String>,
    /// `https://api.asaas.com/v3`, or the sandbox.
    pub asaas_api: String,
    /// The token Asaas sends in `asaas-access-token` with each webhook.
    pub asaas_webhook_token: Option<String>,
    pub price_personal_cents: Option<i64>,
    pub price_team_cents: Option<i64>,
    pub minute_packs: Vec<MinutePack>,
    /// Days a failed payment keeps read and download access.
    pub grace_days: i64,
    pub currency: String,
}

impl BillingConfig {
    fn price(&self, plan: Plan) -> Option<i64> {
        match plan {
            Plan::Personal => self.price_personal_cents,
            Plan::Team => self.price_team_cents,
        }
    }
}

/// `60:1990,300:7990` (minutes:cents) as packs.
pub fn parse_packs(text: &str, currency: &str) -> Vec<MinutePack> {
    text.split(',')
        .filter_map(|pack| {
            let (minutes, cents) = pack.trim().split_once(':')?;
            let minutes: i64 = minutes.trim().parse().ok()?;
            let cents: i64 = cents.trim().parse().ok()?;
            (minutes > 0 && cents > 0).then(|| MinutePack {
                id: format!("minutes-{minutes}"),
                minutes,
                price_cents: cents,
                currency: currency.to_string(),
            })
        })
        .collect()
}

pub fn router() -> Router<Cloud> {
    Router::new()
        .route("/v1/cloud/plans", get(plans))
        .route("/v1/cloud/subscription", get(subscription))
        .route("/v1/cloud/checkout", post(checkout))
        .route("/v1/cloud/portal", post(pay_open_charge))
        .route("/v1/cloud/cancel", post(cancel))
        .route("/v1/cloud/minute-packs", get(minute_packs))
        .route("/v1/cloud/minutes", post(buy_minutes))
        .route("/v1/cloud/asaas", post(webhook))
}

async fn plans(State(cloud): State<Cloud>) -> Json<Vec<CloudPlan>> {
    let billing = &cloud.config.billing;
    Json(
        [Plan::Personal, Plan::Team]
            .into_iter()
            .map(|plan| CloudPlan {
                plan,
                limits: policy::limits(plan),
                price_cents: billing.price(plan),
                currency: billing.currency.clone(),
            })
            .collect(),
    )
}

async fn minute_packs(State(cloud): State<Cloud>) -> Json<Vec<MinutePack>> {
    Json(cloud.config.billing.minute_packs.clone())
}

pub async fn subscription_for(state: &AppState, user_id: &str) -> Result<Subscription> {
    let payer = policy::payer(state, user_id).await?;
    let mut standing = policy::standing(state, &payer).await?;
    let usage = policy::usage(state, &payer).await?;
    let extra = policy::extra_minutes(state, &payer).await?;
    let covered_by = if payer == user_id {
        None
    } else {
        // The dates of the bill are the owner's business.
        standing.current_period_end = None;
        standing.cancel_at_period_end = false;
        Some(anlg_server_core::auth::load_user(state, &payer).await?.name)
    };
    let limits = standing.plan.map(policy::limits);
    Ok(Subscription {
        warnings: limits
            .as_ref()
            .map(|l| policy::warnings(l, &usage, extra))
            .unwrap_or_default(),
        plan: standing.plan,
        status: standing.status,
        access: standing.access,
        covered_by,
        current_period_end: standing.current_period_end,
        cancel_at_period_end: standing.cancel_at_period_end,
        grace_until: standing.grace_until,
        limits,
        usage,
        extra_gpu_minutes: extra,
    })
}

async fn subscription(
    State(cloud): State<Cloud>,
    headers: HeaderMap,
) -> Result<Json<Subscription>> {
    let caller = caller(&cloud, &headers).await?;
    caller.require(TokenScope::Read)?;
    Ok(Json(subscription_for(&cloud.state, &caller.user_id).await?))
}

async fn asaas(
    cloud: &Cloud,
    method: reqwest::Method,
    path: &str,
    body: Option<Value>,
) -> Result<Value> {
    let billing = &cloud.config.billing;
    let key = billing
        .asaas_api_key
        .as_deref()
        .ok_or_else(|| Error::unavailable("Payments are not set up on this server."))?;
    let mut request = cloud
        .state
        .http
        .request(method, format!("{}{path}", billing.asaas_api))
        .header("access_token", key)
        .header("user-agent", "librelog-cloud");
    if let Some(body) = body {
        request = request.json(&body);
    }
    let response = request
        .send()
        .await
        .map_err(|e| Error::unavailable(e.to_string()))?;
    let status = response.status();
    let body: Value = response.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        tracing::warn!(%status, ?body, "Asaas refused a request");
        let reason = body["errors"][0]["description"]
            .as_str()
            .unwrap_or("The payment service refused the request.");
        return Err(Error::bad_request(reason.to_string()));
    }
    Ok(body)
}

fn digits(tax_id: &str) -> String {
    tax_id.chars().filter(char::is_ascii_digit).collect()
}

/// The person's Asaas customer, created the first time they pay.
async fn customer(cloud: &Cloud, caller: &Caller, tax_id: Option<&str>) -> Result<String> {
    let existing: Option<Option<String>> =
        sqlx::query_scalar("SELECT customer_id FROM subscriptions WHERE user_id = $1")
            .bind(&caller.user_id)
            .fetch_optional(cloud.state.db.pool())
            .await?;
    if let Some(Some(id)) = existing {
        return Ok(id);
    }
    let tax_id = tax_id.map(digits).unwrap_or_default();
    if tax_id.len() != 11 && tax_id.len() != 14 {
        return Err(Error::bad_request(
            "Enter your CPF or CNPJ: the payment service needs it to charge you.",
        ));
    }
    let user = load_user(&cloud.state, &caller.user_id).await?;
    let created = asaas(
        cloud,
        reqwest::Method::POST,
        "/customers",
        Some(json!({
            "name": user.name,
            "email": user.email,
            "cpfCnpj": tax_id,
            "externalReference": caller.user_id,
            "notificationDisabled": false,
        })),
    )
    .await?;
    let id = created["id"]
        .as_str()
        .ok_or_else(|| Error::unavailable("The payment service sent no customer."))?
        .to_string();
    sqlx::query(
        "INSERT INTO subscriptions (user_id, plan, status, customer_id, updated_at)
         VALUES ($1, 'personal', 'none', $2, $3)
         ON CONFLICT (user_id) DO UPDATE SET customer_id = $2, updated_at = $3",
    )
    .bind(&caller.user_id)
    .bind(&id)
    .bind(now_ms())
    .execute(cloud.state.db.pool())
    .await?;
    Ok(id)
}

fn today() -> String {
    anlg_agent_access::iso_from_ms(now_ms())[..10].to_string()
}

/// The page where the newest open charge of a subscription is paid.
async fn open_charge_url(cloud: &Cloud, subscription_id: &str) -> Result<Option<String>> {
    let payments = asaas(
        cloud,
        reqwest::Method::GET,
        &format!("/subscriptions/{subscription_id}/payments?status=PENDING"),
        None,
    )
    .await?;
    let overdue = asaas(
        cloud,
        reqwest::Method::GET,
        &format!("/subscriptions/{subscription_id}/payments?status=OVERDUE"),
        None,
    )
    .await?;
    Ok(overdue["data"]
        .as_array()
        .into_iter()
        .chain(payments["data"].as_array())
        .flatten()
        .find_map(|p| p["invoiceUrl"].as_str().map(str::to_string)))
}

async fn checkout(
    State(cloud): State<Cloud>,
    headers: HeaderMap,
    Json(body): Json<StartCheckout>,
) -> Result<Json<CheckoutSession>> {
    let caller = caller(&cloud, &headers).await?;
    caller.require(TokenScope::Write)?;
    let cents = cloud
        .config
        .billing
        .price(body.plan)
        .ok_or_else(|| Error::unavailable("This plan has no price yet."))?;
    let customer = customer(&cloud, &caller, body.tax_id.as_deref()).await?;
    let current: Option<(Option<String>, String)> =
        sqlx::query_as("SELECT subscription_id, status FROM subscriptions WHERE user_id = $1")
            .bind(&caller.user_id)
            .fetch_optional(cloud.state.db.pool())
            .await?;
    let value = cents as f64 / 100.0;
    let description = format!("Librelog Cloud {}", enum_str(&body.plan));
    let subscription_id = match current {
        // Changing plans keeps the subscription and charges the new price from now on.
        Some((Some(id), status)) if status != "canceled" && status != "none" => {
            asaas(
                &cloud,
                reqwest::Method::PUT,
                &format!("/subscriptions/{id}"),
                Some(json!({
                    "value": value,
                    "description": description,
                    "updatePendingPayments": true,
                    "externalReference": format!("{}:{}", caller.user_id, enum_str(&body.plan)),
                })),
            )
            .await?;
            sqlx::query("UPDATE subscriptions SET plan = $1, updated_at = $2 WHERE user_id = $3")
                .bind(enum_str(&body.plan))
                .bind(now_ms())
                .bind(&caller.user_id)
                .execute(cloud.state.db.pool())
                .await?;
            id
        }
        _ => {
            let created = asaas(
                &cloud,
                reqwest::Method::POST,
                "/subscriptions",
                Some(json!({
                    "customer": customer,
                    "billingType": "UNDEFINED",
                    "value": value,
                    "nextDueDate": today(),
                    "cycle": "MONTHLY",
                    "description": description,
                    "externalReference": format!("{}:{}", caller.user_id, enum_str(&body.plan)),
                })),
            )
            .await?;
            let id = created["id"]
                .as_str()
                .ok_or_else(|| Error::unavailable("The payment service sent no subscription."))?
                .to_string();
            sqlx::query(
                "UPDATE subscriptions SET plan = $1, status = 'pending', subscription_id = $2,
                   cancel_at_period_end = 0, grace_until = NULL, updated_at = $3
                 WHERE user_id = $4",
            )
            .bind(enum_str(&body.plan))
            .bind(&id)
            .bind(now_ms())
            .bind(&caller.user_id)
            .execute(cloud.state.db.pool())
            .await?;
            id
        }
    };
    let url = open_charge_url(&cloud, &subscription_id)
        .await?
        .unwrap_or_else(|| cloud.config.billing_return_url.clone());
    Ok(Json(CheckoutSession { url }))
}

/// The page to pay an open or overdue charge.
async fn pay_open_charge(
    State(cloud): State<Cloud>,
    headers: HeaderMap,
) -> Result<Json<CheckoutSession>> {
    let caller = caller(&cloud, &headers).await?;
    caller.require(TokenScope::Write)?;
    let id: Option<Option<String>> =
        sqlx::query_scalar("SELECT subscription_id FROM subscriptions WHERE user_id = $1")
            .bind(&caller.user_id)
            .fetch_optional(cloud.state.db.pool())
            .await?;
    let id = id
        .flatten()
        .ok_or_else(|| Error::bad_request("There is no subscription yet."))?;
    let url = open_charge_url(&cloud, &id)
        .await?
        .ok_or_else(|| Error::bad_request("Nothing is waiting to be paid."))?;
    Ok(Json(CheckoutSession { url }))
}

/// Stops renewing; the plan runs until the end of what was paid.
async fn cancel(State(cloud): State<Cloud>, headers: HeaderMap) -> Result<Json<Subscription>> {
    let caller = caller(&cloud, &headers).await?;
    caller.require(TokenScope::Write)?;
    let id: Option<Option<String>> =
        sqlx::query_scalar("SELECT subscription_id FROM subscriptions WHERE user_id = $1")
            .bind(&caller.user_id)
            .fetch_optional(cloud.state.db.pool())
            .await?;
    let id = id
        .flatten()
        .ok_or_else(|| Error::bad_request("There is no subscription to cancel."))?;
    asaas(
        &cloud,
        reqwest::Method::DELETE,
        &format!("/subscriptions/{id}"),
        None,
    )
    .await?;
    sqlx::query(
        "UPDATE subscriptions SET status = 'canceled', cancel_at_period_end = 1,
           grace_until = current_period_end + $1, updated_at = $2
         WHERE user_id = $3",
    )
    .bind(cloud.config.billing.grace_days * DAY_MS)
    .bind(now_ms())
    .bind(&caller.user_id)
    .execute(cloud.state.db.pool())
    .await?;
    Ok(Json(subscription_for(&cloud.state, &caller.user_id).await?))
}

async fn buy_minutes(
    State(cloud): State<Cloud>,
    headers: HeaderMap,
    Json(body): Json<BuyMinutes>,
) -> Result<Json<CheckoutSession>> {
    let caller = caller(&cloud, &headers).await?;
    caller.require(TokenScope::Write)?;
    if policy::plan(&cloud.state, &caller.user_id).await?.is_none() {
        return Err(Error::subscription(
            "Extra minutes add to a plan: subscribe first.",
        ));
    }
    let pack = cloud
        .config
        .billing
        .minute_packs
        .iter()
        .find(|p| p.id == body.pack_id)
        .cloned()
        .ok_or_else(|| Error::bad_request("Pick one of the minute packs."))?;
    let customer = customer(&cloud, &caller, body.tax_id.as_deref()).await?;
    let id = new_id();
    let payment = asaas(
        &cloud,
        reqwest::Method::POST,
        "/payments",
        Some(json!({
            "customer": customer,
            "billingType": "UNDEFINED",
            "value": pack.price_cents as f64 / 100.0,
            "dueDate": today(),
            "description": format!("Librelog Cloud: {} processing minutes", pack.minutes),
            "externalReference": format!("minutes:{id}"),
        })),
    )
    .await?;
    let url = payment["invoiceUrl"]
        .as_str()
        .ok_or_else(|| Error::unavailable("The payment service sent no page."))?
        .to_string();
    sqlx::query(
        "INSERT INTO minute_purchases (id, user_id, pack_id, minutes, month, status, payment_id, created_at)
         VALUES ($1, $2, $3, $4, $5, 'pending', $6, $7)",
    )
    .bind(&id)
    .bind(&caller.user_id)
    .bind(&pack.id)
    .bind(pack.minutes)
    .bind(policy::usage_window(now_ms()).to_string())
    .bind(payment["id"].as_str())
    .bind(now_ms())
    .execute(cloud.state.db.pool())
    .await?;
    Ok(Json(CheckoutSession { url }))
}

/// `YYYY-MM-DD` plus one month, as Unix milliseconds at the end of that day.
fn month_after(date: &str) -> Option<i64> {
    let mut parts = date.splitn(3, '-').map(|p| p.parse::<i64>().ok());
    let (y, m, d) = (parts.next()??, parts.next()??, parts.next()??);
    let (y, m) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    let d = d.min(28);
    let (y2, m2) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * m2 + 2) / 5 + d - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    Some((days + 1) * DAY_MS)
}

/// Applies one Asaas event. Unknown events and charges are ignored.
pub async fn apply_event(cloud: &Cloud, event: &Value) -> Result<()> {
    let state = &cloud.state;
    let kind = event["event"].as_str().unwrap_or_default();
    let payment = &event["payment"];
    let reference = payment["externalReference"].as_str().unwrap_or_default();
    if let Some(purchase) = reference.strip_prefix("minutes:") {
        if matches!(kind, "PAYMENT_CONFIRMED" | "PAYMENT_RECEIVED") {
            sqlx::query(
                "UPDATE minute_purchases SET status = 'paid', paid_at = $1, month = $2
                 WHERE id = $3 AND status <> 'paid'",
            )
            .bind(now_ms())
            .bind(policy::usage_window(now_ms()).to_string())
            .bind(purchase)
            .execute(state.db.pool())
            .await?;
        } else if matches!(kind, "PAYMENT_REFUNDED" | "PAYMENT_DELETED") {
            sqlx::query("UPDATE minute_purchases SET status = 'refunded' WHERE id = $1")
                .bind(purchase)
                .execute(state.db.pool())
                .await?;
        }
        return Ok(());
    }
    let subscription_id = payment["subscription"]
        .as_str()
        .or_else(|| event["subscription"]["id"].as_str());
    let Some(subscription_id) = subscription_id else {
        return Ok(());
    };
    let user: Option<(String, String)> =
        sqlx::query_as("SELECT user_id, status FROM subscriptions WHERE subscription_id = $1")
            .bind(subscription_id)
            .fetch_optional(state.db.pool())
            .await?;
    let Some((user_id, status)) = user else {
        return Ok(());
    };
    let now = now_ms();
    match kind {
        "PAYMENT_CONFIRMED" | "PAYMENT_RECEIVED" => {
            let period_end = payment["dueDate"]
                .as_str()
                .and_then(month_after)
                .unwrap_or(now + 31 * DAY_MS);
            let next = if status == "canceled" {
                "canceled"
            } else {
                "active"
            };
            sqlx::query(
                "UPDATE subscriptions SET status = $1, current_period_end = $2, grace_until = $3,
                   updated_at = $4 WHERE user_id = $5",
            )
            .bind(next)
            .bind(period_end)
            .bind(
                (next == "canceled").then(|| period_end + cloud.config.billing.grace_days * DAY_MS),
            )
            .bind(now)
            .bind(&user_id)
            .execute(state.db.pool())
            .await?;
        }
        "PAYMENT_OVERDUE" if status == "active" => {
            let grace_until = now + cloud.config.billing.grace_days * DAY_MS;
            sqlx::query(
                "UPDATE subscriptions SET status = 'past_due', grace_until = $1, updated_at = $2
                 WHERE user_id = $3",
            )
            .bind(grace_until)
            .bind(now)
            .bind(&user_id)
            .execute(state.db.pool())
            .await?;
            notify_overdue(state, &user_id, cloud.config.billing.grace_days).await;
        }
        "SUBSCRIPTION_DELETED" | "SUBSCRIPTION_INACTIVATED" => {
            sqlx::query(
                "UPDATE subscriptions SET status = 'canceled', cancel_at_period_end = 1,
                   grace_until = current_period_end + $1, updated_at = $2
                 WHERE user_id = $3",
            )
            .bind(cloud.config.billing.grace_days * DAY_MS)
            .bind(now)
            .bind(&user_id)
            .execute(state.db.pool())
            .await?;
        }
        _ => {}
    }
    Ok(())
}

async fn notify_overdue(state: &AppState, user_id: &str, days: i64) {
    let (Some(mailer), Ok(user)) = (state.mailer.clone(), load_user(state, user_id).await) else {
        return;
    };
    let Some(email) = user.email else {
        return;
    };
    let body = format!(
        "The payment for your Librelog Cloud plan did not go through. For {days} days you can still read and download everything; pay from Settings, Servers, Librelog Cloud to keep using it.\n\n\
         O pagamento do seu plano do Librelog Cloud não foi concluído. Por {days} dias você ainda pode ler e baixar tudo; pague em Configurações, Servidores, Librelog Cloud para continuar usando."
    );
    if let Err(error) = mailer
        .send(
            &email,
            "Librelog Cloud: payment failed / pagamento não concluído",
            &body,
        )
        .await
    {
        tracing::warn!(%error, "could not send the overdue e-mail");
    }
}

async fn webhook(
    State(cloud): State<Cloud>,
    headers: HeaderMap,
    Json(event): Json<Value>,
) -> Result<StatusCode> {
    let expected = cloud
        .config
        .billing
        .asaas_webhook_token
        .as_deref()
        .ok_or_else(|| Error::unavailable("Payments are not set up."))?;
    let given = headers
        .get("asaas-access-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    if !constant_eq(
        sha256_hex(given).as_bytes(),
        sha256_hex(expected).as_bytes(),
    ) {
        return Err(Error::unauthorized());
    }
    apply_event(&cloud, &event).await?;
    Ok(StatusCode::OK)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_and_dates_parse() {
        let packs = parse_packs("60:1990, 300:7990,bad", "BRL");
        assert_eq!(packs.len(), 2);
        assert_eq!(packs[1].id, "minutes-300");
        assert_eq!(packs[1].price_cents, 7990);
        assert_eq!(
            anlg_agent_access::iso_from_ms(month_after("2026-12-21").unwrap() - 1)[..10],
            *"2027-01-21"
        );
        assert_eq!(
            anlg_server_protocol::parse_enum::<Plan>("team"),
            Some(Plan::Team)
        );
    }
}
