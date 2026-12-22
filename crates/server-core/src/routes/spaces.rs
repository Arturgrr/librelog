//! Spaces, their members, invitations, key grants and shared folders.
//!
//! The table design and rules follow Anarlog's workspace migrations
//! (owner, admin and member roles; invitations stored as a hash with a
//! 30-day life; key grants retired when someone leaves), rewritten without
//! Supabase: checks live here instead of in row-level security.

use anlg_server_protocol::{
    AcceptInvitation, Comment, CommentTarget, CreateComment, CreateInvitation, CreateResourceShare,
    CreateSpace, CreatedInvitation, Event, Invitation, KeyGrant, Member, Permission, PutKeyGrants,
    ResourceShare, Space, SpaceRole, TokenScope, UpdateMember, UpdateSpace, enum_str, parse_enum,
};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::{Json, Router, routing::delete, routing::get, routing::post};
use serde::Deserialize;
use sqlx::Row;

use crate::auth::{Caller, require_space_manage, space_role};
use crate::events::Audience;
use crate::util::{new_id, new_secret, now_ms, sha256_hex};
use crate::{AppState, Error, Result};

pub const INVITATION_TTL_MS: i64 = 30 * 24 * 60 * 60 * 1000;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/v1/spaces", get(list).post(create))
        .route(
            "/v1/spaces/{space_id}",
            get(one).patch(update).delete(remove),
        )
        .route("/v1/spaces/{space_id}/members", get(members))
        .route(
            "/v1/spaces/{space_id}/members/{user_id}",
            axum::routing::patch(update_member).delete(remove_member),
        )
        .route(
            "/v1/spaces/{space_id}/invitations",
            get(invitations).post(invite),
        )
        .route(
            "/v1/spaces/{space_id}/invitations/{id}",
            delete(revoke_invitation),
        )
        .route("/v1/invitations/preview", post(preview))
        .route("/v1/invitations/accept", post(accept))
        .route(
            "/v1/spaces/{space_id}/keys",
            get(key_grants).put(put_key_grants),
        )
        .route("/v1/spaces/{space_id}/shares", get(shares).post(share))
        .route("/v1/spaces/{space_id}/shares/{id}", delete(unshare))
        .route("/v1/shared", get(shared_with_me))
        .route(
            "/v1/spaces/{space_id}/comments",
            get(note_comments).post(add_note_comment),
        )
        .route(
            "/v1/spaces/{space_id}/comments/{id}",
            axum::routing::patch(resolve_comment).delete(delete_comment),
        )
}

async fn space_for(state: &AppState, caller: &Caller, space_id: &str) -> Result<Space> {
    let row = sqlx::query(
        "SELECT s.*, m.role,
           (SELECT COUNT(*) FROM space_members x WHERE x.space_id = s.id) AS member_count
         FROM spaces s JOIN space_members m ON m.space_id = s.id
         WHERE s.id = $1 AND m.user_id = $2 AND s.deleted_at IS NULL",
    )
    .bind(space_id)
    .bind(&caller.user_id)
    .fetch_optional(state.db.pool())
    .await?
    .ok_or_else(|| Error::not_found("space"))?;
    Ok(space_from_row(&row))
}

fn space_from_row(row: &sqlx::any::AnyRow) -> Space {
    let encrypted: i64 = row.get("encrypted");
    let processing: i64 = row.get("processing_allowed");
    let role: String = row.get("role");
    Space {
        id: row.get("id"),
        name: row.get("name"),
        encrypted: encrypted != 0,
        processing_allowed: processing != 0,
        role: parse_enum(&role).unwrap_or(SpaceRole::Viewer),
        head_seq: row.get("head_seq"),
        member_count: row.get("member_count"),
        created_at: row.get("created_at"),
        key_id: row.get("key_id"),
        upload_recordings: row.get::<i64, _>("upload_recordings") != 0,
        upload_attachments: row.get::<i64, _>("upload_attachments") != 0,
        team: row.get::<i64, _>("team") != 0,
    }
}

async fn list(State(state): State<AppState>, caller: Caller) -> Result<Json<Vec<Space>>> {
    caller.require(TokenScope::Read)?;
    let rows = sqlx::query(
        "SELECT s.*, m.role,
           (SELECT COUNT(*) FROM space_members x WHERE x.space_id = s.id) AS member_count
         FROM spaces s JOIN space_members m ON m.space_id = s.id
         WHERE m.user_id = $1 AND s.deleted_at IS NULL ORDER BY s.created_at",
    )
    .bind(&caller.user_id)
    .fetch_all(state.db.pool())
    .await?;
    Ok(Json(rows.iter().map(space_from_row).collect()))
}

async fn one(
    State(state): State<AppState>,
    caller: Caller,
    Path(space_id): Path<String>,
) -> Result<Json<Space>> {
    caller.require(TokenScope::Read)?;
    Ok(Json(space_for(&state, &caller, &space_id).await?))
}

async fn create(
    State(state): State<AppState>,
    caller: Caller,
    Json(body): Json<CreateSpace>,
) -> Result<Json<Space>> {
    caller.require(TokenScope::Write)?;
    let name = body.name.trim();
    if name.is_empty() {
        return Err(Error::bad_request("Name the space."));
    }
    state
        .policy
        .check_new_space(&state, &caller.user_id, body.team)
        .await?;
    let encrypted = body.encrypted.unwrap_or(state.policy.e2ee_default());
    let id = new_id();
    let now = now_ms();
    let mut tx = state.db.pool().begin().await?;
    sqlx::query(
        "INSERT INTO spaces (id, name, owner_user_id, encrypted, processing_allowed, key_id, created_at, team, upload_recordings, upload_attachments)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $9)",
    )
    .bind(&id)
    .bind(name)
    .bind(&caller.user_id)
    .bind(i64::from(encrypted))
    .bind(i64::from(!encrypted))
    .bind(&body.key_id)
    .bind(now)
    .bind(i64::from(body.team))
    // The server cannot open what an encrypted space holds, so files stay out.
    .bind(i64::from(body.team && !encrypted))
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO space_members (space_id, user_id, role, joined_at) VALUES ($1, $2, 'owner', $3)",
    )
    .bind(&id)
    .bind(&caller.user_id)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(space_for(&state, &caller, &id).await?))
}

async fn update(
    State(state): State<AppState>,
    caller: Caller,
    Path(space_id): Path<String>,
    Json(body): Json<UpdateSpace>,
) -> Result<Json<Space>> {
    let role = require_space_manage(&state, &caller, &space_id).await?;
    if let Some(name) = body.name.filter(|n| !n.trim().is_empty()) {
        sqlx::query("UPDATE spaces SET name = $1 WHERE id = $2")
            .bind(name.trim())
            .bind(&space_id)
            .execute(state.db.pool())
            .await?;
    }
    for (column, value) in [
        ("processing_allowed", body.processing_allowed),
        ("upload_recordings", body.upload_recordings),
        ("upload_attachments", body.upload_attachments),
    ] {
        if let Some(value) = value {
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "UPDATE spaces SET {column} = $1 WHERE id = $2"
            )))
            .bind(i64::from(value))
            .bind(&space_id)
            .execute(state.db.pool())
            .await?;
        }
    }
    if let Some(new_owner) = body.owner_user_id {
        if role != SpaceRole::Owner {
            return Err(Error::forbidden("Only the owner can hand the space over."));
        }
        let member: Option<String> = sqlx::query_scalar(
            "SELECT role FROM space_members WHERE space_id = $1 AND user_id = $2",
        )
        .bind(&space_id)
        .bind(&new_owner)
        .fetch_optional(state.db.pool())
        .await?;
        if member.is_none() {
            return Err(Error::bad_request("Hand the space to one of its members."));
        }
        let mut tx = state.db.pool().begin().await?;
        sqlx::query("UPDATE space_members SET role = 'admin' WHERE space_id = $1 AND user_id = $2")
            .bind(&space_id)
            .bind(&caller.user_id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE space_members SET role = 'owner' WHERE space_id = $1 AND user_id = $2")
            .bind(&space_id)
            .bind(&new_owner)
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE spaces SET owner_user_id = $1 WHERE id = $2")
            .bind(&new_owner)
            .bind(&space_id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
    }
    notify_space(&state, &space_id);
    Ok(Json(space_for(&state, &caller, &space_id).await?))
}

async fn remove(
    State(state): State<AppState>,
    caller: Caller,
    Path(space_id): Path<String>,
) -> Result<StatusCode> {
    let role = require_space_manage(&state, &caller, &space_id).await?;
    if role != SpaceRole::Owner {
        return Err(Error::forbidden("Only the owner can delete the space."));
    }
    sqlx::query("UPDATE spaces SET deleted_at = $1 WHERE id = $2")
        .bind(now_ms())
        .bind(&space_id)
        .execute(state.db.pool())
        .await?;
    for table in [
        "changes",
        "records",
        "key_grants",
        "resource_shares",
        "live_updates",
    ] {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE space_id = $1"
        )))
        .bind(&space_id)
        .execute(state.db.pool())
        .await?;
    }
    state.replicas.remove(&space_id).await?;
    notify_space(&state, &space_id);
    Ok(StatusCode::NO_CONTENT)
}

fn notify_space(state: &AppState, space_id: &str) {
    state.events.send(
        Audience::Space(space_id.to_string()),
        Event::Space {
            space_id: space_id.to_string(),
        },
    );
}

async fn members(
    State(state): State<AppState>,
    caller: Caller,
    Path(space_id): Path<String>,
) -> Result<Json<Vec<Member>>> {
    caller.require(TokenScope::Read)?;
    space_role(&state, &caller, &space_id).await?;
    let rows = sqlx::query(
        "SELECT m.user_id, m.role, m.joined_at, u.name, u.email, u.identity_public_key
         FROM space_members m JOIN users u ON u.id = m.user_id
         WHERE m.space_id = $1 ORDER BY m.joined_at",
    )
    .bind(&space_id)
    .fetch_all(state.db.pool())
    .await?;
    Ok(Json(
        rows.iter()
            .map(|r| {
                let role: String = r.get("role");
                Member {
                    user_id: r.get("user_id"),
                    name: r.get("name"),
                    email: r.get("email"),
                    role: parse_enum(&role).unwrap_or(SpaceRole::Viewer),
                    identity_public_key: r.get("identity_public_key"),
                    joined_at: r.get("joined_at"),
                }
            })
            .collect(),
    ))
}

async fn update_member(
    State(state): State<AppState>,
    caller: Caller,
    Path((space_id, user_id)): Path<(String, String)>,
    Json(body): Json<UpdateMember>,
) -> Result<StatusCode> {
    let role = require_space_manage(&state, &caller, &space_id).await?;
    if body.role == SpaceRole::Owner {
        return Err(Error::bad_request(
            "Hand the space over from its settings instead.",
        ));
    }
    let current: Option<String> =
        sqlx::query_scalar("SELECT role FROM space_members WHERE space_id = $1 AND user_id = $2")
            .bind(&space_id)
            .bind(&user_id)
            .fetch_optional(state.db.pool())
            .await?;
    let current = current
        .and_then(|r| parse_enum::<SpaceRole>(&r))
        .ok_or_else(|| Error::not_found("member"))?;
    if current == SpaceRole::Owner || (current == SpaceRole::Admin && role != SpaceRole::Owner) {
        return Err(Error::forbidden("You cannot change this member's role."));
    }
    sqlx::query("UPDATE space_members SET role = $1 WHERE space_id = $2 AND user_id = $3")
        .bind(enum_str(&body.role))
        .bind(&space_id)
        .bind(&user_id)
        .execute(state.db.pool())
        .await?;
    notify_space(&state, &space_id);
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_member(
    State(state): State<AppState>,
    caller: Caller,
    Path((space_id, user_id)): Path<(String, String)>,
) -> Result<StatusCode> {
    caller.require(TokenScope::Write)?;
    let role = space_role(&state, &caller, &space_id).await?;
    let leaving_self = user_id == caller.user_id;
    if !leaving_self && !role.can_manage() {
        return Err(Error::forbidden(
            "Only the space's owner or an admin can remove members.",
        ));
    }
    let target: Option<String> =
        sqlx::query_scalar("SELECT role FROM space_members WHERE space_id = $1 AND user_id = $2")
            .bind(&space_id)
            .bind(&user_id)
            .fetch_optional(state.db.pool())
            .await?;
    let target = target
        .and_then(|r| parse_enum::<SpaceRole>(&r))
        .ok_or_else(|| Error::not_found("member"))?;
    if target == SpaceRole::Owner {
        return Err(Error::forbidden(
            "The owner cannot leave; hand the space over or delete it.",
        ));
    }
    if target == SpaceRole::Admin && !leaving_self && role != SpaceRole::Owner {
        return Err(Error::forbidden("Only the owner can remove an admin."));
    }
    remove_membership(&state, &space_id, &user_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Takes someone out of a space: their grants retire, and an encrypted
/// space asks its admins for a new key that the leaver never saw.
async fn remove_membership(state: &AppState, space_id: &str, user_id: &str) -> Result<()> {
    let now = now_ms();
    let mut tx = state.db.pool().begin().await?;
    sqlx::query("DELETE FROM space_members WHERE space_id = $1 AND user_id = $2")
        .bind(space_id)
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM resource_shares WHERE space_id = $1 AND user_id = $2")
        .bind(space_id)
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    let encrypted: i64 = sqlx::query_scalar("SELECT encrypted FROM spaces WHERE id = $1")
        .bind(space_id)
        .fetch_one(&mut *tx)
        .await?;
    if encrypted == 1 {
        sqlx::query(
            "UPDATE key_grants SET retired_at = $1 WHERE space_id = $2 AND retired_at IS NULL",
        )
        .bind(now)
        .bind(space_id)
        .execute(&mut *tx)
        .await?;
        sqlx::query("DELETE FROM key_grants WHERE space_id = $1 AND user_id = $2")
            .bind(space_id)
            .bind(user_id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE spaces SET key_id = NULL WHERE id = $1")
            .bind(space_id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    notify_space(state, space_id);
    state.events.send(
        Audience::User(user_id.to_string()),
        Event::Space {
            space_id: space_id.to_string(),
        },
    );
    Ok(())
}

pub async fn remove_user_everywhere(state: &AppState, user_id: &str) -> Result<()> {
    let spaces: Vec<String> = sqlx::query_scalar(
        "SELECT space_id FROM space_members WHERE user_id = $1 AND role <> 'owner'",
    )
    .bind(user_id)
    .fetch_all(state.db.pool())
    .await?;
    for space_id in spaces {
        remove_membership(state, &space_id, user_id).await?;
    }
    Ok(())
}

fn invitation_from_row(row: &sqlx::any::AnyRow) -> Invitation {
    let role: String = row.get("role");
    Invitation {
        id: row.get("id"),
        space_id: row.get("space_id"),
        email: row.get("email"),
        role: parse_enum(&role).unwrap_or(SpaceRole::Viewer),
        created_at: row.get("created_at"),
        expires_at: row.get("expires_at"),
        accepted_at: row.get("accepted_at"),
        revoked_at: row.get("revoked_at"),
    }
}

async fn invitations(
    State(state): State<AppState>,
    caller: Caller,
    Path(space_id): Path<String>,
) -> Result<Json<Vec<Invitation>>> {
    require_space_manage(&state, &caller, &space_id).await?;
    let rows = sqlx::query(
        "SELECT * FROM invitations WHERE space_id = $1 ORDER BY created_at DESC LIMIT 200",
    )
    .bind(&space_id)
    .fetch_all(state.db.pool())
    .await?;
    Ok(Json(rows.iter().map(invitation_from_row).collect()))
}

async fn invite(
    State(state): State<AppState>,
    caller: Caller,
    Path(space_id): Path<String>,
    Json(body): Json<CreateInvitation>,
) -> Result<Json<CreatedInvitation>> {
    let role = require_space_manage(&state, &caller, &space_id).await?;
    if body.role == SpaceRole::Owner || (body.role == SpaceRole::Admin && role != SpaceRole::Owner)
    {
        return Err(Error::forbidden("You cannot invite with that role."));
    }
    let (owner, team): (String, i64) =
        sqlx::query_as("SELECT owner_user_id, team FROM spaces WHERE id = $1")
            .bind(&space_id)
            .fetch_one(state.db.pool())
            .await?;
    if team == 0 {
        return Err(Error::bad_request(
            "This space holds one person's own notes. Create a team space to invite people.",
        ));
    }
    state.policy.check_new_member(&state, &owner).await?;
    let email = body
        .email
        .map(|e| e.trim().to_lowercase())
        .filter(|e| !e.is_empty());
    if email.as_ref().is_some_and(|e| !e.contains('@')) {
        return Err(Error::bad_request("That e-mail address looks wrong."));
    }
    let token = new_secret("lli");
    let id = new_id();
    let now = now_ms();
    sqlx::query(
        "INSERT INTO invitations (id, space_id, token_hash, email, role, created_by, created_at, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(&id)
    .bind(&space_id)
    .bind(sha256_hex(&token))
    .bind(&email)
    .bind(enum_str(&body.role))
    .bind(&caller.user_id)
    .bind(now)
    .bind(now + INVITATION_TTL_MS)
    .execute(state.db.pool())
    .await?;
    let server = state.config.api_url.clone().unwrap_or_default();
    let link = format!(
        "librelog://invite?server={}&token={token}",
        url::form_urlencoded::byte_serialize(server.as_bytes()).collect::<String>()
    );
    let mut emailed = false;
    if let (Some(email), Some(mailer)) = (&email, &state.mailer) {
        let space_name: String = sqlx::query_scalar("SELECT name FROM spaces WHERE id = $1")
            .bind(&space_id)
            .fetch_one(state.db.pool())
            .await?;
        let inviter = crate::auth::load_user(&state, &caller.user_id).await?.name;
        let body = format!(
            "{inviter} invited you to the space \"{space_name}\" in Librelog.\n\n\
             Open this link on a computer with Librelog installed to join:\n{link}\n\n\
             The invitation expires in 30 days.\n\n\
             ---\n\n\
             {inviter} convidou você para o espaço \"{space_name}\" no Librelog.\n\n\
             Abra este link num computador com o Librelog instalado para entrar:\n{link}\n\n\
             O convite expira em 30 dias."
        );
        match mailer
            .send(
                email,
                "Librelog: you were invited / você foi convidado",
                &body,
            )
            .await
        {
            Ok(()) => emailed = true,
            Err(error) => state.db.record_error("invitation e-mail", &error).await,
        }
    }
    let row = sqlx::query("SELECT * FROM invitations WHERE id = $1")
        .bind(&id)
        .fetch_one(state.db.pool())
        .await?;
    Ok(Json(CreatedInvitation {
        invitation: invitation_from_row(&row),
        token,
        link,
        emailed,
    }))
}

async fn revoke_invitation(
    State(state): State<AppState>,
    caller: Caller,
    Path((space_id, id)): Path<(String, String)>,
) -> Result<StatusCode> {
    require_space_manage(&state, &caller, &space_id).await?;
    sqlx::query(
        "UPDATE invitations SET revoked_at = $1 WHERE id = $2 AND space_id = $3 AND accepted_at IS NULL",
    )
    .bind(now_ms())
    .bind(&id)
    .bind(&space_id)
    .execute(state.db.pool())
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Joins a space with an invitation token. A person who is not on the
/// server yet first pairs with an invitation-only pairing code.
/// What an invitation leads to, for the app to show before it is accepted.
async fn preview(
    State(state): State<AppState>,
    caller: Caller,
    Json(body): Json<AcceptInvitation>,
) -> Result<Json<serde_json::Value>> {
    caller.require(TokenScope::Read)?;
    let row = sqlx::query(
        "SELECT s.name AS space_name, s.encrypted, i.role, u.name AS inviter,
           (SELECT COUNT(*) FROM space_members m WHERE m.space_id = s.id) AS members
         FROM invitations i JOIN spaces s ON s.id = i.space_id
         LEFT JOIN users u ON u.id = i.created_by
         WHERE i.token_hash = $1 AND i.accepted_at IS NULL AND i.revoked_at IS NULL
           AND i.expires_at > $2",
    )
    .bind(sha256_hex(body.token.trim()))
    .bind(now_ms())
    .fetch_optional(state.db.pool())
    .await?
    .ok_or_else(|| Error::gone("This invitation was used, revoked or has expired."))?;
    let encrypted: i64 = row.get("encrypted");
    let members: i64 = row.get("members");
    Ok(Json(serde_json::json!({
        "spaceName": row.get::<String, _>("space_name"),
        "inviterName": row.get::<Option<String>, _>("inviter"),
        "role": row.get::<String, _>("role"),
        "encrypted": encrypted != 0,
        "memberCount": members,
    })))
}

async fn accept(
    State(state): State<AppState>,
    caller: Caller,
    Json(body): Json<AcceptInvitation>,
) -> Result<Json<Space>> {
    caller.require(TokenScope::Write)?;
    let now = now_ms();
    // An invitation refused below stays valid for the person it was sent to.
    let mut tx = state.db.pool().begin().await?;
    let row = sqlx::query(
        "UPDATE invitations SET accepted_at = $1, accepted_by = $2
         WHERE token_hash = $3 AND accepted_at IS NULL AND revoked_at IS NULL AND expires_at > $1
         RETURNING space_id, role, email",
    )
    .bind(now)
    .bind(&caller.user_id)
    .bind(sha256_hex(body.token.trim()))
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| Error::gone("This invitation was used, revoked or has expired."))?;
    let space_id: String = row.get("space_id");
    let role: String = row.get("role");
    let invited_email: Option<String> = row.get("email");
    if let Some(invited) = invited_email {
        let own = crate::auth::load_user(&state, &caller.user_id).await?.email;
        if own.is_some_and(|own| !own.eq_ignore_ascii_case(&invited)) {
            return Err(Error::forbidden(
                "This invitation was sent to another e-mail address.",
            ));
        }
    }
    sqlx::query(
        "INSERT INTO space_members (space_id, user_id, role, joined_at) VALUES ($1, $2, $3, $4)
         ON CONFLICT (space_id, user_id) DO NOTHING",
    )
    .bind(&space_id)
    .bind(&caller.user_id)
    .bind(&role)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    notify_space(&state, &space_id);
    Ok(Json(space_for(&state, &caller, &space_id).await?))
}

async fn key_grants(
    State(state): State<AppState>,
    caller: Caller,
    Path(space_id): Path<String>,
) -> Result<Json<Vec<KeyGrant>>> {
    caller.require(TokenScope::Read)?;
    let role = space_role(&state, &caller, &space_id).await?;
    // Admins see every grant so they can tell who still needs one.
    let rows = sqlx::query(
        "SELECT * FROM key_grants WHERE space_id = $1 AND ($2 = 1 OR user_id = $3)
         ORDER BY created_at DESC",
    )
    .bind(&space_id)
    .bind(i64::from(role.can_manage()))
    .bind(&caller.user_id)
    .fetch_all(state.db.pool())
    .await?;
    Ok(Json(
        rows.iter()
            .map(|r| {
                let grant: String = r.get("grant_json");
                KeyGrant {
                    user_id: r.get("user_id"),
                    key_id: r.get("key_id"),
                    grant: serde_json::from_str(&grant).unwrap_or_default(),
                    created_at: r.get("created_at"),
                    retired_at: r.get("retired_at"),
                }
            })
            .collect(),
    ))
}

/// Stores the space key sealed for members. A new `key_id` makes it the
/// space's key; members without a grant for it cannot read new changes.
async fn put_key_grants(
    State(state): State<AppState>,
    caller: Caller,
    Path(space_id): Path<String>,
    Json(body): Json<PutKeyGrants>,
) -> Result<StatusCode> {
    require_space_manage(&state, &caller, &space_id).await?;
    let encrypted: i64 = sqlx::query_scalar("SELECT encrypted FROM spaces WHERE id = $1")
        .bind(&space_id)
        .fetch_one(state.db.pool())
        .await?;
    if encrypted == 0 {
        return Err(Error::bad_request("This space is not encrypted."));
    }
    let now = now_ms();
    let mut tx = state.db.pool().begin().await?;
    // Writers of a space take turns from here: this reads before it writes.
    sqlx::query("UPDATE spaces SET head_seq = head_seq WHERE id = $1")
        .bind(&space_id)
        .execute(&mut *tx)
        .await?;
    for grant in &body.grants {
        let member: Option<String> = sqlx::query_scalar(
            "SELECT role FROM space_members WHERE space_id = $1 AND user_id = $2",
        )
        .bind(&space_id)
        .bind(&grant.user_id)
        .fetch_optional(&mut *tx)
        .await?;
        if member.is_none() {
            return Err(Error::bad_request(
                "A grant is for someone outside the space.",
            ));
        }
        sqlx::query(
            "INSERT INTO key_grants (space_id, user_id, key_id, grant_json, created_at)
             VALUES ($1, $2, $3, $4, $5)
             ON CONFLICT (space_id, user_id, key_id) DO UPDATE SET grant_json = excluded.grant_json, retired_at = NULL",
        )
        .bind(&space_id)
        .bind(&grant.user_id)
        .bind(&body.key_id)
        .bind(grant.grant.to_string())
        .bind(now)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query("UPDATE spaces SET key_id = $1 WHERE id = $2")
        .bind(&body.key_id)
        .bind(&space_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    notify_space(&state, &space_id);
    Ok(StatusCode::NO_CONTENT)
}

fn share_from_row(row: &sqlx::any::AnyRow) -> ResourceShare {
    let kind: String = row.get("kind");
    let permission: String = row.get("permission");
    ResourceShare {
        id: row.get("id"),
        space_id: row.get("space_id"),
        kind: parse_enum(&kind).unwrap_or(anlg_server_protocol::ResourceKind::Note),
        resource_id: row.get("resource_id"),
        user_id: row.get("user_id"),
        permission: parse_enum(&permission).unwrap_or(Permission::View),
        created_at: row.get("created_at"),
    }
}

async fn shares(
    State(state): State<AppState>,
    caller: Caller,
    Path(space_id): Path<String>,
) -> Result<Json<Vec<ResourceShare>>> {
    caller.require(TokenScope::Read)?;
    space_role(&state, &caller, &space_id).await?;
    let rows = sqlx::query("SELECT * FROM resource_shares WHERE space_id = $1 ORDER BY created_at")
        .bind(&space_id)
        .fetch_all(state.db.pool())
        .await?;
    Ok(Json(rows.iter().map(share_from_row).collect()))
}

/// Shares one folder or note of a space with someone on the server who is
/// not a member, with view, comment or edit permission.
async fn share(
    State(state): State<AppState>,
    caller: Caller,
    Path(space_id): Path<String>,
    Json(body): Json<CreateResourceShare>,
) -> Result<Json<ResourceShare>> {
    require_space_manage(&state, &caller, &space_id).await?;
    let encrypted: i64 = sqlx::query_scalar("SELECT encrypted FROM spaces WHERE id = $1")
        .bind(&space_id)
        .fetch_one(state.db.pool())
        .await?;
    if encrypted == 1 {
        return Err(Error::bad_request(
            "The server cannot read an encrypted space, so it cannot share part of it. Invite the person to the space instead.",
        ));
    }
    crate::auth::load_user(&state, &body.user_id).await?;
    let id = new_id();
    sqlx::query(
        "INSERT INTO resource_shares (id, space_id, kind, resource_id, user_id, permission, created_by, created_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
         ON CONFLICT (space_id, kind, resource_id, user_id) DO UPDATE SET permission = excluded.permission",
    )
    .bind(&id)
    .bind(&space_id)
    .bind(enum_str(&body.kind))
    .bind(&body.resource_id)
    .bind(&body.user_id)
    .bind(enum_str(&body.permission))
    .bind(&caller.user_id)
    .bind(now_ms())
    .execute(state.db.pool())
    .await?;
    let row = sqlx::query(
        "SELECT * FROM resource_shares WHERE space_id = $1 AND kind = $2 AND resource_id = $3 AND user_id = $4",
    )
    .bind(&space_id)
    .bind(enum_str(&body.kind))
    .bind(&body.resource_id)
    .bind(&body.user_id)
    .fetch_one(state.db.pool())
    .await?;
    state.events.send(
        Audience::User(body.user_id.clone()),
        Event::Space {
            space_id: space_id.clone(),
        },
    );
    Ok(Json(share_from_row(&row)))
}

async fn unshare(
    State(state): State<AppState>,
    caller: Caller,
    Path((space_id, id)): Path<(String, String)>,
) -> Result<StatusCode> {
    require_space_manage(&state, &caller, &space_id).await?;
    sqlx::query("DELETE FROM resource_shares WHERE id = $1 AND space_id = $2")
        .bind(&id)
        .bind(&space_id)
        .execute(state.db.pool())
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn shared_with_me(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<Vec<ResourceShare>>> {
    caller.require(TokenScope::Read)?;
    let rows = sqlx::query(
        "SELECT r.* FROM resource_shares r JOIN spaces s ON s.id = r.space_id
         WHERE r.user_id = $1 AND s.deleted_at IS NULL ORDER BY r.created_at",
    )
    .bind(&caller.user_id)
    .fetch_all(state.db.pool())
    .await?;
    Ok(Json(rows.iter().map(share_from_row).collect()))
}

/// The permission a caller has on one note: from their role in the space,
/// or from a share of the note or of its folder.
pub async fn note_permission(
    state: &AppState,
    caller: &Caller,
    space_id: &str,
    note_id: &str,
) -> Result<Permission> {
    if let Ok(role) = space_role(state, caller, space_id).await {
        return Ok(if role.can_write() {
            Permission::Edit
        } else if role.can_comment() {
            Permission::Comment
        } else {
            Permission::View
        });
    }
    let folder: Option<String> = match state.replicas.get(space_id).await {
        Ok(replica) => {
            sqlx::query_scalar("SELECT folder_path FROM sessions WHERE id = ?")
                .bind(note_id)
                .fetch_optional(replica.pool())
                .await?
        }
        Err(_) => None,
    };
    let rows = sqlx::query(
        "SELECT kind, resource_id, permission FROM resource_shares WHERE space_id = $1 AND user_id = $2",
    )
    .bind(space_id)
    .bind(&caller.user_id)
    .fetch_all(state.db.pool())
    .await?;
    let mut best: Option<Permission> = None;
    for row in rows {
        let kind: String = row.get("kind");
        let resource: String = row.get("resource_id");
        let permission: String = row.get("permission");
        let applies = match kind.as_str() {
            "note" => resource == note_id,
            "folder" => folder.as_deref().is_some_and(|f| {
                f == resource || f.starts_with(&format!("{}/", resource.trim_end_matches('/')))
            }),
            _ => false,
        };
        if applies && let Some(p) = parse_enum::<Permission>(&permission) {
            best = Some(match best {
                Some(b) if b.allows(p) => b,
                _ => p,
            });
        }
    }
    best.ok_or_else(|| Error::not_found("note"))
}

#[derive(Deserialize)]
struct CommentQuery {
    note_id: String,
}

fn comment_from_row(row: &sqlx::any::AnyRow) -> Comment {
    let target: String = row.get("target");
    let resolved: i64 = row.get("resolved");
    Comment {
        id: row.get("id"),
        target: parse_enum(&target).unwrap_or(CommentTarget::Note),
        target_id: row.get("target_id"),
        author_name: row.get("author_name"),
        author_user_id: row.get("author_user_id"),
        at_ms: row.get("at_ms"),
        body: row.get("body"),
        created_at: row.get("created_at"),
        resolved: resolved != 0,
    }
}

pub async fn comments_for(state: &AppState, target: &str, target_id: &str) -> Result<Vec<Comment>> {
    let rows = sqlx::query(
        "SELECT * FROM comments WHERE target = $1 AND target_id = $2 ORDER BY COALESCE(at_ms, 0), created_at",
    )
    .bind(target)
    .bind(target_id)
    .fetch_all(state.db.pool())
    .await?;
    Ok(rows.iter().map(comment_from_row).collect())
}

async fn note_comments(
    State(state): State<AppState>,
    caller: Caller,
    Path(space_id): Path<String>,
    Query(query): Query<CommentQuery>,
) -> Result<Json<Vec<Comment>>> {
    caller.require(TokenScope::Read)?;
    note_permission(&state, &caller, &space_id, &query.note_id).await?;
    Ok(Json(comments_for(&state, "note", &query.note_id).await?))
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct NoteComment {
    pub note_id: String,
    #[serde(flatten)]
    pub comment: CreateComment,
}

/// A comment on a note, at a moment of its recording when `atMs` is set.
/// In an encrypted space the app seals the body; the server keeps it as is.
async fn add_note_comment(
    State(state): State<AppState>,
    caller: Caller,
    Path(space_id): Path<String>,
    Json(body): Json<NoteComment>,
) -> Result<Json<Comment>> {
    caller.require(TokenScope::Write)?;
    let permission = note_permission(&state, &caller, &space_id, &body.note_id).await?;
    if !permission.allows(Permission::Comment) {
        return Err(Error::forbidden("You can only read this note."));
    }
    if body.comment.body.trim().is_empty() || body.comment.body.len() > 20_000 {
        return Err(Error::bad_request(
            "Write a comment of up to 20,000 characters.",
        ));
    }
    let author = crate::auth::load_user(&state, &caller.user_id).await?;
    let id = new_id();
    sqlx::query(
        "INSERT INTO comments (id, target, target_id, space_id, author_name, author_user_id, at_ms, body, created_at)
         VALUES ($1, 'note', $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(&id)
    .bind(&body.note_id)
    .bind(&space_id)
    .bind(&author.name)
    .bind(&caller.user_id)
    .bind(body.comment.at_ms)
    .bind(body.comment.body.trim())
    .bind(now_ms())
    .execute(state.db.pool())
    .await?;
    notify_space(&state, &space_id);
    let row = sqlx::query("SELECT * FROM comments WHERE id = $1")
        .bind(&id)
        .fetch_one(state.db.pool())
        .await?;
    Ok(Json(comment_from_row(&row)))
}

#[derive(Deserialize, schemars::JsonSchema)]
pub struct ResolveComment {
    pub resolved: bool,
}

async fn resolve_comment(
    State(state): State<AppState>,
    caller: Caller,
    Path((space_id, id)): Path<(String, String)>,
    Json(body): Json<ResolveComment>,
) -> Result<StatusCode> {
    caller.require(TokenScope::Write)?;
    let note: String =
        sqlx::query_scalar("SELECT target_id FROM comments WHERE id = $1 AND space_id = $2")
            .bind(&id)
            .bind(&space_id)
            .fetch_optional(state.db.pool())
            .await?
            .ok_or_else(|| Error::not_found("comment"))?;
    if !note_permission(&state, &caller, &space_id, &note)
        .await?
        .allows(Permission::Comment)
    {
        return Err(Error::forbidden("You can only read this note."));
    }
    sqlx::query("UPDATE comments SET resolved = $1 WHERE id = $2")
        .bind(i64::from(body.resolved))
        .bind(&id)
        .execute(state.db.pool())
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_comment(
    State(state): State<AppState>,
    caller: Caller,
    Path((space_id, id)): Path<(String, String)>,
) -> Result<StatusCode> {
    caller.require(TokenScope::Write)?;
    let author: Option<String> =
        sqlx::query_scalar("SELECT author_user_id FROM comments WHERE id = $1 AND space_id = $2")
            .bind(&id)
            .bind(&space_id)
            .fetch_optional(state.db.pool())
            .await?
            .ok_or_else(|| Error::not_found("comment"))?;
    if author.as_deref() != Some(caller.user_id.as_str()) {
        require_space_manage(&state, &caller, &space_id).await?;
    }
    sqlx::query("DELETE FROM comments WHERE id = $1")
        .bind(&id)
        .execute(state.db.pool())
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
