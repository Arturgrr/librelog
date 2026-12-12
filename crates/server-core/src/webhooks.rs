//! Webhooks the server sends itself, so they fire with the notebook closed.
//! Each delivery is signed with HMAC-SHA256 and retried with backoff.

use std::time::Duration;

use anlg_server_protocol::{
    HEADER_DELIVERY, HEADER_EVENT, HEADER_SIGNATURE, WebhookEvent, WebhookPayload, enum_str,
};
use serde_json::Value;
use sqlx::Row;

use crate::util::{hex, hmac_sha256, new_id, now_ms};
use crate::{AppState, Error, Result};

const MAX_ATTEMPTS: i64 = 8;

/// `t=<unix seconds>,v1=<hex HMAC-SHA256 of "t.body">`.
pub fn sign(secret: &str, timestamp: i64, body: &str) -> String {
    let mac = hmac_sha256(secret.as_bytes(), format!("{timestamp}.{body}").as_bytes());
    format!("t={timestamp},v1={}", hex(&mac))
}

/// Checks a signature as a receiver would, within five minutes.
pub fn verify(secret: &str, header: &str, body: &str, now_secs: i64) -> bool {
    let mut timestamp = None;
    let mut signatures = Vec::new();
    for part in header.split(',') {
        match part.split_once('=') {
            Some(("t", t)) => timestamp = t.parse::<i64>().ok(),
            Some(("v1", v)) => signatures.push(v.to_string()),
            _ => {}
        }
    }
    let Some(timestamp) = timestamp else {
        return false;
    };
    if (now_secs - timestamp).abs() > 300 {
        return false;
    }
    let expected = sign(secret, timestamp, body);
    let expected = expected.split("v1=").nth(1).unwrap_or_default();
    signatures
        .iter()
        .any(|s| crate::util::constant_eq(s.as_bytes(), expected.as_bytes()))
}

/// Queues `event` for the user's webhooks and the space's.
pub async fn emit(
    state: &AppState,
    user_id: &str,
    space_id: Option<&str>,
    event: WebhookEvent,
    data: Value,
) {
    let result: Result<()> = async {
        let rows = sqlx::query(
            "SELECT id, events FROM webhooks
             WHERE enabled = 1 AND (
               (space_id IS NULL AND user_id = $1)
               OR (space_id IS NOT NULL AND space_id = $2)
             )",
        )
        .bind(user_id)
        .bind(space_id)
        .fetch_all(state.db.pool())
        .await?;
        let now = now_ms();
        for row in rows {
            let events: String = row.get("events");
            let events: Vec<WebhookEvent> = serde_json::from_str(&events).unwrap_or_default();
            if !events.contains(&event) {
                continue;
            }
            let id = new_id();
            let payload = WebhookPayload {
                id: id.clone(),
                event,
                created_at: now,
                data: data.clone(),
            };
            sqlx::query(
                "INSERT INTO webhook_deliveries (id, webhook_id, event, payload, attempts, next_attempt_at, created_at)
                 VALUES ($1, $2, $3, $4, 0, $5, $5)",
            )
            .bind(&id)
            .bind(row.get::<String, _>("id"))
            .bind(enum_str(&event))
            .bind(serde_json::to_string(&payload)?)
            .bind(now)
            .execute(state.db.pool())
            .await?;
        }
        Ok(())
    }
    .await;
    if let Err(error) = result {
        tracing::warn!(%error, "could not queue webhooks");
    }
    state.wake_webhooks.notify_one();
}

/// Refuses addresses on private networks when the policy says so.
pub async fn check_target(state: &AppState, url: &str) -> Result<()> {
    let parsed = url::Url::parse(url).map_err(|_| Error::bad_request("That is not a URL."))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(Error::bad_request("Use an http or https address."));
    }
    if state.policy.allow_private_targets() {
        return Ok(());
    }
    if parsed.scheme() != "https" {
        return Err(Error::bad_request("Use an https address."));
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| Error::bad_request("The address has no host."))?;
    let port = parsed.port_or_known_default().unwrap_or(443);
    let addresses = tokio::net::lookup_host((host, port))
        .await
        .map_err(|_| Error::bad_request("The host does not resolve."))?;
    for address in addresses {
        if crate::auth::is_private(address.ip()) || address.ip().is_unspecified() {
            return Err(Error::bad_request(
                "Addresses on private networks are not allowed here.",
            ));
        }
    }
    Ok(())
}

pub fn spawn_dispatcher(state: AppState) {
    tokio::spawn(async move {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent("Librelog-Webhooks/1")
            .build()
            .expect("the webhook client builds");
        loop {
            if let Err(error) = deliver_due(&state, &http).await {
                tracing::warn!(%error, "webhook delivery round failed");
            }
            let _ =
                tokio::time::timeout(Duration::from_secs(10), state.wake_webhooks.notified()).await;
        }
    });
}

pub async fn deliver_due(state: &AppState, http: &reqwest::Client) -> Result<usize> {
    let now = now_ms();
    let rows = sqlx::query(
        "SELECT d.id, d.event, d.payload, d.attempts, w.id AS webhook_id, w.url, w.secret
         FROM webhook_deliveries d JOIN webhooks w ON w.id = d.webhook_id
         WHERE d.delivered_at IS NULL AND d.next_attempt_at IS NOT NULL AND d.next_attempt_at <= $1
           AND w.enabled = 1
         ORDER BY d.next_attempt_at LIMIT 50",
    )
    .bind(now)
    .fetch_all(state.db.pool())
    .await?;
    let count = rows.len();
    for row in rows {
        let id: String = row.get("id");
        let webhook_id: String = row.get("webhook_id");
        let url: String = row.get("url");
        let secret: String = row.get("secret");
        let event: String = row.get("event");
        let payload: String = row.get("payload");
        let attempts: i64 = row.get("attempts");
        let outcome = match check_target(state, &url).await {
            Err(error) => Err((None, error.message)),
            Ok(()) => {
                let timestamp = now / 1000;
                match http
                    .post(&url)
                    .header("content-type", "application/json")
                    .header(HEADER_EVENT, &event)
                    .header(HEADER_DELIVERY, &id)
                    .header(HEADER_SIGNATURE, sign(&secret, timestamp, &payload))
                    .body(payload.clone())
                    .send()
                    .await
                {
                    Ok(response) if response.status().is_success() => {
                        Ok(response.status().as_u16() as i64)
                    }
                    Ok(response) => Err((
                        Some(response.status().as_u16() as i64),
                        format!("answered {}", response.status()),
                    )),
                    Err(error) => Err((None, error.to_string())),
                }
            }
        };
        let now = now_ms();
        match outcome {
            Ok(status) => {
                sqlx::query(
                    "UPDATE webhook_deliveries SET status = $1, attempts = attempts + 1, delivered_at = $2, next_attempt_at = NULL, last_error = NULL WHERE id = $3",
                )
                .bind(status)
                .bind(now)
                .bind(&id)
                .execute(state.db.pool())
                .await?;
                sqlx::query(
                    "UPDATE webhooks SET last_delivery_at = $1, last_error = NULL WHERE id = $2",
                )
                .bind(now)
                .bind(&webhook_id)
                .execute(state.db.pool())
                .await?;
            }
            Err((status, error)) => {
                let attempts = attempts + 1;
                let next = (attempts < MAX_ATTEMPTS)
                    .then(|| now + 30_000 * 2_i64.pow(attempts.min(10) as u32));
                sqlx::query(
                    "UPDATE webhook_deliveries SET status = $1, attempts = $2, next_attempt_at = $3, last_error = $4 WHERE id = $5",
                )
                .bind(status)
                .bind(attempts)
                .bind(next)
                .bind(&error)
                .bind(&id)
                .execute(state.db.pool())
                .await?;
                sqlx::query("UPDATE webhooks SET last_error = $1 WHERE id = $2")
                    .bind(&error)
                    .bind(&webhook_id)
                    .execute(state.db.pool())
                    .await?;
            }
        }
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_signature_verifies_once_and_only_fresh() {
        let header = sign("secret", 1_000, "{\"a\":1}");
        assert!(verify("secret", &header, "{\"a\":1}", 1_100));
        assert!(!verify("secret", &header, "{\"a\":2}", 1_100));
        assert!(!verify("other", &header, "{\"a\":1}", 1_100));
        assert!(!verify("secret", &header, "{\"a\":1}", 2_000));
    }
}
