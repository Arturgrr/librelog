//! Real-time: the app's event stream, and live editing rooms that relay Yjs
//! updates between the people editing a note. The server stores updates as
//! opaque bytes, sealed in an encrypted space, and never merges them.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use anlg_server_protocol::{Event, LiveUpdate, TokenScope};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::response::Response;
use axum::{Json, Router, routing::get, routing::post};
use serde::Deserialize;
use sqlx::Row;
use tokio::sync::broadcast;

use crate::auth::{Caller, require_space_write, space_role};
use crate::events::Audience;
use crate::util::now_ms;
use crate::{AppState, Error, Result};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/v1/events", get(events))
        .route("/v1/live/{space_id}/{doc_id}", get(live))
        .route("/v1/live/{space_id}/{doc_id}/updates", get(live_updates))
        .route("/v1/live/{space_id}/{doc_id}/compact", post(compact))
}

async fn member_spaces(state: &AppState, user_id: &str) -> HashSet<String> {
    sqlx::query_scalar::<_, String>("SELECT space_id FROM space_members WHERE user_id = $1")
        .bind(user_id)
        .fetch_all(state.db.pool())
        .await
        .unwrap_or_default()
        .into_iter()
        .collect()
}

async fn events(
    State(state): State<AppState>,
    caller: Caller,
    upgrade: WebSocketUpgrade,
) -> Result<Response> {
    caller.require(TokenScope::Read)?;
    Ok(upgrade.on_upgrade(move |socket| stream_events(state, caller, socket)))
}

async fn still_valid(state: &AppState, caller: &Caller) -> bool {
    match &caller.device_id {
        Some(device) => sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM devices WHERE id = $1 AND revoked_at IS NULL",
        )
        .bind(device)
        .fetch_one(state.db.pool())
        .await
        .is_ok_and(|n| n > 0),
        None => true,
    }
}

async fn stream_events(state: AppState, caller: Caller, mut socket: WebSocket) {
    let mut receiver = state.events.subscribe();
    let mut spaces = member_spaces(&state, &caller.user_id).await;
    let mut ping = tokio::time::interval(std::time::Duration::from_secs(25));
    loop {
        tokio::select! {
            message = receiver.recv() => {
                let message = match message {
                    Ok(message) => message,
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => break,
                };
                let (audience, event) = &*message;
                if matches!(event, Event::Space { .. } | Event::Devices) {
                    spaces = member_spaces(&state, &caller.user_id).await;
                    if !still_valid(&state, &caller).await {
                        let _ = socket.send(Message::Close(None)).await;
                        break;
                    }
                }
                let deliver = match audience {
                    Audience::User(id) => *id == caller.user_id,
                    Audience::Space(id) => spaces.contains(id),
                    Audience::Admins => caller.is_admin(),
                };
                if deliver {
                    let Ok(text) = serde_json::to_string(event) else { continue };
                    if socket.send(Message::Text(text.into())).await.is_err() {
                        break;
                    }
                }
            }
            incoming = socket.recv() => {
                match incoming {
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    _ => {}
                }
            }
            _ = ping.tick() => {
                if !still_valid(&state, &caller).await {
                    let _ = socket.send(Message::Close(None)).await;
                    break;
                }
                if socket.send(Message::Ping(Default::default())).await.is_err() {
                    break;
                }
            }
        }
    }
}

type Room = broadcast::Sender<(i64, String, Option<String>)>;

#[derive(Default)]
pub struct LiveRooms {
    rooms: Mutex<HashMap<String, Room>>,
}

impl LiveRooms {
    fn room(&self, doc: &str) -> Room {
        let mut rooms = self.rooms.lock().unwrap();
        rooms.retain(|_, room| room.receiver_count() > 0);
        rooms
            .entry(doc.to_string())
            .or_insert_with(|| broadcast::channel(256).0)
            .clone()
    }
}

fn room_key(space_id: &str, doc_id: &str) -> String {
    format!("{space_id}/{doc_id}")
}

#[derive(Deserialize)]
struct LiveQuery {
    #[serde(default)]
    after: i64,
}

async fn stored_updates(
    state: &AppState,
    space_id: &str,
    doc_id: &str,
    after: i64,
) -> Result<Vec<LiveUpdate>> {
    let rows = sqlx::query(
        "SELECT seq, update_b64, device_id, created_at FROM live_updates
         WHERE doc_id = $1 AND space_id = $2 AND seq > $3 ORDER BY seq",
    )
    .bind(doc_id)
    .bind(space_id)
    .bind(after)
    .fetch_all(state.db.pool())
    .await?;
    Ok(rows
        .iter()
        .map(|r| LiveUpdate {
            seq: r.get("seq"),
            update: r.get("update_b64"),
            device_id: r.get("device_id"),
            created_at: r.get("created_at"),
        })
        .collect())
}

async fn live_updates(
    State(state): State<AppState>,
    caller: Caller,
    Path((space_id, doc_id)): Path<(String, String)>,
    Query(query): Query<LiveQuery>,
) -> Result<Json<Vec<LiveUpdate>>> {
    caller.require(TokenScope::Read)?;
    space_role(&state, &caller, &space_id).await?;
    Ok(Json(
        stored_updates(&state, &space_id, &doc_id, query.after).await?,
    ))
}

async fn append_update(
    state: &AppState,
    space_id: &str,
    doc_id: &str,
    update: &str,
    device_id: Option<&str>,
) -> Result<i64> {
    if update.len() > 4 * 1024 * 1024 || crate::util::b64_decode(update).is_none() {
        return Err(Error::bad_request(
            "Send each update as URL-safe base64, up to 4 MB.",
        ));
    }
    let mut tx = state.db.pool().begin().await?;
    // Writers of a space take turns from here: this reads before it writes.
    sqlx::query("UPDATE spaces SET head_seq = head_seq WHERE id = $1")
        .bind(space_id)
        .execute(&mut *tx)
        .await?;
    let seq: i64 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(seq), 0) + 1 FROM live_updates WHERE doc_id = $1 AND space_id = $2",
    )
    .bind(doc_id)
    .bind(space_id)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO live_updates (doc_id, space_id, seq, update_b64, device_id, created_at)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(doc_id)
    .bind(space_id)
    .bind(seq)
    .bind(update)
    .bind(device_id)
    .bind(now_ms())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(seq)
}

/// Opens a room: stored updates first, then new ones as they come. Text
/// frames carry base64 updates; read-only members only listen.
async fn live(
    State(state): State<AppState>,
    caller: Caller,
    Path((space_id, doc_id)): Path<(String, String)>,
    Query(query): Query<LiveQuery>,
    upgrade: WebSocketUpgrade,
) -> Result<Response> {
    caller.require(TokenScope::Read)?;
    let role = space_role(&state, &caller, &space_id).await?;
    let can_write = role.can_write() && caller.has(TokenScope::Write);
    Ok(upgrade.on_upgrade(move |socket| {
        live_room(
            state,
            caller,
            space_id,
            doc_id,
            query.after,
            can_write,
            socket,
        )
    }))
}

async fn live_room(
    state: AppState,
    caller: Caller,
    space_id: String,
    doc_id: String,
    after: i64,
    can_write: bool,
    mut socket: WebSocket,
) {
    let room = state.live.room(&room_key(&space_id, &doc_id));
    let mut receiver = room.subscribe();
    let Ok(backlog) = stored_updates(&state, &space_id, &doc_id, after).await else {
        return;
    };
    for update in backlog {
        let Ok(text) = serde_json::to_string(&update) else {
            continue;
        };
        if socket.send(Message::Text(text.into())).await.is_err() {
            return;
        }
    }
    loop {
        tokio::select! {
            relayed = receiver.recv() => {
                let Ok((seq, update, device_id)) = relayed else { continue };
                if device_id.is_some() && device_id == caller.device_id {
                    continue;
                }
                let update = LiveUpdate { seq, update, device_id, created_at: now_ms() };
                let Ok(text) = serde_json::to_string(&update) else { continue };
                if socket.send(Message::Text(text.into())).await.is_err() {
                    break;
                }
            }
            incoming = socket.recv() => {
                match incoming {
                    Some(Ok(Message::Text(text))) if can_write => {
                        let update = text.trim().to_string();
                        match append_update(&state, &space_id, &doc_id, &update, caller.device_id.as_deref()).await {
                            Ok(seq) => {
                                let _ = room.send((seq, update, caller.device_id.clone()));
                                state.events.send(Audience::Space(space_id.clone()), Event::Live { doc_id: doc_id.clone() });
                            }
                            Err(error) => {
                                let _ = socket.send(Message::Text(serde_json::json!({"error": error.message}).to_string().into())).await;
                            }
                        }
                    }
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    _ => {}
                }
            }
        }
    }
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CompactLive {
    /// A Yjs update that holds everything up to `upto_seq`.
    pub update: String,
    pub upto_seq: i64,
}

/// Replaces the updates up to a point with one snapshot, so joining stays fast.
async fn compact(
    State(state): State<AppState>,
    caller: Caller,
    Path((space_id, doc_id)): Path<(String, String)>,
    Json(body): Json<CompactLive>,
) -> Result<Json<Vec<LiveUpdate>>> {
    require_space_write(&state, &caller, &space_id).await?;
    if crate::util::b64_decode(&body.update).is_none() {
        return Err(Error::bad_request("The snapshot is not base64."));
    }
    let mut tx = state.db.pool().begin().await?;
    sqlx::query("DELETE FROM live_updates WHERE doc_id = $1 AND space_id = $2 AND seq <= $3")
        .bind(&doc_id)
        .bind(&space_id)
        .bind(body.upto_seq)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO live_updates (doc_id, space_id, seq, update_b64, device_id, created_at)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(&doc_id)
    .bind(&space_id)
    .bind(body.upto_seq)
    .bind(&body.update)
    .bind(&caller.device_id)
    .bind(now_ms())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(stored_updates(&state, &space_id, &doc_id, 0).await?))
}
