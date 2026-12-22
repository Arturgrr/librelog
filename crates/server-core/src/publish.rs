//! Publishing captures and recordings behind a link.
//!
//! The upload is private; publishing copies what is shown to a public area
//! (`public/<id>/`) that the link pages read from, and unpublishing deletes
//! that copy. Video becomes MP4 (H.264) and HLS at 720p/1080p with a poster;
//! photos lose their EXIF and GPS; with the server's models a recording also
//! gets captions, chapters, a title and a summary.

use std::path::{Path as FsPath, PathBuf};

use anlg_server_protocol::{
    Audience as LinkAudience, Chapter, CreatePublication, CreatedPublication, Event, FileInfo,
    FileKind, JobKind, Publication, PublicationKind, PublicationStatus, Report, ReportStatus,
    ResolveReport, TokenScope, Transcript, UpdatePublication, ViewLink, WebhookEvent, enum_str,
    parse_enum,
};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::{Json, Router, routing::get, routing::post};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::Row;
use tokio::io::AsyncReadExt;

use crate::auth::Caller;
use crate::events::Audience;
use crate::util::{hash_password, new_id, new_slug, now_ms};
use crate::{AppState, Error, Result};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/v1/publications", get(list).post(create))
        .route(
            "/v1/publications/{id}",
            get(one).patch(update).delete(unpublish),
        )
        .route("/v1/publications/{id}/view", post(view_link))
        .route("/v1/publications/{id}/comments", get(comments))
        .route(
            "/v1/publications/{id}/comments/{comment_id}",
            axum::routing::delete(delete_comment),
        )
        .route("/v1/reports", get(reports))
        .route("/v1/reports/{id}/resolve", post(resolve_report))
}

pub fn public_prefix(id: &str) -> String {
    format!("public/{id}")
}

pub async fn publication_from_row(state: &AppState, row: &sqlx::any::AnyRow) -> Publication {
    let kind: String = row.get("kind");
    let status: String = row.get("status");
    let chapters: String = row.get("chapters");
    let password: Option<String> = row.get("password_hash");
    let allow_download: i64 = row.get("allow_download");
    let allow_comments: i64 = row.get("allow_comments");
    let slug: String = row.get("slug");
    let id: String = row.get("id");
    let views: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM publication_views WHERE publication_id = $1")
            .bind(&id)
            .fetch_one(state.db.pool())
            .await
            .unwrap_or_default();
    Publication {
        url: state
            .public_base()
            .await
            .map(|base| format!("{base}/{slug}")),
        id,
        slug,
        kind: parse_enum(&kind).unwrap_or(PublicationKind::Video),
        status: parse_enum(&status).unwrap_or(PublicationStatus::Failed),
        title: row.get("title"),
        summary: row.get("summary"),
        size_bytes: row.get("size_bytes"),
        duration_ms: row.get("duration_ms"),
        has_password: password.is_some(),
        expires_at: row.get("expires_at"),
        max_views: row.get("max_views"),
        views,
        allow_download: allow_download != 0,
        allow_comments: allow_comments != 0,
        revoked_at: row.get("revoked_at"),
        created_at: row.get("created_at"),
        chapters: serde_json::from_str(&chapters).unwrap_or_default(),
        error: row.get("error"),
        audience: parse_enum(&row.get::<String, _>("audience")).unwrap_or(LinkAudience::Anyone),
        space_id: row.get("space_id"),
    }
}

/// Deletes a publication's source file, unless it is a recording the
/// person keeps on the server and only shared through the link.
async fn drop_source(state: &AppState, publication_id: &str, source: &str) -> Result<()> {
    let keep: Option<i64> =
        sqlx::query_scalar("SELECT keep_source FROM publications WHERE id = $1")
            .bind(publication_id)
            .fetch_optional(state.db.pool())
            .await?;
    if keep == Some(1) {
        return Ok(());
    }
    crate::routes::files::delete_file(state, source).await
}

async fn own(state: &AppState, caller: &Caller, id: &str) -> Result<sqlx::any::AnyRow> {
    sqlx::query("SELECT * FROM publications WHERE id = $1 AND user_id = $2")
        .bind(id)
        .bind(&caller.user_id)
        .fetch_optional(state.db.pool())
        .await?
        .ok_or_else(|| Error::not_found("publication"))
}

async fn load(state: &AppState, id: &str) -> Result<Publication> {
    let row = sqlx::query("SELECT * FROM publications WHERE id = $1")
        .bind(id)
        .fetch_one(state.db.pool())
        .await?;
    Ok(publication_from_row(state, &row).await)
}

async fn create(
    State(state): State<AppState>,
    caller: Caller,
    Json(body): Json<CreatePublication>,
) -> Result<Json<CreatedPublication>> {
    caller.require(TokenScope::Write)?;
    state
        .policy
        .check_publication(&state, &caller.user_id, body.size_bytes)
        .await?;
    if body.audience == LinkAudience::Members && body.space_id.is_none() {
        return Err(Error::bad_request(
            "A members-only link belongs to a space: choose one.",
        ));
    }
    if let Some(space_id) = &body.space_id {
        crate::auth::space_role(&state, &caller, space_id).await?;
    }
    let (file, keep_source) = match &body.source_file_id {
        Some(source) => {
            // Only who recorded it may make a link of it, also in a team space.
            let file = crate::routes::files::owned_file(&state, &caller, source).await?;
            if file.status != anlg_server_protocol::FileStatus::Ready {
                return Err(Error::conflict("Finish uploading the recording first."));
            }
            (file, true)
        }
        None => (
            crate::routes::files::create_file(
                &state,
                &caller,
                &anlg_server_protocol::CreateFile {
                    space_id: body.space_id.clone(),
                    kind: FileKind::Capture,
                    name: body.name.clone(),
                    mime: body.mime.clone(),
                    size_bytes: body.size_bytes.unwrap_or(0),
                    sha256: None,
                    encrypted: false,
                    parent_id: None,
                },
            )
            .await?,
            false,
        ),
    };
    let id = new_id();
    let mut slug = new_slug();
    for _ in 0..5 {
        let taken: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM publications WHERE slug = $1")
            .bind(&slug)
            .fetch_one(state.db.pool())
            .await?;
        if taken == 0 {
            break;
        }
        slug = new_slug();
    }
    sqlx::query(
        "INSERT INTO publications (id, slug, user_id, space_id, kind, status, source_file_id, mime, title, enrich, created_at, audience, keep_source)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)",
    )
    .bind(&id)
    .bind(&slug)
    .bind(&caller.user_id)
    .bind(&body.space_id)
    .bind(enum_str(&body.kind))
    .bind(if keep_source { "processing" } else { "uploading" })
    .bind(&file.id)
    .bind(if keep_source { &file.mime } else { &body.mime })
    .bind(&body.title)
    .bind(i64::from(body.enrich))
    .bind(now_ms())
    .bind(enum_str(&body.audience))
    .bind(i64::from(keep_source))
    .execute(state.db.pool())
    .await?;
    if keep_source {
        start_processing(&state, &caller.user_id, &id).await?;
    }
    Ok(Json(CreatedPublication {
        publication: load(&state, &id).await?,
        file,
    }))
}

#[derive(serde::Deserialize)]
struct ListQuery {
    /// The links members of this space shared with it, instead of the caller's own.
    space_id: Option<String>,
}

async fn list(
    State(state): State<AppState>,
    caller: Caller,
    axum::extract::Query(query): axum::extract::Query<ListQuery>,
) -> Result<Json<Vec<Publication>>> {
    caller.require(TokenScope::Read)?;
    let rows =
        match &query.space_id {
            Some(space_id) => {
                crate::auth::space_role(&state, &caller, space_id).await?;
                sqlx::query(
                    "SELECT * FROM publications WHERE space_id = $1 AND revoked_at IS NULL
                   AND status <> 'taken_down' ORDER BY created_at DESC LIMIT 500",
                )
                .bind(space_id)
                .fetch_all(state.db.pool())
                .await?
            }
            None => sqlx::query(
                "SELECT * FROM publications WHERE user_id = $1 ORDER BY created_at DESC LIMIT 500",
            )
            .bind(&caller.user_id)
            .fetch_all(state.db.pool())
            .await?,
        };
    let mut out = Vec::with_capacity(rows.len());
    for row in &rows {
        out.push(publication_from_row(&state, row).await);
    }
    Ok(Json(out))
}

async fn one(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> Result<Json<Publication>> {
    caller.require(TokenScope::Read)?;
    let row = own(&state, &caller, &id).await?;
    Ok(Json(publication_from_row(&state, &row).await))
}

/// A link a signed-in member opens a members-only (or password) publication
/// with, valid for twelve hours.
async fn view_link(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> Result<Json<ViewLink>> {
    caller.require(TokenScope::Read)?;
    let row = sqlx::query("SELECT user_id, space_id, slug FROM publications WHERE id = $1")
        .bind(&id)
        .fetch_optional(state.db.pool())
        .await?
        .ok_or_else(|| Error::not_found("publication"))?;
    let owner: String = row.get("user_id");
    if owner != caller.user_id {
        let space: Option<String> = row.get("space_id");
        match space {
            Some(space) => {
                crate::auth::space_role(&state, &caller, &space).await?;
            }
            None => return Err(Error::not_found("publication")),
        }
    }
    let slug: String = row.get("slug");
    let base = state
        .public_base()
        .await
        .ok_or_else(|| Error::unavailable("The server has no public address for links."))?;
    let expires_at = now_ms() + 12 * 3_600_000;
    let key = crate::public::unlock_key(&state, &slug, expires_at).await?;
    Ok(Json(ViewLink {
        url: format!(
            "{base}/{slug}?k={}",
            url::form_urlencoded::byte_serialize(key.as_bytes()).collect::<String>()
        ),
        expires_at,
    }))
}

async fn update(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
    Json(body): Json<UpdatePublication>,
) -> Result<Json<Publication>> {
    caller.require(TokenScope::Write)?;
    let row = own(&state, &caller, &id).await?;
    let status: String = row.get("status");
    if status == "taken_down" {
        return Err(Error::forbidden(
            "This publication was taken down after a report.",
        ));
    }
    let pool = state.db.pool();
    if let Some(title) = body.title {
        sqlx::query("UPDATE publications SET title = $1 WHERE id = $2")
            .bind(title.trim())
            .bind(&id)
            .execute(pool)
            .await?;
    }
    if let Some(password) = body.password {
        let hash = password
            .filter(|p| !p.is_empty())
            .map(|p| hash_password(&p));
        sqlx::query("UPDATE publications SET password_hash = $1 WHERE id = $2")
            .bind(hash)
            .bind(&id)
            .execute(pool)
            .await?;
    }
    if let Some(expires_at) = body.expires_at {
        sqlx::query("UPDATE publications SET expires_at = $1 WHERE id = $2")
            .bind(expires_at)
            .bind(&id)
            .execute(pool)
            .await?;
    }
    if let Some(max_views) = body.max_views {
        sqlx::query("UPDATE publications SET max_views = $1 WHERE id = $2")
            .bind(max_views.map(|m| m.max(1)))
            .bind(&id)
            .execute(pool)
            .await?;
    }
    if let Some(allow) = body.allow_download {
        sqlx::query("UPDATE publications SET allow_download = $1 WHERE id = $2")
            .bind(i64::from(allow))
            .bind(&id)
            .execute(pool)
            .await?;
    }
    if let Some(allow) = body.allow_comments {
        sqlx::query("UPDATE publications SET allow_comments = $1 WHERE id = $2")
            .bind(i64::from(allow))
            .bind(&id)
            .execute(pool)
            .await?;
    }
    if let Some(space_id) = &body.space_id {
        crate::auth::space_role(&state, &caller, space_id).await?;
        sqlx::query("UPDATE publications SET space_id = $1 WHERE id = $2")
            .bind(space_id)
            .bind(&id)
            .execute(pool)
            .await?;
    }
    if let Some(audience) = body.audience {
        let space: Option<String> = body.space_id.or_else(|| row.get("space_id"));
        if audience == LinkAudience::Members && space.is_none() {
            return Err(Error::bad_request(
                "A members-only link belongs to a space.",
            ));
        }
        sqlx::query("UPDATE publications SET audience = $1 WHERE id = $2")
            .bind(enum_str(&audience))
            .bind(&id)
            .execute(pool)
            .await?;
    }
    if let Some(revoked) = body.revoked {
        if revoked {
            state.blobs.delete_prefix(&public_prefix(&id)).await?;
            sqlx::query("UPDATE publications SET revoked_at = $1, size_bytes = 0 WHERE id = $2")
                .bind(now_ms())
                .bind(&id)
                .execute(pool)
                .await?;
        } else if row.get::<Option<i64>, _>("revoked_at").is_some() {
            return Err(Error::bad_request(
                "A revoked link's copy is gone; publish the file again for a new link.",
            ));
        }
    }
    if let Some(file_id) = body.replace_file_id {
        let file = crate::routes::files::owned_file(&state, &caller, &file_id).await?;
        if file.status != anlg_server_protocol::FileStatus::Ready {
            return Err(Error::conflict("Finish uploading the new file first."));
        }
        sqlx::query(
            "UPDATE publications SET source_file_id = $1, mime = $2, status = 'processing', error = NULL WHERE id = $3",
        )
        .bind(&file_id)
        .bind(&file.mime)
        .bind(&id)
        .execute(pool)
        .await?;
        start_processing(&state, &caller.user_id, &id).await?;
    }
    let publication = load(&state, &id).await?;
    state.events.send(
        Audience::User(caller.user_id.clone()),
        Event::Publication {
            publication: publication.clone(),
        },
    );
    Ok(Json(publication))
}

async fn unpublish(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> Result<StatusCode> {
    caller.require(TokenScope::Write)?;
    let row = own(&state, &caller, &id).await?;
    delete_publication(&state, &id, row.get("source_file_id")).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_publication(state: &AppState, id: &str, source: Option<String>) -> Result<()> {
    state.blobs.delete_prefix(&public_prefix(id)).await?;
    if let Some(source) = source {
        let _ = drop_source(state, id, &source).await;
    }
    for sql in [
        "DELETE FROM publication_views WHERE publication_id = $1",
        "DELETE FROM comments WHERE target = 'publication' AND target_id = $1",
        "DELETE FROM publications WHERE id = $1",
    ] {
        sqlx::query(sql).bind(id).execute(state.db.pool()).await?;
    }
    Ok(())
}

async fn comments(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> Result<Json<Vec<anlg_server_protocol::Comment>>> {
    caller.require(TokenScope::Read)?;
    own(&state, &caller, &id).await?;
    Ok(Json(
        crate::routes::spaces::comments_for(&state, "publication", &id).await?,
    ))
}

async fn delete_comment(
    State(state): State<AppState>,
    caller: Caller,
    Path((id, comment_id)): Path<(String, String)>,
) -> Result<StatusCode> {
    caller.require(TokenScope::Write)?;
    own(&state, &caller, &id).await?;
    sqlx::query("DELETE FROM comments WHERE id = $1 AND target = 'publication' AND target_id = $2")
        .bind(&comment_id)
        .bind(&id)
        .execute(state.db.pool())
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

fn report_from_row(row: &sqlx::any::AnyRow) -> Report {
    let status: String = row.get("status");
    Report {
        id: row.get("id"),
        publication_id: row.get("publication_id"),
        reason: row.get("reason"),
        details: row.get("details"),
        reporter_email: row.get("reporter_email"),
        status: parse_enum(&status).unwrap_or(ReportStatus::Open),
        created_at: row.get("created_at"),
        resolved_at: row.get("resolved_at"),
    }
}

/// Reports about the caller's publications; admins see every report.
async fn reports(State(state): State<AppState>, caller: Caller) -> Result<Json<Vec<Report>>> {
    caller.require(TokenScope::Read)?;
    let rows = sqlx::query(
        "SELECT r.* FROM reports r JOIN publications p ON p.id = r.publication_id
         WHERE $1 = 1 OR p.user_id = $2 ORDER BY r.created_at DESC LIMIT 500",
    )
    .bind(i64::from(caller.is_admin()))
    .bind(&caller.user_id)
    .fetch_all(state.db.pool())
    .await?;
    Ok(Json(rows.iter().map(report_from_row).collect()))
}

async fn resolve_report(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
    Json(body): Json<ResolveReport>,
) -> Result<Json<Report>> {
    caller.require_admin()?;
    Ok(Json(resolve(&state, &id, body.status).await?))
}

/// Closes a report; `removed` takes the publication down and deletes its copy.
pub async fn resolve(state: &AppState, report_id: &str, status: ReportStatus) -> Result<Report> {
    let publication_id: String =
        sqlx::query_scalar("SELECT publication_id FROM reports WHERE id = $1")
            .bind(report_id)
            .fetch_optional(state.db.pool())
            .await?
            .ok_or_else(|| Error::not_found("report"))?;
    if status == ReportStatus::Removed {
        take_down(state, &publication_id).await?;
    }
    sqlx::query("UPDATE reports SET status = $1, resolved_at = $2 WHERE id = $3")
        .bind(enum_str(&status))
        .bind(now_ms())
        .bind(report_id)
        .execute(state.db.pool())
        .await?;
    let row = sqlx::query("SELECT * FROM reports WHERE id = $1")
        .bind(report_id)
        .fetch_one(state.db.pool())
        .await?;
    Ok(report_from_row(&row))
}

pub async fn take_down(state: &AppState, publication_id: &str) -> Result<()> {
    state
        .blobs
        .delete_prefix(&public_prefix(publication_id))
        .await?;
    sqlx::query("UPDATE publications SET status = 'taken_down', size_bytes = 0 WHERE id = $1")
        .bind(publication_id)
        .execute(state.db.pool())
        .await?;
    Ok(())
}

pub async fn create_report(
    state: &AppState,
    publication_id: &str,
    reason: &str,
    details: Option<&str>,
    email: Option<&str>,
) -> Result<String> {
    let id = new_id();
    sqlx::query(
        "INSERT INTO reports (id, publication_id, reason, details, reporter_email, status, created_at)
         VALUES ($1, $2, $3, $4, $5, 'open', $6)",
    )
    .bind(&id)
    .bind(publication_id)
    .bind(reason.chars().take(200).collect::<String>())
    .bind(details.map(|d| d.chars().take(5000).collect::<String>()))
    .bind(email)
    .bind(now_ms())
    .execute(state.db.pool())
    .await?;
    Ok(id)
}

/// A publication's upload finished: start converting it.
pub async fn upload_completed(state: &AppState, file: &FileInfo) -> Result<()> {
    let row = sqlx::query(
        "SELECT id, user_id FROM publications WHERE source_file_id = $1 AND status = 'uploading'",
    )
    .bind(&file.id)
    .fetch_optional(state.db.pool())
    .await?;
    if let Some(row) = row {
        let id: String = row.get("id");
        let user_id: String = row.get("user_id");
        sqlx::query("UPDATE publications SET status = 'processing' WHERE id = $1")
            .bind(&id)
            .execute(state.db.pool())
            .await?;
        start_processing(state, &user_id, &id).await?;
    }
    Ok(())
}

async fn start_processing(state: &AppState, user_id: &str, id: &str) -> Result<()> {
    crate::jobs::enqueue(
        state,
        user_id,
        anlg_server_protocol::CreateJob {
            kind: JobKind::Video,
            space_id: None,
            file_id: None,
            input: json!({ "publicationId": id }),
            priority: Some(crate::jobs::PRIORITY_INTERACTIVE),
            ephemeral: false,
        },
        Some(id),
    )
    .await?;
    Ok(())
}

async fn run_tool(program: &str, args: &[&str]) -> Result<Vec<u8>> {
    let output = tokio::process::Command::new(program)
        .args(args)
        .kill_on_drop(true)
        .output()
        .await
        .map_err(|e| Error::unavailable(format!("{program} could not start: {e}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(Error::unavailable(format!(
            "{program} failed: {}",
            stderr.lines().rev().take(3).collect::<Vec<_>>().join(" / ")
        )));
    }
    Ok(output.stdout)
}

fn path_str(path: &FsPath) -> String {
    path.to_string_lossy().to_string()
}

/// Mono 16 kHz WAV, what every transcription model takes.
pub async fn extract_audio(state: &AppState, input: &FsPath, dir: &FsPath) -> Result<PathBuf> {
    let out = dir.join("audio.wav");
    run_tool(
        &state.config.ffmpeg,
        &[
            "-y",
            "-v",
            "error",
            "-i",
            &path_str(input),
            "-vn",
            "-ac",
            "1",
            "-ar",
            "16000",
            &path_str(&out),
        ],
    )
    .await?;
    Ok(out)
}

struct Probe {
    duration_ms: Option<i64>,
    height: Option<i64>,
    has_audio: bool,
}

async fn probe(state: &AppState, input: &FsPath) -> Result<Probe> {
    let out = run_tool(
        &state.config.ffprobe,
        &[
            "-v",
            "error",
            "-show_entries",
            "stream=codec_type,height:format=duration",
            "-of",
            "json",
            &path_str(input),
        ],
    )
    .await?;
    let json: Value = serde_json::from_slice(&out)?;
    let streams = json
        .get("streams")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok(Probe {
        duration_ms: json
            .pointer("/format/duration")
            .and_then(Value::as_str)
            .and_then(|d| d.parse::<f64>().ok())
            .map(|d| (d * 1000.0) as i64),
        height: streams
            .iter()
            .filter(|s| s.get("codec_type").and_then(Value::as_str) == Some("video"))
            .filter_map(|s| s.get("height").and_then(Value::as_i64))
            .next(),
        has_audio: streams
            .iter()
            .any(|s| s.get("codec_type").and_then(Value::as_str) == Some("audio")),
    })
}

async fn put_dir(state: &AppState, prefix: &str, dir: &FsPath) -> Result<i64> {
    let mut total = 0;
    let mut entries = tokio::fs::read_dir(dir).await?;
    while let Some(entry) = entries.next_entry().await? {
        if entry.file_type().await?.is_file() {
            let name = entry.file_name().to_string_lossy().to_string();
            total += state
                .blobs
                .put_file(&format!("{prefix}/{name}"), &entry.path())
                .await?;
        }
    }
    Ok(total)
}

async fn sha256_file(path: &FsPath) -> Result<String> {
    let mut file = tokio::fs::File::open(path).await?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 1 << 16];
    loop {
        let read = file.read(&mut buffer).await?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(crate::util::hex(&hasher.finalize()))
}

/// Converts, enriches and copies a publication to its public area.
pub async fn process(state: &AppState, user_id: &str, id: &str) -> Result<()> {
    let result = process_inner(state, user_id, id).await;
    if let Err(error) = &result {
        sqlx::query("UPDATE publications SET status = 'failed', error = $1 WHERE id = $2 AND status <> 'taken_down'")
            .bind(&error.message)
            .bind(id)
            .execute(state.db.pool())
            .await?;
    }
    if let Ok(publication) = load(state, id).await {
        state.events.send(
            Audience::User(user_id.to_string()),
            Event::Publication {
                publication: publication.clone(),
            },
        );
        if publication.status == PublicationStatus::Ready {
            crate::webhooks::emit(
                state,
                user_id,
                None,
                WebhookEvent::PublicationReady,
                json!({
                    "publicationId": publication.id,
                    "url": publication.url,
                    "title": publication.title,
                }),
            )
            .await;
        }
    }
    result
}

async fn process_inner(state: &AppState, user_id: &str, id: &str) -> Result<()> {
    let row = sqlx::query("SELECT * FROM publications WHERE id = $1")
        .bind(id)
        .fetch_one(state.db.pool())
        .await?;
    let kind: PublicationKind =
        parse_enum(&row.get::<String, _>("kind")).unwrap_or(PublicationKind::Video);
    let mime: String = row.get("mime");
    let enrich: i64 = row.get("enrich");
    let source: String = row
        .get::<Option<String>, _>("source_file_id")
        .ok_or_else(|| Error::bad_request("The publication has no file."))?;

    let dir = tempfile::tempdir_in(crate::jobs::ensure_temp(state).await?)?;
    let input = dir
        .path()
        .join(format!("source.{}", crate::jobs::extension(&mime)));
    crate::routes::files::to_local(state, &source, &input).await?;

    let digest = sha256_file(&input).await?;
    if let Err(error) = state.policy.scan_publication(state, &digest).await {
        create_report(state, id, "automatic match", Some(&error.message), None).await?;
        take_down(state, id).await?;
        drop_source(state, id, &source).await?;
        return Err(error);
    }

    let out = dir.path().join("out");
    tokio::fs::create_dir_all(&out).await?;
    let ffmpeg = state.config.ffmpeg.clone();
    let mut duration_ms = None;
    let mut has_hls = false;
    let mut has_poster = false;
    let mut audio_track = false;
    match kind {
        PublicationKind::Image => {
            let ext = match crate::jobs::extension(&mime) {
                "png" => "png",
                "webp" => "webp",
                _ => "jpg",
            };
            // Re-encoding drops EXIF, GPS and every other tag.
            run_tool(
                &ffmpeg,
                &[
                    "-y",
                    "-v",
                    "error",
                    "-i",
                    &path_str(&input),
                    "-map_metadata",
                    "-1",
                    "-frames:v",
                    "1",
                    &path_str(&out.join(format!("media.{ext}"))),
                ],
            )
            .await?;
        }
        PublicationKind::Gif => {
            run_tool(
                &ffmpeg,
                &[
                    "-y",
                    "-v",
                    "error",
                    "-i",
                    &path_str(&input),
                    "-map_metadata",
                    "-1",
                    &path_str(&out.join("media.gif")),
                ],
            )
            .await?;
            run_tool(
                &ffmpeg,
                &[
                    "-y",
                    "-v",
                    "error",
                    "-i",
                    &path_str(&input),
                    "-frames:v",
                    "1",
                    &path_str(&out.join("poster.jpg")),
                ],
            )
            .await?;
            has_poster = true;
        }
        PublicationKind::Audio => {
            let info = probe(state, &input).await?;
            duration_ms = info.duration_ms;
            audio_track = true;
            run_tool(
                &ffmpeg,
                &[
                    "-y",
                    "-v",
                    "error",
                    "-i",
                    &path_str(&input),
                    "-vn",
                    "-map_metadata",
                    "-1",
                    "-c:a",
                    "aac",
                    "-b:a",
                    "128k",
                    &path_str(&out.join("media.m4a")),
                ],
            )
            .await?;
        }
        PublicationKind::Video => {
            let info = probe(state, &input).await?;
            duration_ms = info.duration_ms;
            audio_track = info.has_audio;
            let mp4 = out.join("media.mp4");
            run_tool(
                &ffmpeg,
                &[
                    "-y",
                    "-v",
                    "error",
                    "-i",
                    &path_str(&input),
                    "-map_metadata",
                    "-1",
                    "-c:v",
                    "libx264",
                    "-preset",
                    "veryfast",
                    "-crf",
                    "23",
                    "-pix_fmt",
                    "yuv420p",
                    "-vf",
                    "scale=trunc(iw/2)*2:trunc(ih/2)*2",
                    "-c:a",
                    "aac",
                    "-b:a",
                    "128k",
                    "-movflags",
                    "+faststart",
                    &path_str(&mp4),
                ],
            )
            .await?;
            let at = if duration_ms.unwrap_or(0) > 2000 {
                "1"
            } else {
                "0"
            };
            run_tool(
                &ffmpeg,
                &[
                    "-y",
                    "-v",
                    "error",
                    "-ss",
                    at,
                    "-i",
                    &path_str(&mp4),
                    "-frames:v",
                    "1",
                    "-q:v",
                    "3",
                    &path_str(&out.join("poster.jpg")),
                ],
            )
            .await?;
            has_poster = true;
            let hls = dir.path().join("hls");
            tokio::fs::create_dir_all(&hls).await?;
            let source_height = info.height.unwrap_or(720);
            let mut master = String::from("#EXTM3U\n#EXT-X-VERSION:3\n");
            for (height, bandwidth) in [(720_i64, 2_800_000), (1080, 5_000_000)] {
                if height > source_height && height != 720 {
                    continue;
                }
                let height = height.min(source_height - source_height % 2);
                let name = format!("{height}p");
                run_tool(
                    &ffmpeg,
                    &[
                        "-y",
                        "-v",
                        "error",
                        "-i",
                        &path_str(&mp4),
                        "-vf",
                        &format!("scale=-2:{height}"),
                        "-c:v",
                        "libx264",
                        "-preset",
                        "veryfast",
                        "-crf",
                        "23",
                        "-c:a",
                        "aac",
                        "-b:a",
                        "128k",
                        "-hls_time",
                        "6",
                        "-hls_playlist_type",
                        "vod",
                        "-hls_segment_filename",
                        &path_str(&hls.join(format!("{name}_%03d.ts"))),
                        &path_str(&hls.join(format!("{name}.m3u8"))),
                    ],
                )
                .await?;
                master.push_str(&format!(
                    "#EXT-X-STREAM-INF:BANDWIDTH={bandwidth},RESOLUTION={}x{height}\n{name}.m3u8\n",
                    height * 16 / 9
                ));
                if height >= source_height {
                    break;
                }
            }
            tokio::fs::write(hls.join("master.m3u8"), master).await?;
            has_hls = true;
            let prefix = format!("{}/hls", public_prefix(id));
            state.blobs.delete_prefix(&prefix).await?;
            put_dir(state, &prefix, &hls).await?;
        }
    }

    let mut title: Option<String> = row.get("title");
    let mut summary = None;
    let mut chapters: Vec<Chapter> = Vec::new();
    let mut transcript_json = None;
    let mut has_captions = false;
    let mut note = None;
    if enrich == 1 && audio_track {
        match enrich_recording(state, user_id, &input, dir.path()).await {
            Ok((transcript, meta)) => {
                tokio::fs::write(out.join("captions.vtt"), crate::jobs::to_vtt(&transcript))
                    .await?;
                has_captions = true;
                transcript_json = Some(serde_json::to_string(&transcript)?);
                if let Some(meta) = meta {
                    if title.as_deref().is_none_or(str::is_empty) {
                        title = meta
                            .get("title")
                            .and_then(Value::as_str)
                            .map(str::to_string);
                    }
                    summary = meta
                        .get("summary")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    chapters = meta
                        .get("chapters")
                        .and_then(|c| serde_json::from_value(c.clone()).ok())
                        .unwrap_or_default();
                }
            }
            Err(error) => note = Some(format!("Published without captions: {}", error.message)),
        }
    }

    let prefix = public_prefix(id);
    for (name, _) in state.blobs.list(&prefix).await? {
        if !name.contains("/hls/") {
            state.blobs.delete(&name).await?;
        }
    }
    put_dir(state, &prefix, &out).await?;
    let size: i64 = state
        .blobs
        .list(&prefix)
        .await?
        .iter()
        .map(|(_, size)| *size as i64)
        .sum();
    sqlx::query(
        "UPDATE publications SET status = 'ready', title = $1, summary = $2, chapters = $3, transcript = $4,
           size_bytes = $5, duration_ms = $6, has_hls = $7, has_captions = $8, has_poster = $9, error = $10,
           source_file_id = NULL
         WHERE id = $11",
    )
    .bind(&title)
    .bind(&summary)
    .bind(serde_json::to_string(&chapters)?)
    .bind(&transcript_json)
    .bind(size)
    .bind(duration_ms)
    .bind(i64::from(has_hls))
    .bind(i64::from(has_captions))
    .bind(i64::from(has_poster))
    .bind(&note)
    .bind(id)
    .execute(state.db.pool())
    .await?;
    drop_source(state, id, &source).await?;
    Ok(())
}

async fn enrich_recording(
    state: &AppState,
    user_id: &str,
    input: &FsPath,
    dir: &FsPath,
) -> Result<(Transcript, Option<Value>)> {
    state
        .policy
        .check_compute(state, user_id, JobKind::Captions)
        .await?;
    let audio = extract_audio(state, input, dir).await?;
    let settings = state.settings().await?;
    let engine = state
        .engine
        .current()
        .map_err(|e| Error::unavailable(e.to_string()))?;
    let transcript = engine
        .transcribe(
            &audio,
            "audio/wav",
            &crate::engine::TranscribeOptions {
                model: settings.stt_model.clone(),
                ..Default::default()
            },
        )
        .await
        .map_err(|e| Error::unavailable(e.to_string()))?;
    if transcript.text.trim().is_empty() {
        return Ok((transcript, None));
    }
    let lines: String = transcript
        .segments
        .iter()
        .map(|s| format!("[{}] {}", s.start_ms, s.text))
        .collect::<Vec<_>>()
        .join("\n");
    let prompt = "You title and describe short screen recordings. Answer with JSON only: \
        {\"title\": a title under 70 characters, \"summary\": two or three sentences, \
        \"chapters\": [{\"startMs\": milliseconds from the transcript's [n] marks, \"title\": a few words}]}. \
        Give chapters only when the recording has distinct parts. Write in the transcript's language.";
    let meta = crate::jobs::complete(
        state,
        &settings,
        json!({
            "messages": [
                {"role": "system", "content": prompt},
                {"role": "user", "content": lines.chars().take(60_000).collect::<String>()}
            ],
            "stream": false,
            "response_format": {"type": "json_object"}
        }),
    )
    .await
    .ok()
    .and_then(|text| {
        let start = text.find('{')?;
        let end = text.rfind('}')?;
        serde_json::from_str::<Value>(&text[start..=end]).ok()
    });
    Ok((transcript, meta))
}

/// Links past their expiry lose their public copy.
pub async fn expire(state: &AppState) -> Result<()> {
    let expired: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM publications WHERE expires_at IS NOT NULL AND expires_at < $1 AND revoked_at IS NULL",
    )
    .bind(now_ms())
    .fetch_all(state.db.pool())
    .await?;
    for id in expired {
        state.blobs.delete_prefix(&public_prefix(&id)).await?;
        sqlx::query("UPDATE publications SET revoked_at = $1, size_bytes = 0 WHERE id = $2")
            .bind(now_ms())
            .bind(&id)
            .execute(state.db.pool())
            .await?;
    }
    Ok(())
}
