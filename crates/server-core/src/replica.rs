//! A readable copy of each plain space, in the app's own SQLite schema.
//!
//! The server applies a space's changes to it with the same code the app
//! uses, so the MCP tools, word search and search by meaning run here exactly
//! as they run on a notebook. Encrypted spaces have no copy: the server
//! cannot read them. The copy is a cache, rebuilt from the change log.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use anlg_server_protocol::SyncChange;
use sqlx::Row;
use tokio::sync::Mutex;

use crate::{AppState, Error, Result};

const CURSOR_ID: &str = "librelog_server_cursor";

pub struct Replica {
    pub db: anlg_db_core::Db,
    lock: Mutex<()>,
}

impl Replica {
    pub fn pool(&self) -> &sqlx::SqlitePool {
        self.db.pool()
    }
}

pub struct Replicas {
    dir: PathBuf,
    open: Mutex<HashMap<String, Arc<Replica>>>,
}

impl Replicas {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            open: Mutex::default(),
        }
    }

    fn path(&self, space_id: &str) -> Result<PathBuf> {
        let id = uuid::Uuid::parse_str(space_id).map_err(|_| Error::not_found("space"))?;
        Ok(self.dir.join(format!("{id}.db")))
    }

    pub async fn get(&self, space_id: &str) -> Result<Arc<Replica>> {
        let mut open = self.open.lock().await;
        if let Some(replica) = open.get(space_id) {
            return Ok(replica.clone());
        }
        let path = self.path(space_id)?;
        tokio::fs::create_dir_all(&self.dir).await?;
        let db = anlg_db_core::Db::connect_local_plain(&path)
            .await
            .map_err(Error::internal)?;
        anlg_db_app::prepare_schema(&db)
            .await
            .map_err(Error::internal)?;
        // The server indexes every plain space it holds.
        sqlx::query(
            "INSERT INTO app_settings (id, value_json) VALUES ('semantic_search', 'true')
             ON CONFLICT (id) DO UPDATE SET value_json = 'true'",
        )
        .execute(db.pool())
        .await?;
        let replica = Arc::new(Replica {
            db,
            lock: Mutex::new(()),
        });
        open.insert(space_id.to_string(), replica.clone());
        Ok(replica)
    }

    pub async fn remove(&self, space_id: &str) -> Result<()> {
        let path = self.path(space_id)?;
        if let Some(replica) = self.open.lock().await.remove(space_id) {
            replica.db.pool().close().await;
        }
        for suffix in ["", "-wal", "-shm"] {
            let _ = tokio::fs::remove_file(format!("{}{suffix}", path.display())).await;
        }
        Ok(())
    }

    /// Applies what the space gained since the copy last caught up.
    pub async fn catch_up(&self, state: &AppState, space_id: &str) -> Result<usize> {
        let encrypted: Option<i64> =
            sqlx::query_scalar("SELECT encrypted FROM spaces WHERE id = $1 AND deleted_at IS NULL")
                .bind(space_id)
                .fetch_optional(state.db.pool())
                .await?;
        match encrypted {
            Some(0) => {}
            _ => return Ok(0),
        }
        let replica = self.get(space_id).await?;
        let _guard = replica.lock.lock().await;
        let mut cursor: i64 =
            sqlx::query_scalar("SELECT CAST(value_json AS INTEGER) FROM app_settings WHERE id = ?")
                .bind(CURSOR_ID)
                .fetch_optional(replica.pool())
                .await?
                .unwrap_or(0);
        let mut applied = 0;
        loop {
            let (changes, _) =
                crate::routes::sync::latest_changes(state, space_id, cursor, 500).await?;
            if changes.is_empty() {
                break;
            }
            let rows: Vec<anlg_server_sync::IncomingRow> = changes
                .iter()
                .filter_map(|c| {
                    anlg_server_sync::open_change(&c.change, space_id, None)
                        .map_err(|error| tracing::warn!(%error, record = c.change.record_id, "skipping a change"))
                        .ok()
                })
                .collect();
            let report =
                anlg_server_sync::apply(replica.pool(), &rows, anlg_server_sync::Waiting::Keep)
                    .await
                    .map_err(Error::internal)?;
            for (table, row, error) in &report.failed {
                tracing::warn!(table, row, error, "the space copy refused a row");
            }
            applied += report.applied;
            cursor = changes.last().map(|c| c.seq).unwrap_or(cursor);
            sqlx::query(
                "INSERT INTO app_settings (id, value_json) VALUES (?, ?)
                 ON CONFLICT (id) DO UPDATE SET value_json = excluded.value_json",
            )
            .bind(CURSOR_ID)
            .bind(cursor.to_string())
            .execute(replica.pool())
            .await?;
        }
        Ok(applied)
    }
}

/// A record an agent's write changed, and the version it had before, so the
/// write can be undone.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Written {
    pub record_id: String,
    pub table: String,
    pub row_id: String,
    pub previous_seq: Option<i64>,
}

impl Replicas {
    /// Runs a write on the space's copy, as the app would, then appends the
    /// rows it changed to the space's log so every device pulls them.
    pub async fn write<T>(
        &self,
        state: &AppState,
        space_id: &str,
        write: impl AsyncFnOnce(&sqlx::SqlitePool) -> anlg_agent_access::Result<T>,
    ) -> Result<std::result::Result<(T, Vec<Written>), anlg_agent_access::Error>> {
        self.catch_up(state, space_id).await?;
        let replica = self.get(space_id).await?;
        let _guard = replica.lock.lock().await;
        let value = match write(replica.pool()).await {
            Ok(value) => value,
            Err(error) => return Ok(Err(error)),
        };
        let rows = anlg_server_sync::pending(replica.pool(), 1000)
            .await
            .map_err(Error::internal)?;
        let now = crate::util::now_ms();
        let mut written = Vec::with_capacity(rows.len());
        let mut changes = Vec::with_capacity(rows.len());
        for row in &rows {
            let record_id = anlg_server_sync::plain_record_id(&row.table, &row.row_id);
            let previous_seq: Option<i64> = sqlx::query_scalar(
                "SELECT seq FROM records WHERE space_id = $1 AND record_id = $2 AND deleted = 0",
            )
            .bind(space_id)
            .bind(&record_id)
            .fetch_optional(state.db.pool())
            .await?;
            written.push(Written {
                record_id,
                table: row.table.clone(),
                row_id: row.row_id.clone(),
                previous_seq,
            });
            changes.push(anlg_server_sync::to_plain_change(row, now));
        }
        if !changes.is_empty() {
            crate::routes::sync::append(state, space_id, None, changes).await?;
        }
        anlg_server_sync::acknowledge(replica.pool(), &rows)
            .await
            .map_err(Error::internal)?;
        Ok(Ok((value, written)))
    }
}

/// The plain spaces a user can read, first the ones they own.
pub async fn readable_spaces(state: &AppState, user_id: &str) -> Result<Vec<(String, String)>> {
    let rows = sqlx::query(
        "SELECT s.id, s.name FROM spaces s JOIN space_members m ON m.space_id = s.id
         WHERE m.user_id = $1 AND s.deleted_at IS NULL AND s.encrypted = 0
         ORDER BY CASE WHEN s.owner_user_id = $1 THEN 0 ELSE 1 END, s.created_at",
    )
    .bind(user_id)
    .fetch_all(state.db.pool())
    .await?;
    Ok(rows.iter().map(|r| (r.get("id"), r.get("name"))).collect())
}

pub fn is_plain(change: &SyncChange) -> bool {
    change.table.is_some() && change.row_id.is_some()
}
