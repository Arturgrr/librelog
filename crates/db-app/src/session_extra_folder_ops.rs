//! Extra folders a meeting is filed in, besides its main `folder_path`.
//! Paths follow the main folder through renames and deletions, so a folder
//! shows the same meetings whichever way they got there.

use sqlx::{SqliteConnection, SqlitePool};

/// The path under `old_path` rewritten to sit under `new_path`, as SQL.
const REWRITTEN_PATH_SQL: &str = "CASE
    WHEN folder_path = ?1 THEN ?2
    ELSE ?2 || substr(folder_path, length(?1) + 1)
  END";
const UNDER_PATH_SQL: &str =
    "(folder_path = ?1 OR substr(folder_path, 1, length(?1) + 1) IN (?1 || '/', ?1 || '\\'))";

pub async fn add_session_extra_folder(
    conn: &mut SqliteConnection,
    session_id: &str,
    folder_path: &str,
) -> Result<u64, sqlx::Error> {
    let result = sqlx::query(
        "INSERT OR IGNORE INTO session_extra_folders (session_id, folder_path)
        SELECT id, ?2 FROM sessions
        WHERE id = ?1 AND deleted_at IS NULL AND folder_path <> ?2",
    )
    .bind(session_id)
    .bind(folder_path)
    .execute(&mut *conn)
    .await?;
    Ok(result.rows_affected())
}

/// Moves extra folders under `old_path` to `new_path`, as a folder rename
/// does with main folders. A meeting already filed under the new path keeps
/// one row for it.
pub async fn rewrite_session_extra_folder_paths(
    conn: &mut SqliteConnection,
    old_path: &str,
    new_path: &str,
) -> Result<u64, sqlx::Error> {
    let moved = sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT OR IGNORE INTO session_extra_folders (session_id, folder_path, created_at)
        SELECT session_id, {REWRITTEN_PATH_SQL}, created_at
        FROM session_extra_folders
        WHERE {UNDER_PATH_SQL}"
    )))
    .bind(old_path)
    .bind(new_path)
    .execute(&mut *conn)
    .await?;
    remove_session_extra_folders_under(conn, old_path).await?;
    // A meeting whose main folder was renamed too doesn't also need it extra.
    sqlx::query(
        "DELETE FROM session_extra_folders
        WHERE EXISTS (
          SELECT 1 FROM sessions
          WHERE sessions.id = session_extra_folders.session_id
            AND sessions.folder_path = session_extra_folders.folder_path
        )",
    )
    .execute(&mut *conn)
    .await?;
    Ok(moved.rows_affected())
}

/// Takes meetings out of a deleted folder and its subfolders. Their main
/// folder and other extra folders stay.
pub async fn remove_session_extra_folders_under(
    conn: &mut SqliteConnection,
    path: &str,
) -> Result<u64, sqlx::Error> {
    let result = sqlx::query(sqlx::AssertSqlSafe(format!(
        "DELETE FROM session_extra_folders WHERE {UNDER_PATH_SQL}"
    )))
    .bind(path)
    .execute(&mut *conn)
    .await?;
    Ok(result.rows_affected())
}

/// Whether the database has the table: the CLI reads databases without
/// migrating them, so one last opened by an older build may lack it.
pub(crate) async fn has_session_extra_folders(pool: &SqlitePool) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'session_extra_folders')",
    )
    .fetch_one(pool)
    .await
}

#[cfg(test)]
mod tests {
    use anlg_db_core::Db;

    use super::*;

    async fn list_session_extra_folders(
        conn: &mut SqliteConnection,
        session_id: &str,
    ) -> Vec<String> {
        sqlx::query_scalar(
            "SELECT folder_path FROM session_extra_folders WHERE session_id = ? ORDER BY folder_path",
        )
        .bind(session_id)
        .fetch_all(conn)
        .await
        .unwrap()
    }

    async fn test_db() -> Db {
        let db = Db::connect_memory_plain().await.unwrap();
        crate::prepare_schema(&db).await.unwrap();
        sqlx::query(
            "INSERT INTO sessions (id, title, folder_path) VALUES
             ('a', 'A', 'Clients/ACME'), ('b', 'B', 'Projects')",
        )
        .execute(db.pool())
        .await
        .unwrap();
        db
    }

    #[tokio::test]
    async fn the_main_folder_is_never_added_again() {
        let db = test_db().await;
        let mut conn = db.pool().acquire().await.unwrap();
        assert_eq!(
            add_session_extra_folder(&mut conn, "a", "Projects/Launch")
                .await
                .unwrap(),
            1
        );
        assert_eq!(
            add_session_extra_folder(&mut conn, "a", "Projects/Launch")
                .await
                .unwrap(),
            0
        );
        assert_eq!(
            add_session_extra_folder(&mut conn, "a", "Clients/ACME")
                .await
                .unwrap(),
            0
        );
        assert_eq!(
            add_session_extra_folder(&mut conn, "missing", "Projects")
                .await
                .unwrap(),
            0
        );
        assert_eq!(
            list_session_extra_folders(&mut conn, "a").await,
            vec!["Projects/Launch"]
        );
    }

    #[tokio::test]
    async fn renames_carry_extra_folders_and_subfolders_along() {
        let db = test_db().await;
        let mut conn = db.pool().acquire().await.unwrap();
        add_session_extra_folder(&mut conn, "a", "Projects")
            .await
            .unwrap();
        add_session_extra_folder(&mut conn, "a", "Projects/Launch")
            .await
            .unwrap();
        add_session_extra_folder(&mut conn, "a", "Projects2")
            .await
            .unwrap();

        rewrite_session_extra_folder_paths(&mut conn, "Projects", "Work")
            .await
            .unwrap();

        assert_eq!(
            list_session_extra_folders(&mut conn, "a").await,
            vec!["Projects2", "Work", "Work/Launch"]
        );
    }

    #[tokio::test]
    async fn a_rename_onto_the_main_folder_leaves_one_place() {
        let db = test_db().await;
        let mut conn = db.pool().acquire().await.unwrap();
        add_session_extra_folder(&mut conn, "b", "Archive")
            .await
            .unwrap();
        sqlx::query("UPDATE sessions SET folder_path = 'Old' WHERE id = 'b'")
            .execute(&mut *conn)
            .await
            .unwrap();

        // Renaming "Archive" to "Old" makes the extra folder the main one.
        rewrite_session_extra_folder_paths(&mut conn, "Archive", "Old")
            .await
            .unwrap();

        assert!(list_session_extra_folders(&mut conn, "b").await.is_empty());
    }

    #[tokio::test]
    async fn deleting_a_folder_drops_it_and_its_subfolders_only() {
        let db = test_db().await;
        let mut conn = db.pool().acquire().await.unwrap();
        add_session_extra_folder(&mut conn, "a", "Projects")
            .await
            .unwrap();
        add_session_extra_folder(&mut conn, "a", "Projects/Launch")
            .await
            .unwrap();
        add_session_extra_folder(&mut conn, "a", "Projects Old")
            .await
            .unwrap();

        remove_session_extra_folders_under(&mut conn, "Projects")
            .await
            .unwrap();

        assert_eq!(
            list_session_extra_folders(&mut conn, "a").await,
            vec!["Projects Old"]
        );
    }
}
