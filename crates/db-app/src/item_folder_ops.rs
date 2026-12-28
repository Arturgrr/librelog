//! Folders of what isn't a note: tasks, captures, dictations and the note
//! templates used by default for a folder. Paths follow the folder through
//! renames and deletions, as `session_extra_folders` do.

use sqlx::SqliteConnection;

use crate::folder_catalog_ops::{is_under, moved_path, under_path_sql};

/// Files an item in `folder_path`, unless it is already there or in a
/// subfolder of it. A template always gets the folder, since there it stands
/// for everything under it.
pub async fn file_item_in_folder(
    conn: &mut SqliteConnection,
    item_type: &str,
    item_id: &str,
    folder_path: &str,
) -> Result<(), sqlx::Error> {
    let current: Vec<String> = sqlx::query_scalar(
        "SELECT folder_path FROM item_folders WHERE item_type = ? AND item_id = ?",
    )
    .bind(item_type)
    .bind(item_id)
    .fetch_all(&mut *conn)
    .await?;
    if item_type != "template" && current.iter().any(|path| is_under(path, folder_path)) {
        return Ok(());
    }
    sqlx::query(
        "INSERT OR IGNORE INTO item_folders (item_type, item_id, folder_path) VALUES (?, ?, ?)",
    )
    .bind(item_type)
    .bind(item_id)
    .bind(folder_path)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

pub async fn rewrite_item_folder_paths(
    conn: &mut SqliteConnection,
    old_path: &str,
    new_path: &str,
) -> Result<(), sqlx::Error> {
    let rows: Vec<(String, String, String, String)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT item_type, item_id, folder_path, created_at FROM item_folders WHERE {}",
        under_path_sql("folder_path")
    )))
    .bind(old_path)
    .fetch_all(&mut *conn)
    .await?;
    remove_item_folders_under(conn, old_path).await?;
    for (item_type, item_id, folder_path, created_at) in rows {
        sqlx::query(
            "INSERT OR IGNORE INTO item_folders (item_type, item_id, folder_path, created_at)
             VALUES (?, ?, ?, ?)",
        )
        .bind(item_type)
        .bind(item_id)
        .bind(moved_path(&folder_path, old_path, new_path))
        .bind(created_at)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

pub async fn remove_item_folders_under(
    conn: &mut SqliteConnection,
    path: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "DELETE FROM item_folders WHERE {}",
        under_path_sql("folder_path")
    )))
    .bind(path)
    .execute(&mut *conn)
    .await?;
    Ok(())
}
