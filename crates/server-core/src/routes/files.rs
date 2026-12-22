//! Audio, attachments and captures, uploaded in parts and read back on
//! demand with byte ranges. Parts are stored as they arrive, so a screen
//! recording uploads while it is still recording.

use anlg_server_protocol::{
    CreateFile, FileInfo, FileKind, FileStatus, TokenScope, ViewLink, enum_str, parse_enum,
};
use axum::body::{Body, Bytes};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::get, routing::post, routing::put};
use futures_util::StreamExt;
use serde::Deserialize;
use sqlx::Row;

use crate::auth::{Caller, space_role};
use crate::util::{new_id, now_ms};
use crate::{AppState, Error, Result};

pub const PART_SIZE: i64 = 8 * 1024 * 1024;
const MAX_FILE_BYTES: i64 = 50 * 1024 * 1024 * 1024;
const UPLOAD_TTL_MS: i64 = 7 * 24 * 60 * 60 * 1000;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/v1/files", post(create).get(list))
        .route("/v1/files/{id}", get(download).delete(remove))
        .route("/v1/files/{id}/info", get(info))
        .route("/v1/files/{id}/parts/{part}", put(upload_part))
        .route("/v1/files/{id}/complete", post(complete))
        .route("/v1/files/{id}/link", get(link))
        .route("/v1/files/{id}/signed", get(signed_download))
}

pub fn part_key(file_id: &str, part: i64) -> String {
    format!("files/{file_id}/{part:08}")
}

pub fn file_from_row(row: &sqlx::any::AnyRow) -> FileInfo {
    let kind: String = row.get("kind");
    let status: String = row.get("status");
    let encrypted: i64 = row.get("encrypted");
    FileInfo {
        id: row.get("id"),
        space_id: row.get("space_id"),
        kind: parse_enum(&kind).unwrap_or(FileKind::Attachment),
        name: row.get("name"),
        mime: row.get("mime"),
        size_bytes: row.get("size_bytes"),
        sha256: row.get("sha256"),
        encrypted: encrypted != 0,
        status: parse_enum(&status).unwrap_or(FileStatus::Uploading),
        part_size: row.get("part_size"),
        created_at: row.get("created_at"),
        expires_at: row.get("expires_at"),
        parent_id: row.get("parent_id"),
    }
}

/// Recordings stay with the person who made them: other members of a space
/// see them only through a link they were given. The one exception is the
/// audio of a team space's note, which is the team's like the note.
pub fn is_recording(kind: FileKind) -> bool {
    matches!(kind, FileKind::Audio | FileKind::Capture)
}

async fn is_team_note_audio(state: &AppState, file: &FileInfo) -> Result<bool> {
    let (FileKind::Audio, Some(space_id), Some(_)) = (file.kind, &file.space_id, &file.parent_id)
    else {
        return Ok(false);
    };
    let team: Option<i64> =
        sqlx::query_scalar("SELECT team FROM spaces WHERE id = $1 AND deleted_at IS NULL")
            .bind(space_id)
            .fetch_optional(state.db.pool())
            .await?;
    Ok(team == Some(1))
}

/// A file the caller may read: their own, or one in a space they belong to.
pub async fn readable_file(state: &AppState, caller: &Caller, id: &str) -> Result<FileInfo> {
    let row = sqlx::query("SELECT * FROM files WHERE id = $1")
        .bind(id)
        .fetch_optional(state.db.pool())
        .await?
        .ok_or_else(|| Error::not_found("file"))?;
    let owner: String = row.get("user_id");
    let file = file_from_row(&row);
    if owner != caller.user_id {
        if is_recording(file.kind) && !is_team_note_audio(state, &file).await? {
            return Err(Error::not_found("file"));
        }
        match &file.space_id {
            Some(space_id) => {
                space_role(state, caller, space_id).await?;
            }
            None => return Err(Error::not_found("file")),
        }
    }
    Ok(file)
}

pub async fn owned_file(state: &AppState, caller: &Caller, id: &str) -> Result<FileInfo> {
    let row = sqlx::query("SELECT * FROM files WHERE id = $1 AND user_id = $2")
        .bind(id)
        .bind(&caller.user_id)
        .fetch_optional(state.db.pool())
        .await?
        .ok_or_else(|| Error::not_found("file"))?;
    Ok(file_from_row(&row))
}

pub async fn create_file(state: &AppState, caller: &Caller, body: &CreateFile) -> Result<FileInfo> {
    caller.require(TokenScope::Write)?;
    if body.size_bytes < 0 || body.size_bytes > MAX_FILE_BYTES {
        return Err(Error::bad_request("Files are at most 50 GB."));
    }
    if let Some(space_id) = &body.space_id {
        crate::auth::require_space_write(state, caller, space_id).await?;
    }
    crate::policy::ensure_room(state, &caller.user_id, body.size_bytes).await?;
    let id = new_id();
    let now = now_ms();
    sqlx::query(
        "INSERT INTO files (id, user_id, space_id, kind, name, mime, size_bytes, sha256, encrypted, status, part_size, created_at, expires_at, parent_id)
         VALUES ($1, $2, $3, $4, $5, $6, 0, $7, $8, 'uploading', $9, $10, $11, $12)",
    )
    .bind(&id)
    .bind(&caller.user_id)
    .bind(&body.space_id)
    .bind(enum_str(&body.kind))
    .bind(body.name.chars().take(255).collect::<String>())
    .bind(&body.mime)
    .bind(&body.sha256)
    .bind(i64::from(body.encrypted))
    .bind(PART_SIZE)
    .bind(now)
    .bind(now + UPLOAD_TTL_MS)
    .bind(body.parent_id.as_deref().map(|p| p.chars().take(128).collect::<String>()))
    .execute(state.db.pool())
    .await?;
    let row = sqlx::query("SELECT * FROM files WHERE id = $1")
        .bind(&id)
        .fetch_one(state.db.pool())
        .await?;
    Ok(file_from_row(&row))
}

async fn create(
    State(state): State<AppState>,
    caller: Caller,
    Json(body): Json<CreateFile>,
) -> Result<Json<FileInfo>> {
    Ok(Json(create_file(&state, &caller, &body).await?))
}

#[derive(Deserialize)]
struct ListQuery {
    kind: Option<String>,
    space_id: Option<String>,
    parent_id: Option<String>,
    /// Only files created before this time, to page back.
    before: Option<i64>,
}

async fn list(
    State(state): State<AppState>,
    caller: Caller,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<FileInfo>>> {
    caller.require(TokenScope::Read)?;
    let rows = sqlx::query(
        // Asking for one note's files in a team space lists every member's.
        "SELECT * FROM files WHERE (user_id = $1 OR (
             parent_id = $4 AND space_id = $3 AND status = 'ready' AND kind IN ('audio', 'attachment')
             AND EXISTS (SELECT 1 FROM spaces s JOIN space_members m ON m.space_id = s.id
                         WHERE s.id = $3 AND s.team = 1 AND s.deleted_at IS NULL AND m.user_id = $1)
           ))
           AND ($2 IS NULL OR kind = $2) AND ($3 IS NULL OR space_id = $3)
           AND ($4 IS NULL OR parent_id = $4)
           AND created_at < $5
         ORDER BY created_at DESC LIMIT 500",
    )
    .bind(&caller.user_id)
    .bind(&query.kind)
    .bind(&query.space_id)
    .bind(&query.parent_id)
    .bind(query.before.unwrap_or(i64::MAX))
    .fetch_all(state.db.pool())
    .await?;
    Ok(Json(rows.iter().map(file_from_row).collect()))
}

async fn info(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> Result<Json<FileInfo>> {
    caller.require(TokenScope::Read)?;
    Ok(Json(readable_file(&state, &caller, &id).await?))
}

async fn upload_part(
    State(state): State<AppState>,
    caller: Caller,
    Path((id, part)): Path<(String, i64)>,
    body: Bytes,
) -> Result<StatusCode> {
    caller.require(TokenScope::Write)?;
    let file = owned_file(&state, &caller, &id).await?;
    if file.status != FileStatus::Uploading {
        return Err(Error::conflict("This file is already complete."));
    }
    if !(0..100_000).contains(&part) || body.len() as i64 > file.part_size || body.is_empty() {
        return Err(Error::bad_request(format!(
            "Send parts numbered from 0, each 1 byte to {} bytes.",
            file.part_size
        )));
    }
    crate::policy::ensure_room(&state, &caller.user_id, body.len() as i64).await?;
    let size = body.len() as i64;
    state.blobs.put(&part_key(&id, part), body).await?;
    sqlx::query(
        "INSERT INTO file_parts (file_id, part, size_bytes) VALUES ($1, $2, $3)
         ON CONFLICT (file_id, part) DO UPDATE SET size_bytes = excluded.size_bytes",
    )
    .bind(&id)
    .bind(part)
    .bind(size)
    .execute(state.db.pool())
    .await?;
    sqlx::query(
        "UPDATE files SET size_bytes = (SELECT CAST(COALESCE(SUM(size_bytes), 0) AS BIGINT) FROM file_parts WHERE file_id = $1)
         WHERE id = $1",
    )
    .bind(&id)
    .execute(state.db.pool())
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn complete(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> Result<Json<FileInfo>> {
    caller.require(TokenScope::Write)?;
    let file = owned_file(&state, &caller, &id).await?;
    if file.status == FileStatus::Ready {
        return Ok(Json(file));
    }
    let parts: Vec<(i64, i64)> =
        sqlx::query_as("SELECT part, size_bytes FROM file_parts WHERE file_id = $1 ORDER BY part")
            .bind(&id)
            .fetch_all(state.db.pool())
            .await?;
    if parts.is_empty() {
        return Err(Error::bad_request("Upload at least one part first."));
    }
    for (index, (part, size)) in parts.iter().enumerate() {
        let last = index + 1 == parts.len();
        if *part != index as i64 || (!last && *size != file.part_size) {
            return Err(Error::bad_request(format!(
                "Part {index} is missing or short; every part but the last is {} bytes.",
                file.part_size
            )));
        }
    }
    sqlx::query(
        "UPDATE files SET status = 'ready', completed_at = $1, expires_at = NULL WHERE id = $2",
    )
    .bind(now_ms())
    .bind(&id)
    .execute(state.db.pool())
    .await?;
    let file = owned_file(&state, &caller, &id).await?;
    crate::publish::upload_completed(&state, &file).await?;
    Ok(Json(file))
}

/// Reads `range` (inclusive end) of a file stored in parts.
pub async fn read_range(
    state: &AppState,
    file_id: &str,
    part_size: i64,
    start: i64,
    end: i64,
) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity((end - start + 1).max(0) as usize);
    let mut position = start;
    while position <= end {
        let part = position / part_size;
        let offset = position % part_size;
        let take_to = (end - part * part_size).min(part_size - 1);
        let bytes = state
            .blobs
            .get_range(
                &part_key(file_id, part),
                offset as u64..(take_to + 1) as u64,
            )
            .await?;
        if bytes.is_empty() {
            break;
        }
        position += bytes.len() as i64;
        out.extend_from_slice(&bytes);
    }
    Ok(out)
}

/// Copies a ready file to a local path, for ffmpeg and the engines.
pub async fn to_local(state: &AppState, file_id: &str, path: &std::path::Path) -> Result<()> {
    use tokio::io::AsyncWriteExt;
    let parts: Vec<i64> =
        sqlx::query_scalar("SELECT part FROM file_parts WHERE file_id = $1 ORDER BY part")
            .bind(file_id)
            .fetch_all(state.db.pool())
            .await?;
    let mut out = tokio::fs::File::create(path).await?;
    for part in parts {
        let mut stream = state.blobs.stream(&part_key(file_id, part)).await?;
        while let Some(chunk) = stream.next().await {
            out.write_all(&chunk?).await?;
        }
    }
    out.flush().await?;
    Ok(())
}

pub async fn delete_file(state: &AppState, file_id: &str) -> Result<()> {
    state
        .blobs
        .delete_prefix(&format!("files/{file_id}"))
        .await?;
    sqlx::query("DELETE FROM file_parts WHERE file_id = $1")
        .bind(file_id)
        .execute(state.db.pool())
        .await?;
    sqlx::query("DELETE FROM files WHERE id = $1")
        .bind(file_id)
        .execute(state.db.pool())
        .await?;
    Ok(())
}

/// Parses `bytes=a-b`, `bytes=a-` and `bytes=-n` against a known size.
pub fn parse_range(headers: &HeaderMap, size: i64) -> Option<(i64, i64)> {
    let value = headers.get(header::RANGE)?.to_str().ok()?;
    let spec = value.strip_prefix("bytes=")?.split(',').next()?.trim();
    let (a, b) = spec.split_once('-')?;
    let (start, end) = match (a.trim(), b.trim()) {
        ("", n) => {
            let n: i64 = n.parse().ok()?;
            ((size - n).max(0), size - 1)
        }
        (a, "") => (a.parse().ok()?, size - 1),
        (a, b) => (a.parse().ok()?, b.parse::<i64>().ok()?.min(size - 1)),
    };
    (start <= end && start < size).then_some((start, end))
}

/// Answers a download from stored parts, whole or by range.
pub async fn serve_parts(
    state: &AppState,
    file_id: &str,
    part_size: i64,
    size: i64,
    mime: &str,
    headers: &HeaderMap,
    disposition: Option<String>,
) -> Result<Response> {
    let mut response_headers = HeaderMap::new();
    response_headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(mime).unwrap_or(HeaderValue::from_static("application/octet-stream")),
    );
    response_headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    if let Some(disposition) = disposition
        && let Ok(value) = HeaderValue::from_str(&disposition)
    {
        response_headers.insert(header::CONTENT_DISPOSITION, value);
    }
    if size == 0 {
        return Ok((StatusCode::OK, response_headers, Body::empty()).into_response());
    }
    if let Some((start, end)) = parse_range(headers, size) {
        let bytes = read_range(state, file_id, part_size, start, end).await?;
        response_headers.insert(
            header::CONTENT_RANGE,
            HeaderValue::from_str(&format!("bytes {start}-{end}/{size}")).expect("ascii"),
        );
        return Ok((StatusCode::PARTIAL_CONTENT, response_headers, bytes).into_response());
    }
    if headers.contains_key(header::RANGE) {
        response_headers.insert(
            header::CONTENT_RANGE,
            HeaderValue::from_str(&format!("bytes */{size}")).expect("ascii"),
        );
        return Ok((StatusCode::RANGE_NOT_SATISFIABLE, response_headers).into_response());
    }
    let parts: Vec<i64> =
        sqlx::query_scalar("SELECT part FROM file_parts WHERE file_id = $1 ORDER BY part")
            .bind(file_id)
            .fetch_all(state.db.pool())
            .await?;
    let blobs = state.blobs.clone();
    let file_id = file_id.to_string();
    let stream = futures_util::stream::iter(parts)
        .then(move |part| {
            let blobs = blobs.clone();
            let key = part_key(&file_id, part);
            async move { blobs.get(&key).await }
        })
        .map(|r| r.map_err(std::io::Error::other));
    response_headers.insert(
        header::CONTENT_LENGTH,
        HeaderValue::from_str(&size.to_string()).expect("ascii"),
    );
    Ok((StatusCode::OK, response_headers, Body::from_stream(stream)).into_response())
}

async fn download(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Response> {
    caller.require(TokenScope::Read)?;
    let file = readable_file(&state, &caller, &id).await?;
    if file.status != FileStatus::Ready {
        return Err(Error::conflict("This file is still uploading."));
    }
    serve_parts(
        &state,
        &id,
        file.part_size,
        file.size_bytes,
        &file.mime,
        &headers,
        None,
    )
    .await
}

/// A link that downloads one file without signing in, for an agent that
/// cannot send the token (such as a video player). It works for `ttl_ms`.
pub async fn signed_url(state: &AppState, file_id: &str, ttl_ms: i64) -> Result<Option<String>> {
    let Some(base) = state.public_base().await else {
        return Ok(None);
    };
    let key =
        crate::public::unlock_key(state, &format!("file:{file_id}"), now_ms() + ttl_ms).await?;
    Ok(Some(format!(
        "{base}/v1/files/{file_id}/signed?k={}",
        url::form_urlencoded::byte_serialize(key.as_bytes()).collect::<String>()
    )))
}

/// A link the app opens in the browser or a player, for whoever may read the
/// file; it works for six hours.
async fn link(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> Result<Json<ViewLink>> {
    caller.require(TokenScope::Read)?;
    let file = readable_file(&state, &caller, &id).await?;
    if file.status != FileStatus::Ready {
        return Err(Error::conflict("This file is still uploading."));
    }
    let ttl_ms = 6 * 3_600_000;
    let url = signed_url(&state, &id, ttl_ms)
        .await?
        .ok_or_else(|| Error::unavailable("The server has no public address for links."))?;
    Ok(Json(ViewLink {
        url,
        expires_at: now_ms() + ttl_ms,
    }))
}

#[derive(Deserialize)]
struct SignedQuery {
    k: String,
}

async fn signed_download(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<SignedQuery>,
    headers: HeaderMap,
) -> Result<Response> {
    if !crate::public::key_valid(&state, &format!("file:{id}"), Some(&query.k)).await {
        return Err(Error::forbidden(
            "This link expired. Ask the agent's tool for a new one.",
        ));
    }
    let row = sqlx::query("SELECT * FROM files WHERE id = $1")
        .bind(&id)
        .fetch_optional(state.db.pool())
        .await?
        .ok_or_else(|| Error::not_found("file"))?;
    let file = file_from_row(&row);
    if file.status != FileStatus::Ready {
        return Err(Error::conflict("This file is still uploading."));
    }
    serve_parts(
        &state,
        &id,
        file.part_size,
        file.size_bytes,
        &file.mime,
        &headers,
        None,
    )
    .await
}

/// A whole file in memory: for frames and other small files only.
pub async fn read_all(state: &AppState, file: &FileInfo, max: i64) -> Result<Vec<u8>> {
    if file.size_bytes > max {
        return Err(Error::bad_request(format!(
            "The file is {} bytes, over the {max} bytes read at once.",
            file.size_bytes
        )));
    }
    let parts: Vec<i64> =
        sqlx::query_scalar("SELECT part FROM file_parts WHERE file_id = $1 ORDER BY part")
            .bind(&file.id)
            .fetch_all(state.db.pool())
            .await?;
    let mut out = Vec::with_capacity(file.size_bytes.max(0) as usize);
    for part in parts {
        out.extend_from_slice(&state.blobs.get(&part_key(&file.id, part)).await?);
    }
    Ok(out)
}

async fn remove(
    State(state): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> Result<StatusCode> {
    caller.require(TokenScope::Write)?;
    owned_file(&state, &caller, &id).await?;
    delete_file(&state, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_cover_open_and_suffix_forms() {
        let mut headers = HeaderMap::new();
        headers.insert(header::RANGE, HeaderValue::from_static("bytes=10-"));
        assert_eq!(parse_range(&headers, 100), Some((10, 99)));
        headers.insert(header::RANGE, HeaderValue::from_static("bytes=-10"));
        assert_eq!(parse_range(&headers, 100), Some((90, 99)));
        headers.insert(header::RANGE, HeaderValue::from_static("bytes=5-500"));
        assert_eq!(parse_range(&headers, 100), Some((5, 99)));
        headers.insert(header::RANGE, HeaderValue::from_static("bytes=200-"));
        assert_eq!(parse_range(&headers, 100), None);
    }
}
