//! The change log of each space: devices push the rows they wrote and pull
//! the rows others wrote. Every version stays for history until pruned.

use anlg_server_protocol::{
    AcceptedChange, DeletedRecord, Event, PullResult, PulledChange, PushChanges, PushResult,
    RecordVersion, SyncChange, TokenScope,
};
use axum::extract::{Path, Query, State};
use axum::{Json, Router, routing::get, routing::post};
use serde::Deserialize;
use sqlx::Row;

use crate::auth::{Caller, require_space_write, space_role};
use crate::events::Audience;
use crate::util::now_ms;
use crate::{AppState, Error, Result};

const MAX_PAYLOAD_BYTES: usize = 8 * 1024 * 1024;
const MAX_CHANGES_PER_PUSH: usize = 1000;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/v1/spaces/{space_id}/changes", post(push).get(pull))
        .route("/v1/spaces/{space_id}/records/{*record_id}", get(versions))
        .route("/v1/spaces/{space_id}/restore", post(restore))
        .route("/v1/spaces/{space_id}/deleted", get(deleted))
}

async fn push(
    State(state): State<AppState>,
    caller: Caller,
    Path(space_id): Path<String>,
    Json(body): Json<PushChanges>,
) -> Result<Json<PushResult>> {
    require_space_write(&state, &caller, &space_id).await?;
    check_note_shares(&state, &caller, &space_id, &body.changes).await?;
    let result = append(&state, &space_id, caller.device_id.as_deref(), body.changes).await?;
    Ok(Json(result))
}

/// A note shared with someone as view or comment only stays read only for
/// them, whatever their role in the space. Only plain spaces name the rows.
async fn check_note_shares(
    state: &AppState,
    caller: &Caller,
    space_id: &str,
    changes: &[SyncChange],
) -> Result<()> {
    let limited: Vec<String> = sqlx::query_scalar(
        "SELECT resource_id FROM resource_shares
         WHERE space_id = $1 AND user_id = $2 AND kind = 'note' AND permission <> 'edit'",
    )
    .bind(space_id)
    .bind(&caller.user_id)
    .fetch_all(state.db.pool())
    .await?;
    if limited.is_empty() {
        return Ok(());
    }
    let blocked = changes.iter().any(|change| {
        matches!(
            change.table.as_deref(),
            Some("sessions") | Some("session_documents")
        ) && change
            .row_id
            .as_ref()
            .is_some_and(|row| limited.contains(row))
    });
    if blocked {
        return Err(Error::forbidden(
            "A note you changed is shared with you to view or comment only.",
        ));
    }
    Ok(())
}

/// Appends changes to a space's log and tells every member.
pub async fn append(
    state: &AppState,
    space_id: &str,
    device_id: Option<&str>,
    changes: Vec<SyncChange>,
) -> Result<PushResult> {
    if changes.len() > MAX_CHANGES_PER_PUSH {
        return Err(Error::bad_request(format!(
            "Push at most {MAX_CHANGES_PER_PUSH} changes at a time."
        )));
    }
    let encrypted: i64 = sqlx::query_scalar("SELECT encrypted FROM spaces WHERE id = $1")
        .bind(space_id)
        .fetch_one(state.db.pool())
        .await?;
    for change in &changes {
        if change.payload.len() > MAX_PAYLOAD_BYTES {
            return Err(Error::bad_request("A change is larger than 8 MB."));
        }
        let plain = crate::replica::is_plain(change);
        if encrypted == 1 && plain {
            return Err(Error::bad_request(
                "This space is encrypted: send sealed changes only.",
            ));
        }
        if encrypted == 0 && !plain {
            return Err(Error::bad_request(
                "This space is not encrypted: send the table and row of each change.",
            ));
        }
        if plain
            && change.record_id
                != anlg_server_sync::plain_record_id(
                    change.table.as_deref().unwrap_or_default(),
                    change.row_id.as_deref().unwrap_or_default(),
                )
        {
            return Err(Error::bad_request("record_id must be table/row_id."));
        }
    }

    let now = now_ms();
    let mut accepted = Vec::with_capacity(changes.len());
    let mut tx = state.db.pool().begin().await?;
    let mut head = 0;
    for change in &changes {
        head = sqlx::query_scalar(
            "UPDATE spaces SET head_seq = head_seq + 1 WHERE id = $1 RETURNING head_seq",
        )
        .bind(space_id)
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO changes (space_id, seq, record_id, table_name, row_id, deleted, payload, device_id, edited_at, created_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
        )
        .bind(space_id)
        .bind(head)
        .bind(&change.record_id)
        .bind(&change.table)
        .bind(&change.row_id)
        .bind(i64::from(change.deleted))
        .bind(&change.payload)
        .bind(device_id)
        .bind(change.edited_at)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO records (space_id, record_id, seq, deleted) VALUES ($1, $2, $3, $4)
             ON CONFLICT (space_id, record_id) DO UPDATE SET seq = excluded.seq, deleted = excluded.deleted",
        )
        .bind(space_id)
        .bind(&change.record_id)
        .bind(head)
        .bind(i64::from(change.deleted))
        .execute(&mut *tx)
        .await?;
        accepted.push(AcceptedChange {
            record_id: change.record_id.clone(),
            seq: head,
        });
    }
    if changes.is_empty() {
        head = sqlx::query_scalar("SELECT head_seq FROM spaces WHERE id = $1")
            .bind(space_id)
            .fetch_one(&mut *tx)
            .await?;
    }
    tx.commit().await?;

    if !changes.is_empty() {
        state.events.send(
            Audience::Space(space_id.to_string()),
            Event::Sync {
                space_id: space_id.to_string(),
                head_seq: head,
            },
        );
        if encrypted == 0 {
            crate::tasks::space_changed(state, space_id, &changes);
        }
    }
    Ok(PushResult {
        head_seq: head,
        accepted,
    })
}

#[derive(Deserialize)]
struct PullQuery {
    #[serde(default)]
    after: i64,
    limit: Option<i64>,
}

async fn pull(
    State(state): State<AppState>,
    caller: Caller,
    Path(space_id): Path<String>,
    Query(query): Query<PullQuery>,
) -> Result<Json<PullResult>> {
    caller.require(TokenScope::Read)?;
    space_role(&state, &caller, &space_id).await?;
    let limit = query.limit.unwrap_or(500).clamp(1, 2000);
    let (changes, head_seq) = latest_changes(&state, &space_id, query.after, limit).await?;
    Ok(Json(PullResult {
        has_more: changes.len() as i64 == limit,
        changes,
        head_seq,
    }))
}

/// The newest version of each record changed after `after`, in log order:
/// a device catching up needs where each row ended, not every step.
pub async fn latest_changes(
    state: &AppState,
    space_id: &str,
    after: i64,
    limit: i64,
) -> Result<(Vec<PulledChange>, i64)> {
    let rows = sqlx::query(
        "SELECT c.seq, c.record_id, c.table_name, c.row_id, c.deleted, c.payload, c.device_id, c.edited_at, c.created_at
         FROM records r JOIN changes c ON c.space_id = r.space_id AND c.seq = r.seq
         WHERE r.space_id = $1 AND r.seq > $2
         ORDER BY r.seq LIMIT $3",
    )
    .bind(space_id)
    .bind(after)
    .bind(limit)
    .fetch_all(state.db.pool())
    .await?;
    let head: i64 = sqlx::query_scalar("SELECT head_seq FROM spaces WHERE id = $1")
        .bind(space_id)
        .fetch_one(state.db.pool())
        .await?;
    Ok((rows.iter().map(pulled_from_row).collect(), head))
}

fn pulled_from_row(row: &sqlx::any::AnyRow) -> PulledChange {
    let deleted: i64 = row.get("deleted");
    PulledChange {
        seq: row.get("seq"),
        device_id: row.get("device_id"),
        created_at: row.get("created_at"),
        change: SyncChange {
            record_id: row.get("record_id"),
            table: row.get("table_name"),
            row_id: row.get("row_id"),
            deleted: deleted != 0,
            payload: row.get("payload"),
            edited_at: row.get("edited_at"),
        },
    }
}

async fn versions(
    State(state): State<AppState>,
    caller: Caller,
    Path((space_id, record_id)): Path<(String, String)>,
) -> Result<Json<Vec<RecordVersion>>> {
    caller.require(TokenScope::Read)?;
    space_role(&state, &caller, &space_id).await?;
    let rows = sqlx::query(
        "SELECT seq, deleted, payload, device_id, created_at FROM changes
         WHERE space_id = $1 AND record_id = $2 ORDER BY seq DESC LIMIT 200",
    )
    .bind(&space_id)
    .bind(&record_id)
    .fetch_all(state.db.pool())
    .await?;
    Ok(Json(
        rows.iter()
            .map(|r| {
                let deleted: i64 = r.get("deleted");
                RecordVersion {
                    seq: r.get("seq"),
                    deleted: deleted != 0,
                    payload: r.get("payload"),
                    device_id: r.get("device_id"),
                    created_at: r.get("created_at"),
                }
            })
            .collect(),
    ))
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RestoreRequest {
    pub record_id: String,
    pub seq: i64,
}

/// Brings back an earlier version as the newest one, sealed or not: the
/// server copies the version it kept, so it never needs to read it.
async fn restore(
    State(state): State<AppState>,
    caller: Caller,
    Path(space_id): Path<String>,
    Json(body): Json<RestoreRequest>,
) -> Result<Json<PushResult>> {
    require_space_write(&state, &caller, &space_id).await?;
    let row = sqlx::query(
        "SELECT seq, record_id, table_name, row_id, deleted, payload, device_id, edited_at, created_at
         FROM changes WHERE space_id = $1 AND record_id = $2 AND seq = $3",
    )
    .bind(&space_id)
    .bind(&body.record_id)
    .bind(body.seq)
    .fetch_optional(state.db.pool())
    .await?
    .ok_or_else(|| Error::not_found("version"))?;
    let mut change = pulled_from_row(&row).change;
    if change.deleted {
        return Err(Error::bad_request(
            "That version is a delete; pick one before it.",
        ));
    }
    change.edited_at = now_ms();
    let result = append(&state, &space_id, caller.device_id.as_deref(), vec![change]).await?;
    Ok(Json(result))
}

async fn deleted(
    State(state): State<AppState>,
    caller: Caller,
    Path(space_id): Path<String>,
) -> Result<Json<Vec<DeletedRecord>>> {
    caller.require(TokenScope::Read)?;
    space_role(&state, &caller, &space_id).await?;
    let rows = sqlx::query(
        "SELECT r.record_id, c.table_name, c.row_id, c.created_at,
           (SELECT p.payload FROM changes p WHERE p.space_id = r.space_id AND p.record_id = r.record_id
              AND p.deleted = 0 ORDER BY p.seq DESC LIMIT 1) AS last_payload
         FROM records r JOIN changes c ON c.space_id = r.space_id AND c.seq = r.seq
         WHERE r.space_id = $1 AND r.deleted = 1
         ORDER BY r.seq DESC LIMIT 500",
    )
    .bind(&space_id)
    .fetch_all(state.db.pool())
    .await?;
    Ok(Json(
        rows.iter()
            .filter_map(|r| {
                Some(DeletedRecord {
                    record_id: r.get("record_id"),
                    table: r.get("table_name"),
                    row_id: r.get("row_id"),
                    deleted_at: r.get("created_at"),
                    last_payload: r.get::<Option<String>, _>("last_payload")?,
                })
            })
            .collect(),
    ))
}

/// Keeps the newest `keep` versions of each record, and always its newest.
pub async fn prune_versions(state: &AppState, keep: i64) -> Result<u64> {
    let result = sqlx::query(
        "DELETE FROM changes WHERE EXISTS (
           SELECT 1 FROM changes newer
           WHERE newer.space_id = changes.space_id AND newer.record_id = changes.record_id
             AND newer.seq > changes.seq
           GROUP BY newer.space_id, newer.record_id
           HAVING COUNT(*) >= $1
         )",
    )
    .bind(keep.max(1))
    .execute(state.db.pool())
    .await?;
    Ok(result.rows_affected())
}
