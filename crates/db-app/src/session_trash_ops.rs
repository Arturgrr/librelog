use serde::Serialize;
use sqlx::{Sqlite, SqliteConnection, SqlitePool, Transaction};

use crate::{delete_session_rows, has_synced_content};

pub const TRASH_RETENTION_DAYS: u32 = 30;

// A session restored by something other than the Trash keeps a stale
// trashed_at, so membership also needs it to match the current deletion.
const IN_TRASH: &str = "deleted_at IS NOT NULL AND trashed_at = deleted_at";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
pub struct TrashedSessionRow {
    pub id: String,
    pub title: String,
    pub created_at: String,
    pub started_at: String,
    pub deleted_at: String,
}

/// Deleted sessions still in the Trash, most recently deleted first.
pub async fn list_trashed_sessions(
    pool: &SqlitePool,
) -> Result<Vec<TrashedSessionRow>, sqlx::Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT id, title, created_at, started_at, deleted_at FROM sessions
         WHERE {IN_TRASH} ORDER BY deleted_at DESC, id"
    )))
    .fetch_all(pool)
    .await
}

/// Sessions that went to the Trash more than `TRASH_RETENTION_DAYS` before
/// `now`, an ISO 8601 timestamp.
pub async fn list_expired_trashed_session_ids(
    pool: &SqlitePool,
    now: &str,
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT id FROM sessions
         WHERE {IN_TRASH}
           AND deleted_at < strftime('%Y-%m-%dT%H:%M:%fZ', ?, '-{TRASH_RETENTION_DAYS} days')
         ORDER BY deleted_at, id"
    )))
    .bind(now)
    .fetch_all(pool)
    .await
}

/// The deletion timestamp of a session in the Trash, which restoring it needs.
pub async fn trashed_session_tombstone(
    conn: &mut SqliteConnection,
    session_id: &str,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT deleted_at FROM sessions WHERE id = ? AND {IN_TRASH}"
    )))
    .bind(session_id)
    .fetch_optional(&mut *conn)
    .await
}

/// Deletes a session in the Trash for good; false when it is not in the
/// Trash. Content a share or another device owns cannot be purged locally, so
/// such a session leaves the Trash and stays deleted as before the Trash.
pub async fn purge_trashed_session(
    tx: &mut Transaction<'_, Sqlite>,
    session_id: &str,
) -> Result<bool, sqlx::Error> {
    if trashed_session_tombstone(tx, session_id).await?.is_none() {
        return Ok(false);
    }
    if has_synced_content(tx, session_id).await? {
        sqlx::query("UPDATE sessions SET trashed_at = NULL WHERE id = ?")
            .bind(session_id)
            .execute(&mut **tx)
            .await?;
    } else {
        delete_session_rows(tx, session_id).await?;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn pool_with(sessions: &[(&str, Option<&str>)]) -> SqlitePool {
        let db = anlg_db_core::Db::connect_memory_plain().await.unwrap();
        anlg_db_migrate::migrate(&db, crate::schema())
            .await
            .unwrap();
        let pool = db.pool().clone();
        for (id, trashed) in sessions {
            sqlx::query("INSERT INTO sessions (id, title) VALUES (?, ?)")
                .bind(id)
                .bind(format!("{id} title"))
                .execute(&pool)
                .await
                .unwrap();
            sqlx::query("INSERT INTO transcripts (id, session_id, words_json) VALUES (?, ?, '[]')")
                .bind(format!("{id}-transcript"))
                .bind(id)
                .execute(&pool)
                .await
                .unwrap();
            if let Some(tombstone) = trashed {
                let mut conn = pool.acquire().await.unwrap();
                crate::update_session_child_tombstone(
                    &mut conn,
                    "transcripts",
                    id,
                    tombstone,
                    false,
                )
                .await
                .unwrap();
                crate::update_sessions_tombstone(&mut conn, id, tombstone, false)
                    .await
                    .unwrap();
            }
        }
        // Deleted before the Trash existed.
        sqlx::query(
            "INSERT INTO sessions (id, title, deleted_at) VALUES ('legacy', 'Old', '2026-01-01T00:00:00.000Z')",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool
    }

    async fn session_rows(pool: &SqlitePool, id: &str) -> i64 {
        sqlx::query_scalar(
            "SELECT (SELECT COUNT(*) FROM sessions WHERE id = ?1)
                  + (SELECT COUNT(*) FROM transcripts WHERE session_id = ?1)",
        )
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn a_trashed_meeting_leaves_listings_and_is_listed_in_the_trash() {
        let pool = pool_with(&[
            ("kept", None),
            ("trashed", Some("2026-12-01T10:00:00.000Z")),
        ])
        .await;

        let listed = crate::list_sessions(
            &pool,
            crate::ListSessions {
                query: None,
                series_id: None,
                folder_path: None,
                include_sensitive: true,
                limit: 50,
                offset: 0,
            },
        )
        .await
        .unwrap();
        assert_eq!(
            listed.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
            ["kept"]
        );
        assert!(
            crate::get_session(&pool, "trashed")
                .await
                .unwrap()
                .is_none()
        );

        let trash = list_trashed_sessions(&pool).await.unwrap();
        assert_eq!(
            trash
                .iter()
                .map(|s| (s.id.as_str(), s.deleted_at.as_str()))
                .collect::<Vec<_>>(),
            [("trashed", "2026-12-01T10:00:00.000Z")]
        );
    }

    #[tokio::test]
    async fn only_meetings_trashed_more_than_30_days_ago_are_purged_with_their_rows() {
        let pool = pool_with(&[
            ("expired", Some("2026-11-08T09:00:00.000Z")),
            ("recent", Some("2026-11-10T09:00:00.000Z")),
        ])
        .await;

        let expired = list_expired_trashed_session_ids(&pool, "2026-12-09T10:00:00.000Z")
            .await
            .unwrap();
        assert_eq!(expired, ["expired"]);

        let mut tx = pool.begin().await.unwrap();
        assert!(purge_trashed_session(&mut tx, "expired").await.unwrap());
        assert!(!purge_trashed_session(&mut tx, "legacy").await.unwrap());
        tx.commit().await.unwrap();

        assert_eq!(session_rows(&pool, "expired").await, 0);
        assert_eq!(session_rows(&pool, "recent").await, 2);
        assert_eq!(session_rows(&pool, "legacy").await, 1);
    }
}
