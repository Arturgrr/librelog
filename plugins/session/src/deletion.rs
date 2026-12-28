use serde::{Deserialize, Serialize};
use specta::Type;
use sqlx::SqlitePool;

const SESSION_CHILD_TABLES: &[&str] = &[
    "session_documents",
    "transcripts",
    "session_participants",
    "session_tags",
    "action_items",
    "session_attachments",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct TombstoneSessionRequest {
    pub session_id: String,
    pub tombstone: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct DeletedSessionRow {
    pub id: String,
    pub title: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum RestoreDeletedSessionOutcome {
    Restored,
    Alive,
    NotDeleted,
}

async fn run_tombstone_statements(
    conn: &mut sqlx::SqliteConnection,
    session_id: &str,
    tombstone: &str,
    restore: bool,
) -> Result<u64, String> {
    for table in SESSION_CHILD_TABLES {
        anlg_db_app::update_session_child_tombstone(conn, table, session_id, tombstone, restore)
            .await
            .map_err(|error| error.to_string())?;
    }
    anlg_db_app::keep_session_tags_filed(conn, session_id)
        .await
        .map_err(|error| error.to_string())?;
    anlg_db_app::update_entity_mentions_tombstone(conn, session_id, tombstone, restore)
        .await
        .map_err(|error| error.to_string())?;
    anlg_db_app::update_sessions_tombstone(conn, session_id, tombstone, restore)
        .await
        .map_err(|error| error.to_string())
}

pub async fn soft_delete_session(
    pool: &SqlitePool,
    request: TombstoneSessionRequest,
) -> Result<Option<DeletedSessionRow>, String> {
    let mut transaction = pool
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(|error| error.to_string())?;

    let Some(session) = anlg_db_app::load_session_delete_row(&mut transaction, &request.session_id)
        .await
        .map_err(|error| error.to_string())?
    else {
        transaction
            .rollback()
            .await
            .map_err(|error| error.to_string())?;
        return Ok(None);
    };

    let tombstoned = run_tombstone_statements(
        &mut transaction,
        &request.session_id,
        &request.tombstone,
        false,
    )
    .await?;

    transaction
        .commit()
        .await
        .map_err(|error| error.to_string())?;

    if tombstoned != 1 {
        return Ok(None);
    }

    Ok(Some(DeletedSessionRow {
        id: session.id,
        title: session.title,
    }))
}

pub async fn restore_deleted_session(
    pool: &SqlitePool,
    request: TombstoneSessionRequest,
) -> Result<RestoreDeletedSessionOutcome, String> {
    let mut transaction = pool
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(|error| error.to_string())?;

    let restored = run_tombstone_statements(
        &mut transaction,
        &request.session_id,
        &request.tombstone,
        true,
    )
    .await?;
    let outcome = if restored == 1 {
        RestoreDeletedSessionOutcome::Restored
    } else if anlg_db_app::session_is_alive(&mut transaction, &request.session_id)
        .await
        .map_err(|error| error.to_string())?
    {
        RestoreDeletedSessionOutcome::Alive
    } else {
        RestoreDeletedSessionOutcome::NotDeleted
    };

    transaction
        .commit()
        .await
        .map_err(|error| error.to_string())?;

    Ok(outcome)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct TrashedSessionRequest {
    pub session_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct TrashedSession {
    pub id: String,
    pub title: String,
    pub created_at: String,
    pub started_at: String,
    pub deleted_at: String,
}

pub async fn list_trashed_sessions(pool: &SqlitePool) -> Result<Vec<TrashedSession>, String> {
    let rows = anlg_db_app::list_trashed_sessions(pool)
        .await
        .map_err(|error| error.to_string())?;
    Ok(rows
        .into_iter()
        .map(|row| TrashedSession {
            id: row.id,
            title: row.title,
            created_at: row.created_at,
            started_at: row.started_at,
            deleted_at: row.deleted_at,
        })
        .collect())
}

pub async fn list_expired_trashed_sessions(pool: &SqlitePool) -> Result<Vec<String>, String> {
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    anlg_db_app::list_expired_trashed_session_ids(pool, &now)
        .await
        .map_err(|error| error.to_string())
}

/// Brings a session back from the Trash; false when it is not there.
pub async fn restore_trashed_session(
    pool: &SqlitePool,
    request: TrashedSessionRequest,
) -> Result<bool, String> {
    let mut connection = pool.acquire().await.map_err(|error| error.to_string())?;
    let tombstone = anlg_db_app::trashed_session_tombstone(&mut connection, &request.session_id)
        .await
        .map_err(|error| error.to_string())?;
    drop(connection);
    let Some(tombstone) = tombstone else {
        return Ok(false);
    };
    let outcome = restore_deleted_session(
        pool,
        TombstoneSessionRequest {
            session_id: request.session_id,
            tombstone,
        },
    )
    .await?;
    Ok(outcome == RestoreDeletedSessionOutcome::Restored)
}

/// Deletes a session in the Trash for good. The caller removes its files
/// first, so a failure here leaves it in the Trash to retry.
pub async fn purge_trashed_session(
    pool: &SqlitePool,
    request: TrashedSessionRequest,
) -> Result<bool, String> {
    let mut transaction = pool
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(|error| error.to_string())?;
    let purged = anlg_db_app::purge_trashed_session(&mut transaction, &request.session_id)
        .await
        .map_err(|error| error.to_string())?;
    transaction
        .commit()
        .await
        .map_err(|error| error.to_string())?;
    Ok(purged)
}
