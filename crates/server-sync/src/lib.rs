//! Moves rows of the app database to and from a Librelog server.
//!
//! The app schema still carries the change capture the removed sync left
//! behind: triggers that record each written row in `e2ee_dirty_rows`, and
//! `e2ee_apply_guard`, which keeps rows written by a pull from being recorded
//! again. This crate reads that queue, turns rows into [`SyncChange`]s (plain
//! JSON or sealed with the space key) and applies a server's changes back.
//!
//! The server uses the same code to keep a readable copy of a plain space,
//! so the MCP tools and search run on the app's own schema.

use std::collections::{BTreeMap, HashMap};

use anlg_e2ee::WorkspaceKey;
use anlg_server_protocol::SyncChange;
use serde_json::{Map, Value};
use sqlx::{Row, SqliteConnection, SqlitePool};

pub mod teams;

pub use teams::{Scope, Team};

/// The tables whose writes the capture triggers record, parents first so a
/// pull inserts a folder before its notes.
pub const SYNCED_TABLES: &[&str] = &[
    "folders",
    "tags",
    "humans",
    "organizations",
    "sessions",
    "session_documents",
    "session_participants",
    "session_attachments",
    "session_tags",
    "transcripts",
    "action_items",
    "daily_notes",
    "synced_preferences",
];

/// Columns that belong to one device, never to the space.
const LOCAL_COLUMNS: &[&str] = &["workspace_id"];

/// The `field` the whole row is sealed under.
pub const ROW_FIELD: &str = "$row";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Sqlx(#[from] sqlx::Error),
    #[error(transparent)]
    Crypto(#[from] anlg_e2ee::Error),
    #[error("the change is not valid: {0}")]
    Invalid(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// A row the device wrote and has not yet pushed.
#[derive(Debug, Clone, PartialEq)]
pub struct OutgoingRow {
    pub table: String,
    pub row_id: String,
    pub generation: i64,
    /// `None` once the row is gone: the change is a delete.
    pub row: Option<Map<String, Value>>,
}

impl OutgoingRow {
    pub fn deleted(&self) -> bool {
        self.row.is_none()
    }
}

/// A row as a server change carries it once opened.
#[derive(Debug, Clone, PartialEq)]
pub struct IncomingRow {
    pub table: String,
    pub row_id: String,
    pub row: Option<Map<String, Value>>,
    /// Written by this person, on any of their devices. Only then may a team's
    /// change take over a note that is personal here.
    pub mine: bool,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct ApplyReport {
    pub applied: usize,
    /// Rows the device changed meanwhile: its own edit wins and is pushed next.
    pub kept_local: usize,
    /// Rows that belong to another space here, and stay there.
    pub refused: usize,
    /// Tables this build does not know, from a newer app.
    pub skipped: usize,
    /// Rows the database refused, such as a note whose folder never arrived.
    pub failed: Vec<(String, String, String)>,
}

pub fn plain_record_id(table: &str, row_id: &str) -> String {
    format!("{table}/{row_id}")
}

/// A writer id for the sealed envelope: 32 lowercase hex characters.
pub fn writer_id(device_id: &str) -> String {
    let hex: String = device_id
        .chars()
        .filter(char::is_ascii_hexdigit)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    format!("{hex:0>32}")[..32].to_string()
}

/// The device's binding to its local workspace, which every synced row carries.
pub async fn local_workspace_id(pool: &SqlitePool) -> Result<String> {
    let id: Option<String> = sqlx::query_scalar(
        "SELECT json_extract(value_json, '$.workspace_id') FROM app_settings WHERE id = ?",
    )
    .bind(anlg_db_app::LOCAL_WORKSPACE_BINDING_ID)
    .fetch_optional(pool)
    .await?
    .flatten();
    id.ok_or_else(|| Error::Invalid("the database has no workspace binding".into()))
}

async fn columns(conn: &mut SqliteConnection, table: &str) -> Result<Vec<(String, bool)>> {
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
        "PRAGMA table_info(\"{table}\")"
    )))
    .fetch_all(conn)
    .await?;
    Ok(rows
        .iter()
        .map(|row| {
            let name: String = row.get("name");
            let pk: i64 = row.get("pk");
            (name, pk > 0)
        })
        .collect())
}

fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// Rows of the personal library written since the last push, oldest first.
/// A team's notes are never among them: see [`teams::pending`].
pub async fn pending(pool: &SqlitePool, limit: i64) -> Result<Vec<OutgoingRow>> {
    teams::pending(pool, &Scope::Library, limit).await
}

/// Reads the rows a queue names, as they are now.
async fn read_rows(
    conn: &mut SqliteConnection,
    workspace_id: &str,
    dirty: Vec<(String, String, i64)>,
) -> Result<Vec<OutgoingRow>> {
    let mut cached: HashMap<String, Vec<(String, bool)>> = HashMap::new();
    let mut out = Vec::with_capacity(dirty.len());
    for (table, row_id, generation) in dirty {
        if !SYNCED_TABLES.contains(&table.as_str()) {
            continue;
        }
        if !cached.contains_key(&table) {
            let cols = columns(&mut *conn, &table).await?;
            cached.insert(table.clone(), cols);
        }
        let cols = &cached[&table];
        let object = cols
            .iter()
            .filter(|(name, _)| !LOCAL_COLUMNS.contains(&name.as_str()))
            .map(|(name, _)| format!("'{}', {}", name.replace('\'', "''"), quote(name)))
            .collect::<Vec<_>>()
            .join(", ");
        let json: Option<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT json_object({object}) FROM {} WHERE workspace_id = ? AND id = ?",
            quote(&table)
        )))
        .bind(workspace_id)
        .bind(&row_id)
        .fetch_optional(&mut *conn)
        .await?;
        let row = match json {
            Some(json) => match serde_json::from_str(&json) {
                Ok(Value::Object(map)) => Some(map),
                _ => return Err(Error::Invalid(format!("{table}/{row_id} is not an object"))),
            },
            None => None,
        };
        out.push(OutgoingRow {
            table,
            row_id,
            generation,
            row,
        });
    }
    Ok(out)
}

/// Forgets pushed rows, unless the device wrote them again since.
pub async fn acknowledge(pool: &SqlitePool, rows: &[OutgoingRow]) -> Result<()> {
    let workspace_id = local_workspace_id(pool).await?;
    let mut tx = pool.begin().await?;
    for row in rows {
        if row.generation == teams::RETRACTED {
            sqlx::query("DELETE FROM space_retractions WHERE table_name = ? AND row_id = ?")
                .bind(&row.table)
                .bind(&row.row_id)
                .execute(&mut *tx)
                .await?;
            continue;
        }
        sqlx::query(
            "DELETE FROM e2ee_dirty_rows
             WHERE workspace_id = ? AND table_name = ? AND row_id = ? AND generation = ?",
        )
        .bind(&workspace_id)
        .bind(&row.table)
        .bind(&row.row_id)
        .bind(row.generation)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Queues the whole library (a team's notes stay out of the push), for a space that has not received it yet. The
/// queue otherwise holds only what changed since the last push, wherever that
/// push went.
pub async fn queue_everything(pool: &SqlitePool) -> Result<()> {
    let workspace_id = local_workspace_id(pool).await?;
    let mut tx = pool.begin().await?;
    for table in SYNCED_TABLES {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "INSERT INTO e2ee_dirty_rows (workspace_id, table_name, row_id)
             SELECT workspace_id, '{table}', id FROM {} WHERE workspace_id = ?
             ON CONFLICT (workspace_id, table_name, row_id) DO NOTHING",
            quote(table)
        )))
        .bind(&workspace_id)
        .execute(&mut *tx)
        .await?;
    }
    // A space new to this library never had what moved to a team.
    sqlx::query("DELETE FROM space_retractions")
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// What happens to a row that is waiting to be pushed when the server has
/// another version of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Waiting {
    /// The device's edit stays: the push that follows carries it to everyone,
    /// so the last writer still wins.
    Keep,
    /// The most recently updated one stays. For the first sync with a space,
    /// where every row waits, edited or not.
    Newest,
}

/// Applies the personal space's rows in one transaction, parents first.
pub async fn apply(
    pool: &SqlitePool,
    rows: &[IncomingRow],
    waiting: Waiting,
) -> Result<ApplyReport> {
    apply_in(pool, &Scope::Library, rows, waiting).await
}

/// Applies a space's rows, keeping the notes of every other space as they are.
pub async fn apply_in(
    pool: &SqlitePool,
    scope: &Scope,
    rows: &[IncomingRow],
    waiting: Waiting,
) -> Result<ApplyReport> {
    let workspace_id = local_workspace_id(pool).await?;
    let mut ordered: BTreeMap<(usize, usize), &IncomingRow> = BTreeMap::new();
    let mut report = ApplyReport::default();
    for (index, row) in rows.iter().enumerate() {
        match SYNCED_TABLES.iter().position(|t| *t == row.table) {
            Some(rank) => {
                // Deletes go children first.
                let rank = if row.row.is_none() {
                    SYNCED_TABLES.len() * 2 - rank
                } else {
                    rank
                };
                ordered.insert((rank, index), row);
            }
            None => report.skipped += 1,
        }
    }

    // It reads before it writes, and SQLite fails such a transaction at once,
    // without waiting, when another connection wrote in between.
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    sqlx::query("PRAGMA defer_foreign_keys = ON")
        .execute(&mut *tx)
        .await?;
    let mut cached: HashMap<String, Vec<(String, bool)>> = HashMap::new();
    for original in ordered.values() {
        let row = match teams::admit(&mut tx, scope, original, &workspace_id).await? {
            teams::Admission::Take(row) => row,
            teams::Admission::Refuse => {
                report.refused += 1;
                continue;
            }
            teams::Admission::Skip => {
                report.skipped += 1;
                continue;
            }
        };
        let row = &row;
        let dirty: Option<i64> = sqlx::query_scalar(
            "SELECT generation FROM e2ee_dirty_rows
             WHERE workspace_id = ? AND table_name = ? AND row_id = ?",
        )
        .bind(&workspace_id)
        .bind(&row.table)
        .bind(&row.row_id)
        .fetch_optional(&mut *tx)
        .await?;
        if dirty.is_some() {
            if waiting == Waiting::Keep || !is_newer(&mut tx, row, &workspace_id).await? {
                report.kept_local += 1;
                continue;
            }
            sqlx::query(
                "DELETE FROM e2ee_dirty_rows
                 WHERE workspace_id = ? AND table_name = ? AND row_id = ?",
            )
            .bind(&workspace_id)
            .bind(&row.table)
            .bind(&row.row_id)
            .execute(&mut *tx)
            .await?;
        }
        if !cached.contains_key(&row.table) {
            let cols = columns(&mut tx, &row.table).await?;
            cached.insert(row.table.clone(), cols);
        }
        let cols = &cached[&row.table];

        sqlx::query(
            "INSERT OR IGNORE INTO e2ee_apply_guard (workspace_id, table_name, row_id) VALUES (?, ?, ?)",
        )
        .bind(&workspace_id)
        .bind(&row.table)
        .bind(&row.row_id)
        .execute(&mut *tx)
        .await?;

        let result = match &row.row {
            None => sqlx::query(sqlx::AssertSqlSafe(format!(
                "DELETE FROM {} WHERE workspace_id = ? AND id = ?",
                quote(&row.table)
            )))
            .bind(&workspace_id)
            .bind(&row.row_id)
            .execute(&mut *tx)
            .await
            .map(|_| ())
            .map_err(Error::from),
            Some(values) => upsert(&mut tx, &row.table, cols, values, &workspace_id).await,
        };

        sqlx::query(
            "DELETE FROM e2ee_apply_guard WHERE workspace_id = ? AND table_name = ? AND row_id = ?",
        )
        .bind(&workspace_id)
        .bind(&row.table)
        .bind(&row.row_id)
        .execute(&mut *tx)
        .await?;

        match result {
            Ok(()) => {
                teams::applied(&mut tx, scope, row, &workspace_id).await?;
                report.applied += 1
            }
            Err(Error::Sqlx(sqlx::Error::Database(error))) => {
                report
                    .failed
                    .push((row.table.clone(), row.row_id.clone(), error.to_string()));
            }
            Err(error) => return Err(error),
        }
    }

    if let Err(error) = tx.commit().await {
        // A parent that never arrived: retry row by row so the rest still lands.
        if rows.len() > 1 {
            let mut report = ApplyReport::default();
            for row in rows {
                match Box::pin(apply_in(pool, scope, std::slice::from_ref(row), waiting)).await {
                    Ok(single) => merge(&mut report, single),
                    Err(Error::Sqlx(error)) => report.failed.push((
                        row.table.clone(),
                        row.row_id.clone(),
                        error.to_string(),
                    )),
                    Err(error) => return Err(error),
                }
            }
            return Ok(report);
        }
        return Err(error.into());
    }
    Ok(report)
}

/// Whether the server's version of a row was updated after the device's.
async fn is_newer(
    conn: &mut SqliteConnection,
    row: &IncomingRow,
    workspace_id: &str,
) -> Result<bool> {
    let Some(theirs) = row
        .row
        .as_ref()
        .and_then(|values| values.get("updated_at"))
        .and_then(Value::as_str)
    else {
        return Ok(false);
    };
    let ours: Option<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT updated_at FROM {} WHERE workspace_id = ? AND id = ?",
        quote(&row.table)
    )))
    .bind(workspace_id)
    .bind(&row.row_id)
    .fetch_optional(conn)
    .await?;
    Ok(ours.is_some_and(|ours| theirs > ours.as_str()))
}

fn merge(into: &mut ApplyReport, from: ApplyReport) {
    into.applied += from.applied;
    into.kept_local += from.kept_local;
    into.refused += from.refused;
    into.skipped += from.skipped;
    into.failed.extend(from.failed);
}

async fn upsert(
    conn: &mut SqliteConnection,
    table: &str,
    cols: &[(String, bool)],
    values: &Map<String, Value>,
    workspace_id: &str,
) -> Result<()> {
    let known: Vec<&(String, bool)> = cols
        .iter()
        .filter(|(name, _)| name == "workspace_id" || values.contains_key(name))
        .collect();
    if !known.iter().any(|(name, _)| name == "id") {
        return Err(Error::Invalid(format!("{table} row without id")));
    }
    let names = known
        .iter()
        .map(|(name, _)| quote(name))
        .collect::<Vec<_>>()
        .join(", ");
    let selects = known
        .iter()
        .map(|(name, _)| {
            if name == "workspace_id" {
                "?2".to_string()
            } else {
                format!("json_extract(?1, '$.\"{}\"')", name.replace('"', ""))
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    let pk = cols
        .iter()
        .filter(|(_, pk)| *pk)
        .map(|(name, _)| quote(name))
        .collect::<Vec<_>>()
        .join(", ");
    let updates = known
        .iter()
        .filter(|(_, pk)| !*pk)
        .map(|(name, _)| format!("{0} = excluded.{0}", quote(name)))
        .collect::<Vec<_>>();
    let conflict = if updates.is_empty() {
        "DO NOTHING".to_string()
    } else {
        format!("DO UPDATE SET {}", updates.join(", "))
    };
    // Objects and arrays stay JSON text, as the app stores them.
    let mut flattened = values.clone();
    for value in flattened.values_mut() {
        if value.is_object() || value.is_array() {
            *value = Value::String(value.to_string());
        }
    }
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO {} ({names}) SELECT {selects} WHERE true ON CONFLICT ({pk}) {conflict}",
        quote(table)
    )))
    .bind(Value::Object(flattened).to_string())
    .bind(workspace_id)
    .execute(conn)
    .await?;
    Ok(())
}

/// A pending row as a plain change.
pub fn to_plain_change(row: &OutgoingRow, edited_at: i64) -> SyncChange {
    SyncChange {
        record_id: plain_record_id(&row.table, &row.row_id),
        table: Some(row.table.clone()),
        row_id: Some(row.row_id.clone()),
        deleted: row.deleted(),
        payload: row
            .row
            .as_ref()
            .map(|row| Value::Object(row.clone()).to_string())
            .unwrap_or_default(),
        edited_at,
    }
}

/// A pending row sealed with the space key: the server sees a blind id only.
pub fn to_sealed_change(
    key: &WorkspaceKey,
    space_id: &str,
    writer_id: &str,
    revision: u64,
    row: &OutgoingRow,
    edited_at: i64,
) -> Result<SyncChange> {
    let mut value = Map::new();
    value.insert("table".into(), Value::String(row.table.clone()));
    value.insert("rowId".into(), Value::String(row.row_id.clone()));
    value.insert(
        "row".into(),
        row.row.clone().map(Value::Object).unwrap_or(Value::Null),
    );
    let sealed = key.seal_field_at(
        space_id,
        &row.table,
        &row.row_id,
        ROW_FIELD,
        writer_id,
        revision,
        row.deleted(),
        Some(edited_at.max(0) as u64),
        Value::Object(value),
    )?;
    Ok(SyncChange {
        record_id: sealed.record_id,
        table: None,
        row_id: None,
        // The server learns that a record was deleted, so it can list deletes to restore.
        deleted: row.deleted(),
        payload: sealed.payload,
        edited_at,
    })
}

/// Opens a change into a row to apply, whichever way it travelled.
pub fn open_change(
    change: &SyncChange,
    space_id: &str,
    key: Option<&WorkspaceKey>,
) -> Result<IncomingRow> {
    match (&change.table, &change.row_id) {
        (Some(table), Some(row_id)) => {
            let row = if change.deleted {
                None
            } else {
                match serde_json::from_str(&change.payload) {
                    Ok(Value::Object(map)) => Some(map),
                    _ => return Err(Error::Invalid(format!("{table}/{row_id} payload"))),
                }
            };
            Ok(IncomingRow {
                table: table.clone(),
                row_id: row_id.clone(),
                row,
                mine: false,
            })
        }
        _ => {
            let key = key.ok_or(anlg_e2ee::Error::UnknownKey)?;
            let opened = key.open_field(space_id, &change.record_id, &change.payload)?;
            let row = if opened.deleted {
                None
            } else {
                match opened.value.get("row") {
                    Some(Value::Object(map)) => Some(map.clone()),
                    _ => return Err(Error::Invalid("sealed row".into())),
                }
            };
            Ok(IncomingRow {
                table: opened.table,
                row_id: opened.row_id,
                row,
                mine: false,
            })
        }
    }
}

#[cfg(test)]
mod tests;
