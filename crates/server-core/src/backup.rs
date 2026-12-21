//! Copies of the whole server in an S3-compatible bucket the owner chooses
//! (Cloudflare R2, Backblaze B2, Magalu Cloud, AWS, RustFS…).
//!
//! A backup is the database as JSON lines, one file per table, plus every
//! stored file. Files are kept once under `blobs/` and shared by all backups,
//! so each new backup only sends what changed. The same format restores into
//! SQLite or PostgreSQL, so a restore can also move a server between them.

use anlg_server_protocol::{Backup, BackupSettings, TokenScope};
use axum::extract::State;
use axum::{Json, Router, routing::get};
use bytes::Bytes;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sqlx::{Column, Row};

use crate::auth::Caller;
use crate::blob::{Blobs, S3Config};
use crate::db::Backend;
use crate::util::now_ms;
use crate::{AppState, Error, Result};

const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// Tables a restore never copies: the schema version belongs to the build.
const SKIPPED: &[&str] = &["schema_migrations", "backups"];

pub fn router() -> Router<AppState> {
    Router::new().route("/v1/backups", get(list).post(run_now))
}

#[derive(Debug, Serialize, Deserialize)]
struct Manifest {
    id: String,
    created_at: i64,
    version: String,
    tables: Vec<String>,
    blobs: Vec<(String, u64)>,
}

pub fn store(settings: &BackupSettings) -> Result<Blobs> {
    // A folder (such as a mounted disk) also works: `file:///mnt/backups`.
    if let Some(path) = settings
        .endpoint
        .as_deref()
        .and_then(|e| e.strip_prefix("file://"))
    {
        return Blobs::local(&std::path::Path::new(path).join(&settings.bucket)).map_err(|e| {
            Error::bad_request(format!("The backup folder could not be opened: {e}"))
        });
    }
    Blobs::s3(S3Config {
        bucket: settings.bucket.clone(),
        region: settings.region.clone(),
        endpoint: settings.endpoint.clone(),
        access_key_id: settings.access_key_id.clone(),
        secret_access_key: settings.secret_access_key.clone(),
    })
    .map_err(|e| Error::bad_request(format!("The backup bucket could not be opened: {e}")))
}

fn prefix(settings: &BackupSettings) -> String {
    settings
        .prefix
        .as_deref()
        .map(|p| p.trim_matches('/'))
        .filter(|p| !p.is_empty())
        .map(|p| format!("{p}/"))
        .unwrap_or_default()
}

async fn tables(state: &AppState) -> Result<Vec<String>> {
    let names: Vec<String> = match state.db.backend() {
        Backend::Sqlite => {
            sqlx::query_scalar(
                "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
            )
            .fetch_all(state.db.pool())
            .await?
        }
        Backend::Postgres => {
            sqlx::query_scalar(
                "SELECT CAST(tablename AS TEXT) FROM pg_tables WHERE schemaname = current_schema() ORDER BY tablename",
            )
            .fetch_all(state.db.pool())
            .await?
        }
    };
    Ok(names
        .into_iter()
        .filter(|n| !SKIPPED.contains(&n.as_str()))
        .collect())
}

fn cell(row: &sqlx::any::AnyRow, index: usize) -> Value {
    if let Ok(v) = row.try_get::<Option<i64>, _>(index) {
        return v.map(Value::from).unwrap_or(Value::Null);
    }
    if let Ok(v) = row.try_get::<Option<f64>, _>(index) {
        return v.map(Value::from).unwrap_or(Value::Null);
    }
    if let Ok(v) = row.try_get::<Option<String>, _>(index) {
        return v.map(Value::from).unwrap_or(Value::Null);
    }
    Value::Null
}

/// One table as JSON lines.
async fn dump_table(state: &AppState, table: &str) -> Result<Vec<u8>> {
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!("SELECT * FROM \"{table}\"")))
        .fetch_all(state.db.pool())
        .await?;
    let mut out = Vec::new();
    for row in &rows {
        let mut object = Map::new();
        for (index, column) in row.columns().iter().enumerate() {
            object.insert(column.name().to_string(), cell(row, index));
        }
        serde_json::to_writer(&mut out, &Value::Object(object))?;
        out.push(b'\n');
    }
    Ok(out)
}

/// Makes a backup now with the owner's settings.
pub async fn run(state: &AppState) -> Result<Backup> {
    let mut settings = state.settings().await?;
    let config = settings
        .backup
        .clone()
        .filter(|b| !b.bucket.trim().is_empty())
        .ok_or_else(|| Error::bad_request("Choose a bucket for backups first."))?;
    let result = run_with(state, &config).await;
    let mut backup_settings = config.clone();
    match &result {
        Ok(backup) => {
            backup_settings.last_backup_at = Some(backup.created_at);
            backup_settings.last_error = None;
        }
        Err(error) => backup_settings.last_error = Some(error.message.clone()),
    }
    settings.backup = Some(backup_settings);
    state.save_settings(settings).await?;
    result
}

async fn run_with(state: &AppState, config: &BackupSettings) -> Result<Backup> {
    let target = store(config)?;
    let base = prefix(config);
    let created_at = now_ms();
    let id = backup_id(created_at);
    let mut tables_done = Vec::new();
    let mut size: i64 = 0;
    for table in tables(state).await? {
        let bytes = dump_table(state, &table).await?;
        size += bytes.len() as i64;
        target
            .put(
                &format!("{base}backups/{id}/tables/{table}.jsonl"),
                Bytes::from(bytes),
            )
            .await?;
        tables_done.push(table);
    }
    let have: std::collections::HashMap<String, u64> = target
        .list(&format!("{base}blobs"))
        .await?
        .into_iter()
        .map(|(key, size)| {
            (
                key.trim_start_matches(&format!("{base}blobs/")).to_string(),
                size,
            )
        })
        .collect();
    let mut blobs = Vec::new();
    for (key, blob_size) in state.blobs.list("").await? {
        size += blob_size as i64;
        if have.get(&key) != Some(&blob_size) {
            let bytes = state.blobs.get(&key).await?;
            target.put(&format!("{base}blobs/{key}"), bytes).await?;
        }
        blobs.push((key, blob_size));
    }
    let manifest = Manifest {
        id: id.clone(),
        created_at,
        version: state.config.version.clone(),
        tables: tables_done,
        blobs,
    };
    target
        .put(
            &format!("{base}backups/{id}/manifest.json"),
            Bytes::from(serde_json::to_vec(&manifest)?),
        )
        .await?;
    sqlx::query(
        "INSERT INTO backups (id, created_at, size_bytes, files, status) VALUES ($1, $2, $3, $4, 'done')",
    )
    .bind(&id)
    .bind(created_at)
    .bind(size)
    .bind(manifest.blobs.len() as i64)
    .execute(state.db.pool())
    .await?;
    prune(state, &target, &base, config.keep.max(1)).await?;
    Ok(Backup {
        id,
        created_at,
        size_bytes: size,
        files: manifest.blobs.len() as i64,
    })
}

/// `20261221T103000Z`: sorts by time.
fn backup_id(at: i64) -> String {
    anlg_agent_access::iso_from_ms(at)[..19].replace(['-', ':'], "") + "Z"
}

/// Keeps the newest `keep` backups and the files they still name.
async fn prune(state: &AppState, target: &Blobs, base: &str, keep: i64) -> Result<()> {
    let mut manifests: Vec<String> = target
        .list(&format!("{base}backups"))
        .await?
        .into_iter()
        .map(|(key, _)| key)
        .filter(|key| key.ends_with("/manifest.json"))
        .collect();
    manifests.sort();
    let cut = manifests.len().saturating_sub(keep as usize);
    let (old, kept) = manifests.split_at(cut);
    for key in old {
        let dir = key.trim_end_matches("manifest.json");
        target.delete_prefix(dir.trim_end_matches('/')).await?;
        let id = dir
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or_default();
        sqlx::query("DELETE FROM backups WHERE id = $1")
            .bind(id)
            .execute(state.db.pool())
            .await?;
    }
    if old.is_empty() {
        return Ok(());
    }
    let mut named = std::collections::HashSet::new();
    for key in kept {
        let manifest: Manifest = serde_json::from_slice(&target.get(key).await?)?;
        named.extend(manifest.blobs.into_iter().map(|(k, _)| k));
    }
    for (key, _) in target.list(&format!("{base}blobs")).await? {
        let short = key.trim_start_matches(&format!("{base}blobs/")).to_string();
        if !named.contains(&short) {
            target.delete(&key).await?;
        }
    }
    Ok(())
}

/// The newest backup's id, or `id` when given.
pub async fn latest(config: &BackupSettings, id: Option<&str>) -> Result<String> {
    if let Some(id) = id {
        return Ok(id.to_string());
    }
    let target = store(config)?;
    let base = prefix(config);
    target
        .list(&format!("{base}backups"))
        .await?
        .into_iter()
        .map(|(key, _)| key)
        .filter(|key| key.ends_with("/manifest.json"))
        .max()
        .and_then(|key| {
            key.trim_end_matches("/manifest.json")
                .rsplit('/')
                .next()
                .map(str::to_string)
        })
        .ok_or_else(|| Error::not_found("backup"))
}

/// Puts a backup into this server, which must be new: no account yet.
pub async fn restore(state: &AppState, config: &BackupSettings, id: &str) -> Result<usize> {
    let users: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
        .fetch_one(state.db.pool())
        .await?;
    if users > 0 {
        return Err(Error::conflict(
            "This server already has accounts: restore into a new, empty server.",
        ));
    }
    let source = store(config)?;
    let base = prefix(config);
    let manifest: Manifest = serde_json::from_slice(
        &source
            .get(&format!("{base}backups/{id}/manifest.json"))
            .await?,
    )?;
    let present = tables(state).await?;
    let mut rows = 0;
    let mut tx = state.db.pool().begin().await?;
    for table in &manifest.tables {
        if !present.contains(table) {
            continue;
        }
        sqlx::query(sqlx::AssertSqlSafe(format!("DELETE FROM \"{table}\"")))
            .execute(&mut *tx)
            .await?;
        let text = source
            .get(&format!("{base}backups/{id}/tables/{table}.jsonl"))
            .await?;
        for line in text.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
            let object: Map<String, Value> = serde_json::from_slice(line)?;
            let sql = match state.db.backend() {
                Backend::Postgres => format!(
                    "INSERT INTO \"{table}\" SELECT * FROM json_populate_record(NULL::\"{table}\", CAST($1 AS json))"
                ),
                Backend::Sqlite => {
                    let columns: Vec<&String> = object.keys().collect();
                    format!(
                        "INSERT INTO \"{table}\" ({}) SELECT {}",
                        columns
                            .iter()
                            .map(|c| format!("\"{}\"", c.replace('"', "")))
                            .collect::<Vec<_>>()
                            .join(", "),
                        columns
                            .iter()
                            .map(|c| format!(
                                "json_extract($1, '$.\"{}\"')",
                                c.replace(['"', '\''], "")
                            ))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                }
            };
            sqlx::query(sqlx::AssertSqlSafe(sql))
                .bind(serde_json::to_string(&object)?)
                .execute(&mut *tx)
                .await?;
            rows += 1;
        }
    }
    tx.commit().await?;
    for (key, _) in &manifest.blobs {
        let bytes = source.get(&format!("{base}blobs/{key}")).await?;
        state.blobs.put(key, bytes).await?;
    }
    state.forget_settings().await;
    Ok(rows)
}

/// Runs the daily backup when the owner turned it on.
pub async fn scheduled(state: &AppState) -> Result<()> {
    let settings = state.settings().await?;
    let Some(config) = settings.backup.filter(|b| b.enabled) else {
        return Ok(());
    };
    if config
        .last_backup_at
        .is_some_and(|at| now_ms() - at < DAY_MS)
    {
        return Ok(());
    }
    run(state).await.map(|_| ())
}

async fn list(State(state): State<AppState>, caller: Caller) -> Result<Json<Vec<Backup>>> {
    caller.require_admin()?;
    caller.require(TokenScope::Read)?;
    let rows: Vec<(String, i64, i64, i64)> = sqlx::query_as(
        "SELECT id, created_at, size_bytes, files FROM backups ORDER BY created_at DESC LIMIT 100",
    )
    .fetch_all(state.db.pool())
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|(id, created_at, size_bytes, files)| Backup {
                id,
                created_at,
                size_bytes,
                files,
            })
            .collect(),
    ))
}

async fn run_now(State(state): State<AppState>, caller: Caller) -> Result<Json<Backup>> {
    caller.require_admin()?;
    caller.require(TokenScope::Write)?;
    state
        .limiter
        .check("backup", 3, std::time::Duration::from_secs(60 * 60))?;
    Ok(Json(run(&state).await?))
}
