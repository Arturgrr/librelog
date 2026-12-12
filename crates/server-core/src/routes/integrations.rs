//! Webhooks and ready-made destinations: an Obsidian folder, Notion, and a
//! calendar feed of a space's meetings.

use anlg_server_protocol::{
    CreateDestination, CreateWebhook, CreatedWebhook, Destination, DestinationKind, TokenScope,
    UpdateWebhook, Webhook, WebhookDelivery, WebhookEvent, enum_str, parse_enum,
};
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use axum::{Json, Router, routing::delete, routing::get, routing::post};
use serde_json::{Value, json};
use sqlx::Row;

use crate::auth::{Caller, space_role};
use crate::util::{new_id, new_secret, now_ms};
use crate::{AppState, Error, Result};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/v1/webhooks", get(list_webhooks).post(create_webhook))
        .route(
            "/v1/webhooks/{id}",
            axum::routing::patch(update_webhook).delete(delete_webhook),
        )
        .route("/v1/webhooks/{id}/deliveries", get(deliveries))
        .route("/v1/webhooks/{id}/test", post(test_webhook))
        .route(
            "/v1/destinations",
            get(list_destinations).post(create_destination),
        )
        .route("/v1/destinations/{id}", delete(delete_destination))
        .route("/v1/destinations/{id}/run", post(run_destination))
        .route("/feeds/{token}", get(calendar_feed))
}

fn webhook_from_row(row: &sqlx::any::AnyRow) -> Webhook {
    let events: String = row.get("events");
    let enabled: i64 = row.get("enabled");
    Webhook {
        id: row.get("id"),
        url: row.get("url"),
        space_id: row.get("space_id"),
        events: serde_json::from_str(&events).unwrap_or_default(),
        enabled: enabled != 0,
        created_at: row.get("created_at"),
        last_delivery_at: row.get("last_delivery_at"),
        last_error: row.get("last_error"),
    }
}

async fn own_webhook(state: &AppState, caller: &Caller, id: &str) -> Result<Webhook> {
    let row = sqlx::query("SELECT * FROM webhooks WHERE id = $1 AND user_id = $2")
        .bind(id)
        .bind(&caller.user_id)
        .fetch_optional(state.db.pool())
        .await?
        .ok_or_else(|| Error::not_found("webhook"))?;
    Ok(webhook_from_row(&row))
}

async fn list_webhooks(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<Vec<Webhook>>> {
    caller.require(TokenScope::Read)?;
    let rows = sqlx::query("SELECT * FROM webhooks WHERE user_id = $1 ORDER BY created_at")
        .bind(&caller.user_id)
        .fetch_all(state.db.pool())
        .await?;
    Ok(Json(rows.iter().map(webhook_from_row).collect()))
}

async fn create_webhook(
    State(state): State<AppState>,
    caller: Caller,
    Json(body): Json<CreateWebhook>,
) -> Result<Json<CreatedWebhook>> {
    caller.require(TokenScope::Write)?;
    if body.events.is_empty() {
        return Err(Error::bad_request("Pick at least one event."));
    }
    if let Some(space_id) = &body.space_id {
        space_role(&state, &caller, space_id).await?;
    }
    crate::webhooks::check_target(&state, &body.url).await?;
    let id = new_id();
    let secret = new_secret("whsec");
    sqlx::query(
        "INSERT INTO webhooks (id, user_id, space_id, url, secret, events, created_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(&id)
    .bind(&caller.user_id)
    .bind(&body.space_id)
    .bind(&body.url)
    .bind(&secret)
    .bind(serde_json::to_string(&body.events)?)
    .bind(now_ms())
    .execute(state.db.pool())
    .await?;
    Ok(Json(CreatedWebhook {
        webhook: own_webhook(&state, &caller, &id).await?,
        secret,
    }))
}

async fn update_webhook(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
    Json(body): Json<UpdateWebhook>,
) -> Result<Json<Webhook>> {
    caller.require(TokenScope::Write)?;
    own_webhook(&state, &caller, &id).await?;
    if let Some(url) = &body.url {
        crate::webhooks::check_target(&state, url).await?;
        sqlx::query("UPDATE webhooks SET url = $1 WHERE id = $2")
            .bind(url)
            .bind(&id)
            .execute(state.db.pool())
            .await?;
    }
    if let Some(events) = &body.events {
        sqlx::query("UPDATE webhooks SET events = $1 WHERE id = $2")
            .bind(serde_json::to_string(events)?)
            .bind(&id)
            .execute(state.db.pool())
            .await?;
    }
    if let Some(enabled) = body.enabled {
        sqlx::query("UPDATE webhooks SET enabled = $1 WHERE id = $2")
            .bind(i64::from(enabled))
            .bind(&id)
            .execute(state.db.pool())
            .await?;
    }
    Ok(Json(own_webhook(&state, &caller, &id).await?))
}

async fn delete_webhook(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> Result<StatusCode> {
    caller.require(TokenScope::Write)?;
    own_webhook(&state, &caller, &id).await?;
    sqlx::query("DELETE FROM webhook_deliveries WHERE webhook_id = $1")
        .bind(&id)
        .execute(state.db.pool())
        .await?;
    sqlx::query("DELETE FROM webhooks WHERE id = $1")
        .bind(&id)
        .execute(state.db.pool())
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn deliveries(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> Result<Json<Vec<WebhookDelivery>>> {
    caller.require(TokenScope::Read)?;
    own_webhook(&state, &caller, &id).await?;
    let rows = sqlx::query(
        "SELECT * FROM webhook_deliveries WHERE webhook_id = $1 ORDER BY created_at DESC LIMIT 100",
    )
    .bind(&id)
    .fetch_all(state.db.pool())
    .await?;
    Ok(Json(
        rows.iter()
            .map(|r| {
                let event: String = r.get("event");
                WebhookDelivery {
                    id: r.get("id"),
                    event: parse_enum(&event).unwrap_or(WebhookEvent::JobFailed),
                    status: r.get("status"),
                    attempts: r.get("attempts"),
                    delivered_at: r.get("delivered_at"),
                    last_error: r.get("last_error"),
                    created_at: r.get("created_at"),
                }
            })
            .collect(),
    ))
}

/// Sends a sample `note_changed` delivery to just this webhook.
async fn test_webhook(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> Result<StatusCode> {
    caller.require(TokenScope::Write)?;
    let webhook = own_webhook(&state, &caller, &id).await?;
    let delivery = new_id();
    let event = webhook
        .events
        .first()
        .copied()
        .unwrap_or(WebhookEvent::NoteChanged);
    let payload = anlg_server_protocol::WebhookPayload {
        id: delivery.clone(),
        event,
        created_at: now_ms(),
        data: json!({ "test": true }),
    };
    sqlx::query(
        "INSERT INTO webhook_deliveries (id, webhook_id, event, payload, attempts, next_attempt_at, created_at)
         VALUES ($1, $2, $3, $4, 0, $5, $5)",
    )
    .bind(&delivery)
    .bind(&id)
    .bind(enum_str(&event))
    .bind(serde_json::to_string(&payload)?)
    .bind(now_ms())
    .execute(state.db.pool())
    .await?;
    state.wake_webhooks.notify_one();
    Ok(StatusCode::ACCEPTED)
}

async fn destination_from_row(state: &AppState, row: &sqlx::any::AnyRow) -> Destination {
    let kind: String = row.get("kind");
    let config: String = row.get("config");
    let enabled: i64 = row.get("enabled");
    let token: Option<String> = row.get("feed_token");
    let mut config: Value = serde_json::from_str(&config).unwrap_or_default();
    if let Some(object) = config.as_object_mut()
        && object.contains_key("token")
    {
        object.insert("token".into(), Value::String("••••".into()));
    }
    let base = state.config.api_url.clone().unwrap_or_default();
    Destination {
        id: row.get("id"),
        kind: parse_enum(&kind).unwrap_or(DestinationKind::Calendar),
        space_id: row.get("space_id"),
        name: row.get("name"),
        config,
        enabled: enabled != 0,
        last_run_at: row.get("last_run_at"),
        last_error: row.get("last_error"),
        feed_url: token.map(|t| format!("{}/feeds/{t}.ics", base.trim_end_matches('/'))),
    }
}

async fn list_destinations(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<Vec<Destination>>> {
    caller.require(TokenScope::Read)?;
    let rows = sqlx::query("SELECT * FROM destinations WHERE user_id = $1 ORDER BY created_at")
        .bind(&caller.user_id)
        .fetch_all(state.db.pool())
        .await?;
    let mut out = Vec::new();
    for row in &rows {
        out.push(destination_from_row(&state, row).await);
    }
    Ok(Json(out))
}

async fn create_destination(
    State(state): State<AppState>,
    caller: Caller,
    Json(body): Json<CreateDestination>,
) -> Result<Json<Destination>> {
    caller.require(TokenScope::Write)?;
    space_role(&state, &caller, &body.space_id).await?;
    let encrypted: i64 = sqlx::query_scalar("SELECT encrypted FROM spaces WHERE id = $1")
        .bind(&body.space_id)
        .fetch_one(state.db.pool())
        .await?;
    if encrypted == 1 {
        return Err(Error::bad_request(
            "The server cannot read an encrypted space, so it cannot send it anywhere.",
        ));
    }
    match body.kind {
        DestinationKind::Obsidian => {
            if !state.policy.allow_server_folders() {
                return Err(Error::bad_request(
                    "This server does not write to folders on its disk.",
                ));
            }
            let folder = body
                .config
                .get("folder")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if !std::path::Path::new(folder).is_absolute() {
                return Err(Error::bad_request(
                    "Give the vault's folder as an absolute path on the server.",
                ));
            }
        }
        DestinationKind::Notion => {
            if body.config.get("token").and_then(Value::as_str).is_none()
                || body
                    .config
                    .get("parentPageId")
                    .and_then(Value::as_str)
                    .is_none()
            {
                return Err(Error::bad_request(
                    "Notion needs a token and a parentPageId.",
                ));
            }
        }
        DestinationKind::Calendar => {}
    }
    let id = new_id();
    let feed_token = (body.kind == DestinationKind::Calendar).then(|| new_secret("cal"));
    sqlx::query(
        "INSERT INTO destinations (id, user_id, space_id, kind, name, config, feed_token, created_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(&id)
    .bind(&caller.user_id)
    .bind(&body.space_id)
    .bind(enum_str(&body.kind))
    .bind(body.name.trim())
    .bind(body.config.to_string())
    .bind(&feed_token)
    .bind(now_ms())
    .execute(state.db.pool())
    .await?;
    let row = sqlx::query("SELECT * FROM destinations WHERE id = $1")
        .bind(&id)
        .fetch_one(state.db.pool())
        .await?;
    Ok(Json(destination_from_row(&state, &row).await))
}

async fn delete_destination(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> Result<StatusCode> {
    caller.require(TokenScope::Write)?;
    let result = sqlx::query("DELETE FROM destinations WHERE id = $1 AND user_id = $2")
        .bind(&id)
        .bind(&caller.user_id)
        .execute(state.db.pool())
        .await?;
    if result.rows_affected() == 0 {
        return Err(Error::not_found("destination"));
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn run_destination(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> Result<StatusCode> {
    caller.require(TokenScope::Write)?;
    let space_id: String =
        sqlx::query_scalar("SELECT space_id FROM destinations WHERE id = $1 AND user_id = $2")
            .bind(&id)
            .bind(&caller.user_id)
            .fetch_optional(state.db.pool())
            .await?
            .ok_or_else(|| Error::not_found("destination"))?;
    crate::tasks::run_destinations(&state, &space_id, Some(&id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// An iCalendar feed of the space's meetings; its address is the secret.
async fn calendar_feed(
    State(state): State<AppState>,
    Path(token): Path<String>,
) -> Result<impl IntoResponse> {
    let token = token.trim_end_matches(".ics");
    let row = sqlx::query(
        "SELECT space_id, name FROM destinations WHERE feed_token = $1 AND enabled = 1 AND kind = 'calendar'",
    )
    .bind(token)
    .fetch_optional(state.db.pool())
    .await?
    .ok_or_else(|| Error::not_found("feed"))?;
    let space_id: String = row.get("space_id");
    let name: String = row.get("name");
    state.replicas.catch_up(&state, &space_id).await?;
    let replica = state.replicas.get(&space_id).await?;
    let sessions: Vec<(String, String, String, String)> = sqlx::query_as(
        "SELECT id, title, started_at, ended_at FROM sessions
         WHERE deleted_at IS NULL AND trashed_at IS NULL AND started_at <> ''
         ORDER BY started_at DESC LIMIT 1000",
    )
    .fetch_all(replica.pool())
    .await?;
    Ok((
        [(header::CONTENT_TYPE, "text/calendar; charset=utf-8")],
        ics(&name, &sessions),
    ))
}

fn ics_time(value: &str) -> Option<String> {
    // "2026-12-12T03:19:06.123Z" -> "20261212T031906Z"
    let digits: String = value
        .chars()
        .take(19)
        .filter(|c| c.is_ascii_digit() || *c == 'T')
        .collect();
    (digits.len() == 15).then(|| format!("{digits}Z"))
}

fn ics_text(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace(';', "\\;")
        .replace(',', "\\,")
        .replace('\n', "\\n")
}

pub fn ics(name: &str, sessions: &[(String, String, String, String)]) -> String {
    let mut out = format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Librelog//Server//EN\r\nX-WR-CALNAME:{}\r\n",
        ics_text(name)
    );
    for (id, title, started, ended) in sessions {
        let Some(start) = ics_time(started) else {
            continue;
        };
        let end = ics_time(ended).unwrap_or_else(|| start.clone());
        let title = if title.trim().is_empty() {
            "Meeting"
        } else {
            title
        };
        out.push_str(&format!(
            "BEGIN:VEVENT\r\nUID:{id}@librelog\r\nDTSTAMP:{start}\r\nDTSTART:{start}\r\nDTEND:{end}\r\nSUMMARY:{}\r\nEND:VEVENT\r\n",
            ics_text(title)
        ));
    }
    out.push_str("END:VCALENDAR\r\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_feed_lists_meetings_with_utc_times_and_escaped_titles() {
        let feed = ics(
            "Work",
            &[(
                "s1".into(),
                "Plan, review; ship".into(),
                "2026-12-12T03:19:06.123Z".into(),
                "2026-12-12T04:00:00.000Z".into(),
            )],
        );
        assert!(feed.contains("DTSTART:20261212T031906Z"));
        assert!(feed.contains("DTEND:20261212T040000Z"));
        assert!(feed.contains("SUMMARY:Plan\\, review\\; ship"));
    }
}
