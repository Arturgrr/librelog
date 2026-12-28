use std::collections::BTreeSet;

use sqlx::SqliteConnection;

#[allow(clippy::too_many_arguments)]
pub async fn update_folder_attachment(
    conn: &mut SqliteConnection,
    filename: &str,
    content_type: &str,
    size_bytes: i64,
    sha256: &str,
    source_id: &str,
    folder_path: &str,
    relative_path: &str,
) -> Result<u64, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE folder_attachments
        SET
          filename = ?,
          content_type = ?,
          size_bytes = ?,
          sha256 = ?,
          source_type = 'folder_material',
          source_id = ?,
          updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now'),
          deleted_at = NULL
        WHERE id = (
          SELECT id
          FROM folder_attachments
          WHERE folder_path = ?
            AND relative_path = ?
          ORDER BY deleted_at IS NULL DESC,
            updated_at DESC,
            id
          LIMIT 1
        )",
    )
    .bind(filename)
    .bind(content_type)
    .bind(size_bytes)
    .bind(sha256)
    .bind(source_id)
    .bind(folder_path)
    .bind(relative_path)
    .execute(&mut *conn)
    .await?;
    Ok(result.rows_affected())
}

#[allow(clippy::too_many_arguments)]
pub async fn insert_folder_attachment(
    conn: &mut SqliteConnection,
    id: &str,
    folder_path: &str,
    filename: &str,
    relative_path: &str,
    content_type: &str,
    size_bytes: i64,
    sha256: &str,
    source_id: &str,
) -> Result<u64, sqlx::Error> {
    let result = sqlx::query(
        "INSERT INTO folder_attachments (
          id,
          workspace_id,
          folder_path,
          filename,
          relative_path,
          content_type,
          size_bytes,
          sha256,
          storage_kind,
          cloud_object_key,
          source_type,
          source_id,
          metadata_json
        )
        SELECT
          ?,
          COALESCE((
            SELECT session.workspace_id
            FROM sessions AS session
            WHERE session.deleted_at IS NULL
              AND (session.folder_path = ? OR substr(session.folder_path, 1, length(?) + 1) = ? || '/')
            ORDER BY session.updated_at DESC, session.id
            LIMIT 1
          ), ''),
          ?,
          ?,
          ?,
          ?,
          ?,
          ?,
          'local_file',
          '',
          'folder_material',
          ?,
          '{}'
        WHERE NOT EXISTS (
          SELECT 1
          FROM folder_attachments
          WHERE folder_path = ?
            AND relative_path = ?
            AND deleted_at IS NULL
        )",
    )
    .bind(id)
    .bind(folder_path)
    .bind(folder_path)
    .bind(folder_path)
    .bind(folder_path)
    .bind(filename)
    .bind(relative_path)
    .bind(content_type)
    .bind(size_bytes)
    .bind(sha256)
    .bind(source_id)
    .bind(folder_path)
    .bind(relative_path)
    .execute(&mut *conn)
    .await?;
    Ok(result.rows_affected())
}

pub async fn tombstone_folder_attachment(
    conn: &mut SqliteConnection,
    folder_path: &str,
    relative_path: &str,
) -> Result<u64, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE folder_attachments
        SET
          updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now'),
          deleted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
        WHERE folder_path = ?
          AND relative_path = ?
          AND deleted_at IS NULL",
    )
    .bind(folder_path)
    .bind(relative_path)
    .execute(&mut *conn)
    .await?;
    Ok(result.rows_affected())
}

pub async fn revive_folder(conn: &mut SqliteConnection, path: &str) -> Result<u64, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE folders
        SET
          updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now'),
          deleted_at = NULL
        WHERE id = (
          SELECT id
          FROM folders
          WHERE path = ?
          ORDER BY deleted_at IS NULL DESC,
            updated_at DESC,
            id
          LIMIT 1
        )",
    )
    .bind(path)
    .execute(&mut *conn)
    .await?;
    Ok(result.rows_affected())
}

/// The folder and the ones above it, listed even while nothing is in them.
pub async fn ensure_folder(conn: &mut SqliteConnection, path: &str) -> Result<(), sqlx::Error> {
    for end in path
        .match_indices('/')
        .map(|(end, _)| end)
        .chain([path.len()])
    {
        revive_folder(conn, &path[..end]).await?;
        insert_folder_if_missing(conn, &uuid::Uuid::new_v4().to_string(), &path[..end]).await?;
    }
    Ok(())
}

pub async fn insert_folder_if_missing(
    conn: &mut SqliteConnection,
    id: &str,
    path: &str,
) -> Result<u64, sqlx::Error> {
    let result = sqlx::query(
        "INSERT INTO folders (
          id,
          workspace_id,
          path
        )
        SELECT
          ?,
          COALESCE((
            SELECT session.workspace_id
            FROM sessions AS session
            WHERE session.deleted_at IS NULL
              AND (session.folder_path = ? OR substr(session.folder_path, 1, length(?) + 1) = ? || '/')
            ORDER BY session.updated_at DESC, session.id
            LIMIT 1
          ), ''),
          ?
        WHERE NOT EXISTS (
          SELECT 1
          FROM folders
          WHERE path = ?
            AND deleted_at IS NULL
        )",
    )
    .bind(id)
    .bind(path)
    .bind(path)
    .bind(path)
    .bind(path)
    .bind(path)
    .execute(&mut *conn)
    .await?;
    Ok(result.rows_affected())
}

const DEFAULT_ICON: &str = r##"{"type":"icon","value":"folder","color":"#9ca3af"}"##;

/// Folders with a row, notes, tasks or files, and every folder above them.
pub async fn known_folder_paths(
    conn: &mut SqliteConnection,
) -> Result<BTreeSet<String>, sqlx::Error> {
    let stored: Vec<String> = sqlx::query_scalar(
        "SELECT path FROM folders WHERE deleted_at IS NULL
         UNION SELECT folder_path FROM sessions WHERE deleted_at IS NULL
         UNION SELECT folder_path FROM folder_attachments WHERE deleted_at IS NULL
         UNION SELECT folder_path FROM session_extra_folders
         UNION SELECT folder_path FROM item_folders",
    )
    .fetch_all(&mut *conn)
    .await?;
    let mut paths = BTreeSet::new();
    for path in stored {
        let path = path.replace('\\', "/");
        for (end, _) in path.match_indices('/') {
            paths.insert(path[..end].to_owned());
        }
        paths.insert(path);
    }
    paths.remove("");
    Ok(paths)
}

/// `path` as the folders that exist write it. Most disks hold two folders
/// whose names only differ in case in one directory, so there is only one.
pub async fn folder_as_written(
    conn: &mut SqliteConnection,
    path: &str,
) -> Result<String, sqlx::Error> {
    let known = known_folder_paths(conn).await?;
    let mut written = String::new();
    for part in path.split('/') {
        let next = if written.is_empty() {
            part.to_owned()
        } else {
            format!("{written}/{part}")
        };
        written = if known.contains(&next) {
            next
        } else {
            let lower = next.to_lowercase();
            known
                .iter()
                .find(|folder| folder.to_lowercase() == lower)
                .cloned()
                .unwrap_or(next)
        };
    }
    Ok(written)
}

/// The catalog rows of `old_path` and its subfolders, moved to `new_path`. One
/// that is already there keeps its own settings and gets what it lacks.
async fn move_folder_rows(
    conn: &mut SqliteConnection,
    old_path: &str,
    new_path: &str,
) -> Result<(), sqlx::Error> {
    let rows: Vec<(String, String)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT id, path FROM folders
         WHERE deleted_at IS NULL AND {} ORDER BY path, id",
        under_path_sql("path")
    )))
    .bind(old_path)
    .fetch_all(&mut *conn)
    .await?;
    for (id, path) in rows {
        let moved = moved_path(&path, old_path, new_path);
        let joined = sqlx::query(
            "UPDATE folders SET
               instructions = CASE
                 WHEN source.instructions = '' OR source.instructions = folders.instructions
                   THEN folders.instructions
                 WHEN folders.instructions = '' THEN source.instructions
                 ELSE folders.instructions || char(10) || char(10) || source.instructions END,
               icon_json = CASE WHEN folders.icon_json = ?3
                 THEN source.icon_json ELSE folders.icon_json END,
               default_template_id = CASE WHEN folders.default_template_id = ''
                 THEN source.default_template_id ELSE folders.default_template_id END,
               default_folders_json = (
                 SELECT json_group_array(value) FROM (
                   SELECT value FROM json_each(folders.default_folders_json)
                   UNION SELECT value FROM json_each(source.default_folders_json))),
               updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             FROM (SELECT * FROM folders WHERE id = ?1) AS source
             WHERE folders.path = ?2 AND folders.deleted_at IS NULL AND folders.id <> ?1",
        )
        .bind(&id)
        .bind(&moved)
        .bind(DEFAULT_ICON)
        .execute(&mut *conn)
        .await?
        .rows_affected();
        sqlx::query(
            "UPDATE folders SET
               path = CASE WHEN ?3 THEN path ELSE ?2 END,
               deleted_at = CASE WHEN ?3 THEN strftime('%Y-%m-%dT%H:%M:%fZ', 'now') END,
               updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE id = ?1",
        )
        .bind(&id)
        .bind(&moved)
        .bind(joined > 0)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Turns `old_path` and its subfolders into `new_path` on everything that is
/// in them. When `new_path` exists the two become one.
pub async fn move_folder(
    conn: &mut SqliteConnection,
    old_path: &str,
    new_path: &str,
) -> Result<(), sqlx::Error> {
    move_folder_rows(conn, old_path, new_path).await?;
    rewrite_folder_attachment_paths(conn, old_path, new_path).await?;
    rewrite_session_folder_paths(conn, old_path, new_path).await?;
    crate::rewrite_session_extra_folder_paths(conn, old_path, new_path).await?;
    crate::rewrite_item_folder_paths(conn, old_path, new_path).await?;
    change_folder_lists(conn, "folders", "default_folders_json", None, |path| {
        Some(moved_path(path, old_path, new_path))
    })
    .await?;
    // Not its tags: they name what the notes were tagged, for older builds too.
    for key in ["folders", "whole_folders"] {
        change_folder_lists(conn, "agent_connections", "scope_json", Some(key), |path| {
            Some(moved_path(path, old_path, new_path))
        })
        .await?;
    }
    crate::move_tag_folders(conn, old_path, new_path).await
}

/// Removes the folder and its subfolders. Their notes and tasks stay, out of
/// the folder.
pub async fn delete_folder(conn: &mut SqliteConnection, path: &str) -> Result<(), sqlx::Error> {
    tombstone_folders_under(conn, path).await?;
    tombstone_folder_attachments_under(conn, path).await?;
    clear_session_folder_paths(conn, path).await?;
    crate::remove_session_extra_folders_under(conn, path).await?;
    crate::remove_item_folders_under(conn, path).await?;
    change_folder_lists(conn, "folders", "default_folders_json", None, |other| {
        (!is_under(other, path)).then(|| other.to_owned())
    })
    .await?;
    crate::forget_tag_folders(conn, path).await
}

/// Changes the paths in a column that holds a JSON list of them, or an object
/// with that list under `key`.
async fn change_folder_lists(
    conn: &mut SqliteConnection,
    table: &'static str,
    column: &'static str,
    key: Option<&str>,
    change: impl Fn(&str) -> Option<String>,
) -> Result<(), sqlx::Error> {
    let rows: Vec<(String, String)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT id, {column} FROM {table} WHERE {column} NOT IN ('', '[]', '{{}}')"
    )))
    .fetch_all(&mut *conn)
    .await?;
    for (id, json) in rows {
        let Ok(mut value) = serde_json::from_str::<serde_json::Value>(&json) else {
            continue;
        };
        let list = match key {
            Some(key) => value.get_mut(key),
            None => Some(&mut value),
        };
        let Some(list) = list.and_then(serde_json::Value::as_array_mut) else {
            continue;
        };
        let mut next: Vec<String> = Vec::new();
        for path in list.iter().filter_map(serde_json::Value::as_str) {
            if let Some(path) = change(path).filter(|path| !next.contains(path)) {
                next.push(path);
            }
        }
        if list.iter().filter_map(serde_json::Value::as_str).eq(&next) {
            continue;
        }
        *list = next.into_iter().map(serde_json::Value::String).collect();
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE {table} SET {column} = ? WHERE id = ?"
        )))
        .bind(value.to_string())
        .bind(id)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Whether `path` is `folder` or inside it.
pub(crate) fn is_under(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '\\']))
}

/// `path` with `old_path` at its start turned into `new_path`.
pub(crate) fn moved_path(path: &str, old_path: &str, new_path: &str) -> String {
    if is_under(path, old_path) {
        format!("{new_path}{}", &path[old_path.len()..])
    } else {
        path.to_owned()
    }
}

/// `is_under` in SQL, with the folder as the first parameter.
pub(crate) fn under_path_sql(column: &str) -> String {
    format!("({column} = ?1 OR substr({column}, 1, length(?1) + 1) IN (?1 || '/', ?1 || '\\'))")
}

/// Follows a material that got another file name.
pub async fn rename_folder_attachment(
    conn: &mut SqliteConnection,
    folder_path: &str,
    from: &str,
    to: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE folder_attachments
         SET relative_path = 'materials/' || ?3,
             updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         WHERE replace(folder_path, '\\', '/') = ?1
           AND relative_path = 'materials/' || ?2 AND deleted_at IS NULL",
    )
    .bind(folder_path)
    .bind(from)
    .bind(to)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

pub async fn rewrite_folder_attachment_paths(
    conn: &mut SqliteConnection,
    old_path: &str,
    new_path: &str,
) -> Result<u64, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE folder_attachments
        SET
          folder_path = CASE
            WHEN folder_path = ? THEN ?
            ELSE ? || substr(folder_path, length(?) + 1)
          END,
          updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
        WHERE deleted_at IS NULL
          AND (folder_path = ? OR substr(folder_path, 1, length(?) + 1) IN (? || '/', ? || '\\'))",
    )
    .bind(old_path)
    .bind(new_path)
    .bind(new_path)
    .bind(old_path)
    .bind(old_path)
    .bind(old_path)
    .bind(old_path)
    .bind(old_path)
    .execute(&mut *conn)
    .await?;
    Ok(result.rows_affected())
}

/// Notes in the trash follow too, for when they are restored.
pub async fn rewrite_session_folder_paths(
    conn: &mut SqliteConnection,
    old_path: &str,
    new_path: &str,
) -> Result<u64, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE sessions
        SET
          folder_path = CASE
            WHEN folder_path = ? THEN ?
            ELSE ? || substr(folder_path, length(?) + 1)
          END,
          updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
        WHERE (folder_path = ? OR substr(folder_path, 1, length(?) + 1) IN (? || '/', ? || '\\'))",
    )
    .bind(old_path)
    .bind(new_path)
    .bind(new_path)
    .bind(old_path)
    .bind(old_path)
    .bind(old_path)
    .bind(old_path)
    .bind(old_path)
    .execute(&mut *conn)
    .await?;
    Ok(result.rows_affected())
}

pub async fn tombstone_folders_under(
    conn: &mut SqliteConnection,
    path: &str,
) -> Result<u64, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE folders
        SET
          updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now'),
          deleted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
        WHERE deleted_at IS NULL
          AND (path = ? OR substr(path, 1, length(?) + 1) IN (? || '/', ? || '\\'))",
    )
    .bind(path)
    .bind(path)
    .bind(path)
    .bind(path)
    .execute(&mut *conn)
    .await?;
    Ok(result.rows_affected())
}

pub async fn tombstone_folder_attachments_under(
    conn: &mut SqliteConnection,
    path: &str,
) -> Result<u64, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE folder_attachments
        SET
          updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now'),
          deleted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
        WHERE deleted_at IS NULL
          AND (folder_path = ? OR substr(folder_path, 1, length(?) + 1) IN (? || '/', ? || '\\'))",
    )
    .bind(path)
    .bind(path)
    .bind(path)
    .bind(path)
    .execute(&mut *conn)
    .await?;
    Ok(result.rows_affected())
}

pub async fn clear_session_folder_paths(
    conn: &mut SqliteConnection,
    path: &str,
) -> Result<u64, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE sessions
        SET
          folder_path = '',
          updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
        WHERE (folder_path = ? OR substr(folder_path, 1, length(?) + 1) IN (? || '/', ? || '\\'))",
    )
    .bind(path)
    .bind(path)
    .bind(path)
    .bind(path)
    .execute(&mut *conn)
    .await?;
    Ok(result.rows_affected())
}

pub async fn update_folder_instructions(
    conn: &mut SqliteConnection,
    path: &str,
    instructions: &str,
) -> Result<u64, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE folders
        SET
          instructions = ?,
          updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
        WHERE path = ?
          AND deleted_at IS NULL",
    )
    .bind(instructions)
    .bind(path)
    .execute(&mut *conn)
    .await?;
    Ok(result.rows_affected())
}

pub async fn update_folder_workspace(
    conn: &mut SqliteConnection,
    path: &str,
    workspace_id: &str,
) -> Result<u64, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE folders
        SET
          workspace_id = ?,
          updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
        WHERE path = ?
          AND deleted_at IS NULL",
    )
    .bind(workspace_id)
    .bind(path)
    .execute(&mut *conn)
    .await?;
    Ok(result.rows_affected())
}

pub async fn update_folder_icon(
    conn: &mut SqliteConnection,
    path: &str,
    icon_json: &str,
) -> Result<u64, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE folders
        SET
          icon_json = ?,
          updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
        WHERE path = ?
          AND deleted_at IS NULL",
    )
    .bind(icon_json)
    .bind(path)
    .execute(&mut *conn)
    .await?;
    Ok(result.rows_affected())
}

#[cfg(test)]
mod tests {
    use super::*;
    use anlg_db_core::Db;

    async fn test_db() -> Db {
        let db = Db::connect_memory_plain().await.unwrap();
        crate::prepare_schema(&db).await.unwrap();
        sqlx::query(
            "INSERT INTO sessions (id, folder_path) VALUES
               ('own', 'Q1_2026'), ('child', 'Q1_2026/Notes'), ('lookalike', 'Q1-2026/Notes'),
               ('cased', 'q1_2026/Notes'), ('percent', 'Q1%2026/Notes')",
        )
        .execute(db.pool())
        .await
        .unwrap();
        sqlx::query("INSERT INTO folders (id, path) VALUES ('child', 'Q1_2026/Notes'), ('lookalike', 'Q1-2026/Notes')")
            .execute(db.pool())
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO folder_attachments (id, folder_path) VALUES
               ('child', 'Q1_2026/Notes'), ('lookalike', 'Q1-2026/Notes'), ('cased', 'q1_2026/Notes')",
        )
        .execute(db.pool())
        .await
        .unwrap();
        db
    }

    async fn live_attachments(db: &Db) -> Vec<(String, String)> {
        sqlx::query_as(
            "SELECT id, folder_path FROM folder_attachments WHERE deleted_at IS NULL ORDER BY id",
        )
        .fetch_all(db.pool())
        .await
        .unwrap()
    }

    async fn session_folders(db: &Db) -> Vec<(String, String)> {
        sqlx::query_as("SELECT id, folder_path FROM sessions ORDER BY id")
            .fetch_all(db.pool())
            .await
            .unwrap()
    }

    fn pairs(rows: &[(&str, &str)]) -> Vec<(String, String)> {
        rows.iter()
            .map(|(id, path)| (id.to_string(), path.to_string()))
            .collect()
    }

    // `_` and `%` are LIKE wildcards and LIKE ignores ASCII case, so renaming or deleting
    // `Q1_2026` used to reach `Q1-2026`, `Q1%2026` and `q1_2026` too.
    #[tokio::test]
    async fn folder_operations_match_paths_literally() {
        let db = test_db().await;
        let mut conn = db.pool().acquire().await.unwrap();
        rewrite_session_folder_paths(&mut conn, "Q1_2026", "Archive")
            .await
            .unwrap();
        rewrite_folder_attachment_paths(&mut conn, "Q1_2026", "Archive")
            .await
            .unwrap();
        drop(conn);
        assert_eq!(
            session_folders(&db).await,
            pairs(&[
                ("cased", "q1_2026/Notes"),
                ("child", "Archive/Notes"),
                ("lookalike", "Q1-2026/Notes"),
                ("own", "Archive"),
                ("percent", "Q1%2026/Notes"),
            ])
        );
        assert_eq!(
            live_attachments(&db).await,
            pairs(&[
                ("cased", "q1_2026/Notes"),
                ("child", "Archive/Notes"),
                ("lookalike", "Q1-2026/Notes"),
            ])
        );

        let db = test_db().await;
        let mut conn = db.pool().acquire().await.unwrap();
        tombstone_folders_under(&mut conn, "Q1_2026").await.unwrap();
        tombstone_folder_attachments_under(&mut conn, "Q1_2026")
            .await
            .unwrap();
        clear_session_folder_paths(&mut conn, "Q1_2026")
            .await
            .unwrap();
        drop(conn);
        let live: Vec<String> =
            sqlx::query_scalar("SELECT id FROM folders WHERE deleted_at IS NULL ORDER BY id")
                .fetch_all(db.pool())
                .await
                .unwrap();
        assert_eq!(live, ["lookalike"]);
        assert_eq!(
            live_attachments(&db).await,
            pairs(&[("cased", "q1_2026/Notes"), ("lookalike", "Q1-2026/Notes")])
        );
        assert_eq!(
            session_folders(&db).await,
            pairs(&[
                ("cased", "q1_2026/Notes"),
                ("child", ""),
                ("lookalike", "Q1-2026/Notes"),
                ("own", ""),
                ("percent", "Q1%2026/Notes"),
            ])
        );
    }
}
