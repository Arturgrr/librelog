//! `library.db`: the rows a backup holds, copied out of the app's database.
//!
//! All tables are read in one transaction. In WAL mode that is a consistent
//! view of the database at one moment, taken while the app keeps writing, as
//! `VACUUM INTO` gives, but only the rows that belong in the file are ever
//! written to disk: no secret has to be deleted from a copy afterwards.

use std::path::Path;

use sqlx::sqlite::{SqliteConnectOptions, SqliteConnection};
use sqlx::{AssertSqlSafe, ConnectOptions, Connection, Row};

use crate::manifest::{Counts, LeftOut};
use crate::tables::{LEFT_OUT_COLUMNS, LIBRARY_TABLES, NOTE_TABLES, Owner, is_known, quote};
use crate::{Error, Result, settings};

pub(crate) struct Snapshot {
    pub created_at: String,
    pub counts: Counts,
    pub left_out: Vec<LeftOut>,
    pub own_ids: Vec<String>,
    pub notes: Vec<String>,
    /// `(row id, folder path, relative path)` of each folder's files.
    pub materials: Vec<(String, String, String)>,
    /// The file names of kept dictations.
    pub dictations: Vec<String>,
}

/// The library's own ids: its workspace, and the person whose library it is.
/// They are the same one unless the library was tied to an account.
pub(crate) async fn own_ids(conn: &mut SqliteConnection, schema: &str) -> Result<OwnIds> {
    let workspace: Option<String> = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT json_extract(value_json, '$.workspace_id') FROM {schema}.app_settings
         WHERE id = 'cloudsync_workspace_binding' AND json_valid(value_json)"
    )))
    .fetch_optional(&mut *conn)
    .await?
    .flatten();
    let workspace = workspace.unwrap_or_default();
    let account: Option<String> = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT library_workspace_id FROM {schema}.local_library_connections WHERE active = 1"
    )))
    .fetch_optional(&mut *conn)
    .await
    // A table an older database lacks.
    .unwrap_or_default();
    Ok(OwnIds {
        person: account
            .filter(|id| !id.is_empty())
            .unwrap_or_else(|| workspace.clone()),
        workspace,
    })
}

pub(crate) struct OwnIds {
    pub workspace: String,
    pub person: String,
}

pub(crate) async fn columns(
    conn: &mut SqliteConnection,
    schema: &str,
    table: &str,
) -> Result<Vec<Column>> {
    let rows = sqlx::query(AssertSqlSafe(format!(
        "PRAGMA {schema}.table_info({})",
        quote(table)
    )))
    .fetch_all(conn)
    .await?;
    rows.iter()
        .map(|row| {
            Ok(Column {
                name: row.try_get("name")?,
                key: row.try_get::<i64, _>("pk")? > 0,
            })
        })
        .collect::<std::result::Result<_, sqlx::Error>>()
        .map_err(Error::from)
}

pub(crate) struct Column {
    pub name: String,
    pub key: bool,
}

pub(crate) async fn take(
    database: &Path,
    out: &Path,
    include_sensitive: bool,
    include_dictations: bool,
) -> Result<Snapshot> {
    let mut conn = SqliteConnectOptions::new()
        .filename(out)
        .create_if_missing(true)
        .busy_timeout(std::time::Duration::from_secs(30))
        .connect()
        .await?;
    sqlx::query("ATTACH DATABASE ? AS live")
        .bind(database.to_string_lossy().into_owned())
        .execute(&mut conn)
        .await?;
    let mut tx = conn.begin().await?;
    let snapshot = copy(&mut tx, include_sensitive, include_dictations).await?;
    tx.commit().await?;
    sqlx::query("DETACH DATABASE live")
        .execute(&mut conn)
        .await?;
    conn.close().await?;
    Ok(snapshot)
}

async fn copy(
    conn: &mut SqliteConnection,
    include_sensitive: bool,
    include_dictations: bool,
) -> Result<Snapshot> {
    let live: Vec<String> =
        sqlx::query_scalar("SELECT name FROM live.sqlite_master WHERE type = 'table'")
            .fetch_all(&mut *conn)
            .await?;
    let has = |table: &str| live.iter().any(|name| name == table);
    if !has("sessions") || !has("app_settings") {
        return Err(Error::damaged("the app's database has no notes table"));
    }

    for table in NOTE_TABLES.iter().filter(|table| has(table.name)) {
        let columns = columns(conn, "live", table.name).await?;
        let mut filters = live_rows(&columns);
        match table.owner {
            Owner::Note("id") => {
                if !include_sensitive && columns.iter().any(|column| column.name == "sensitive") {
                    filters.push("sensitive = 0".into());
                }
            }
            Owner::Note(column) => filters.push(format!(
                "({} IN (SELECT id FROM main.sessions){})",
                quote(column),
                // Tasks can stand on their own.
                if table.name == "action_items" {
                    " OR session_id = ''"
                } else {
                    ""
                }
            )),
            Owner::Transcript(column) => filters.push(format!(
                "{} IN (SELECT id FROM main.transcripts)",
                quote(column)
            )),
        }
        copy_table(conn, table.name, &columns, &filters).await?;
        let owner = match table.owner {
            Owner::Note(column) | Owner::Transcript(column) => column,
        };
        index(conn, table.name, owner).await?;
        for key in columns.iter().filter(|column| column.key) {
            index(conn, table.name, &key.name).await?;
        }
    }
    for table in LIBRARY_TABLES.iter().filter(|table| has(table)) {
        let columns = columns(conn, "live", table).await?;
        if matches!(*table, "app_settings" | "synced_preferences") {
            copy_settings(conn, table).await?;
            continue;
        }
        let mut filters = live_rows(&columns);
        if *table == "dictation_history" && !include_dictations {
            filters.push("0".into());
        }
        if *table == "chat_messages" {
            filters.push("chat_group_id IN (SELECT id FROM main.chat_groups)".into());
        }
        copy_table(conn, table, &columns, &filters).await?;
        for key in columns.iter().filter(|column| column.key) {
            index(conn, table, &key.name).await?;
        }
    }

    let count = async |conn: &mut SqliteConnection, sql: &str| -> Result<u32> {
        // A table an older database lacks counts as empty.
        match sqlx::query_scalar::<_, i64>(AssertSqlSafe(sql.to_owned()))
            .fetch_one(conn)
            .await
        {
            Ok(count) => Ok(u32::try_from(count).unwrap_or(u32::MAX)),
            Err(error) if error.to_string().contains("no such table") => Ok(0),
            Err(error) => Err(error.into()),
        }
    };
    let counts = Counts {
        notes: count(conn, "SELECT count(*) FROM main.sessions").await?,
        transcripts: count(conn, "SELECT count(*) FROM main.transcripts").await?,
        folders: count(conn, "SELECT count(*) FROM main.folders").await?,
        contacts: count(
            conn,
            "SELECT (SELECT count(*) FROM main.humans WHERE name <> '' OR email <> '')
                  + (SELECT count(*) FROM main.organizations)",
        )
        .await?,
        tags: count(conn, "SELECT count(*) FROM main.tags").await?,
        tasks: count(conn, "SELECT count(*) FROM main.action_items").await?,
        templates: count(conn, "SELECT count(*) FROM main.templates").await?,
        note_types: count(conn, "SELECT count(*) FROM main.note_types").await?,
        chats: count(conn, "SELECT count(*) FROM main.chat_groups").await?,
        daily_notes: count(conn, "SELECT count(*) FROM main.daily_notes").await?,
        dictations: count(conn, "SELECT count(*) FROM main.dictation_history").await?,
        settings: count(
            conn,
            "SELECT count(*) FROM (SELECT id FROM main.app_settings
             UNION SELECT id FROM main.synced_preferences)",
        )
        .await?,
        ..Counts::default()
    };

    let mut left_out = Vec::new();
    let sensitive = if include_sensitive {
        0
    } else {
        count(
            conn,
            "SELECT count(*) FROM live.sessions WHERE deleted_at IS NULL AND sensitive <> 0",
        )
        .await?
    };
    let trashed = count(
        conn,
        "SELECT count(*) FROM live.sessions WHERE deleted_at IS NOT NULL AND trashed_at = deleted_at",
    )
    .await?;
    let unknown = live
        .iter()
        .filter(|table| !is_known(table) && !crate::tables::is_left_out(table))
        .count();
    for (what, count) in [
        ("sensitiveNotes", sensitive),
        ("trashedNotes", trashed),
        ("unknownTables", u32::try_from(unknown).unwrap_or(u32::MAX)),
    ] {
        if count > 0 {
            left_out.push(LeftOut {
                what: what.into(),
                count,
            });
        }
    }

    let own = own_ids(conn, "live").await?;
    let mut own_ids = vec![own.workspace, own.person];
    own_ids.retain(|id| !id.is_empty());
    own_ids.dedup();

    Ok(Snapshot {
        created_at: sqlx::query_scalar("SELECT strftime('%Y-%m-%dT%H:%M:%fZ', 'now')")
            .fetch_one(&mut *conn)
            .await?,
        counts,
        left_out,
        own_ids,
        notes: sqlx::query_scalar("SELECT id FROM main.sessions ORDER BY created_at, id")
            .fetch_all(&mut *conn)
            .await?,
        materials: if has("folder_attachments") {
            sqlx::query_as(
                "SELECT id, folder_path, relative_path FROM main.folder_attachments ORDER BY id",
            )
            .fetch_all(&mut *conn)
            .await?
        } else {
            Vec::new()
        },
        dictations: if has("dictation_history") {
            sqlx::query_scalar(
                "SELECT audio_path FROM main.dictation_history
                 WHERE audio_path IS NOT NULL AND audio_path <> '' ORDER BY created_at, id",
            )
            .fetch_all(&mut *conn)
            .await?
        } else {
            Vec::new()
        },
    })
}

/// What was deleted, or is in the Trash, stays out.
fn live_rows(columns: &[Column]) -> Vec<String> {
    columns
        .iter()
        .filter(|column| column.name == "deleted_at")
        .map(|_| "deleted_at IS NULL".to_owned())
        .collect()
}

async fn copy_table(
    conn: &mut SqliteConnection,
    table: &str,
    columns: &[Column],
    filters: &[String],
) -> Result<()> {
    let names: Vec<String> = columns
        .iter()
        .filter(|column| !LEFT_OUT_COLUMNS.contains(&column.name.as_str()))
        .map(|column| quote(&column.name))
        .collect();
    let filters = if filters.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", filters.join(" AND "))
    };
    let table = quote(table);
    sqlx::query(AssertSqlSafe(format!(
        "CREATE TABLE main.{table} AS SELECT {} FROM live.{table}{filters}",
        names.join(", ")
    )))
    .execute(conn)
    .await?;
    Ok(())
}

async fn index(conn: &mut SqliteConnection, table: &str, column: &str) -> Result<()> {
    sqlx::query(AssertSqlSafe(format!(
        "CREATE INDEX IF NOT EXISTS main.{} ON {}({})",
        quote(&format!("{table}_{column}")),
        quote(table),
        quote(column)
    )))
    .execute(conn)
    .await?;
    Ok(())
}

async fn copy_settings(conn: &mut SqliteConnection, table: &str) -> Result<()> {
    sqlx::query(AssertSqlSafe(format!(
        "CREATE TABLE main.{table} (id TEXT PRIMARY KEY NOT NULL, value_json TEXT NOT NULL)"
    )))
    .execute(&mut *conn)
    .await?;
    let rows: Vec<(String, String)> = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT id, value_json FROM live.{table} ORDER BY id"
    )))
    .fetch_all(&mut *conn)
    .await?;
    for (id, value) in rows {
        if let Some(value) = settings::sanitize(&id, &value) {
            sqlx::query(AssertSqlSafe(format!(
                "INSERT INTO main.{table} (id, value_json) VALUES (?, ?)"
            )))
            .bind(id)
            .bind(value)
            .execute(&mut *conn)
            .await?;
        }
    }
    Ok(())
}
