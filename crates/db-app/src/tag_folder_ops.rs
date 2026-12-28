//! What was a tag is a folder. The tag tables stay, for older builds, and
//! this turns what is in them into folders: once for each use, so running it
//! again, after an older build or a restored backup added tags, never brings
//! back a folder or a place the person removed.

use std::collections::BTreeSet;

use sqlx::{SqliteConnection, SqlitePool};

use crate::folder_catalog_ops::{is_under, under_path_sql};

const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%fZ', 'now')";
const MAX_SEGMENT_LENGTH: usize = 80;
const MAX_PATH_LENGTH: usize = 200;

/// A trashed note's tags are marked deleted along with it.
const PENDING_NOTE_TAGS: &str = "
    FROM session_tags AS link
    JOIN tags AS tag ON tag.id = link.tag_id AND tag.deleted_at IS NULL AND trim(tag.name) <> ''
    JOIN sessions AS session ON session.id = link.session_id
      AND (link.deleted_at IS NULL OR link.deleted_at = session.deleted_at)
    WHERE (link.filed_at IS NULL OR link.updated_at > link.filed_at)";
const PENDING_ITEM_TAGS: &str = "
    FROM item_tags AS link
    JOIN tags AS tag ON tag.id = link.tag_id AND tag.deleted_at IS NULL AND trim(tag.name) <> ''
    WHERE link.filed_at IS NULL";
const PENDING_FOLDER_TAGS: &str = "
    FROM folders
    WHERE deleted_at IS NULL AND default_tags_json <> filed_tags_json";

/// A folder path or a tag as tags compare: lower case, spaces as `-`.
pub fn folder_key(path: &str) -> String {
    path.trim()
        .trim_start_matches('#')
        .replace('\\', "/")
        .split('/')
        .map(|part| {
            part.split_whitespace()
                .collect::<Vec<_>>()
                .join("-")
                .to_lowercase()
        })
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("/")
}

/// The folder a `#tag` stands for: the one written the same way but for case
/// and spaces, or where a new one goes, inside the folders that exist. `None`
/// when the name can't be a folder.
pub fn folder_for_tag(folders: &BTreeSet<String>, tag: &str) -> Option<String> {
    let tag = tag.trim().trim_start_matches('#').replace('\\', "/");
    let parts: Vec<String> = tag
        .split('/')
        .map(str::trim)
        .filter(|part| !matches!(*part, "" | "." | ".."))
        .map(|part| part.chars().take(MAX_SEGMENT_LENGTH).collect())
        .collect();
    let tag = parts.join("/");
    if folders.contains(&tag) {
        return Some(tag);
    }
    for end in (1..=parts.len()).rev() {
        let key = folder_key(&parts[..end].join("/"));
        let Some(found) = folders.iter().find(|folder| folder_key(folder) == key) else {
            continue;
        };
        let path = [std::slice::from_ref(found), &parts[end..]]
            .concat()
            .join("/");
        return (path.chars().count() <= MAX_PATH_LENGTH).then_some(path);
    }
    (!tag.is_empty() && tag.chars().count() <= MAX_PATH_LENGTH).then_some(tag)
}

/// Files a note where a `#tag` says, making the folder when there is none.
pub async fn file_session_by_tag(
    conn: &mut SqliteConnection,
    session_id: &str,
    tag: &str,
) -> Result<(), sqlx::Error> {
    let folders = crate::folder_catalog_ops::known_folder_paths(conn).await?;
    let Some(folder) = folder_for_tag(&folders, tag) else {
        return Ok(());
    };
    crate::ensure_folder(conn, &folder).await?;
    crate::file_session_in_folder(conn, session_id, &folder).await
}

struct TagUse {
    tag_id: String,
    name: String,
    used_at: String,
}

/// Where each tag goes, looked up and made as they come.
struct Filing {
    folders: BTreeSet<String>,
}

impl Filing {
    async fn folder(
        &mut self,
        conn: &mut SqliteConnection,
        name: &str,
    ) -> Result<Option<String>, sqlx::Error> {
        let Some(folder) = folder_for_tag(&self.folders, name) else {
            return Ok(None);
        };
        if !self.folders.contains(&folder) {
            crate::ensure_folder(conn, &folder).await?;
            for (end, _) in folder.match_indices('/') {
                self.folders.insert(folder[..end].to_owned());
            }
            self.folders.insert(folder.clone());
        }
        Ok(Some(folder))
    }

    async fn folder_of(
        &mut self,
        conn: &mut SqliteConnection,
        tag: &TagUse,
    ) -> Result<Option<String>, sqlx::Error> {
        let (path, deleted_at): (Option<String>, Option<String>) =
            sqlx::query_as("SELECT folder_path, folder_deleted_at FROM tags WHERE id = ?")
                .bind(&tag.tag_id)
                .fetch_one(&mut *conn)
                .await?;
        if let Some(path) = path.filter(|path| self.folders.contains(path)) {
            return Ok(Some(path));
        }
        if deleted_at.is_some_and(|deleted_at| tag.used_at <= deleted_at) {
            return Ok(None);
        }
        let folder = self.folder(conn, &tag.name).await?;
        sqlx::query("UPDATE tags SET folder_path = ?, folder_deleted_at = NULL WHERE id = ?")
            .bind(&folder)
            .bind(&tag.tag_id)
            .execute(&mut *conn)
            .await?;
        Ok(folder)
    }
}

/// Turns every use of a tag that wasn't yet into a folder.
pub async fn file_tags_into_folders(pool: &SqlitePool) -> Result<(), sqlx::Error> {
    let pending: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT EXISTS(SELECT 1 {PENDING_NOTE_TAGS})
           OR EXISTS(SELECT 1 {PENDING_ITEM_TAGS})
           OR EXISTS(SELECT 1 {PENDING_FOLDER_TAGS})"
    )))
    .fetch_one(pool)
    .await?;
    if !pending {
        return Ok(());
    }
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let mut filing = Filing {
        folders: crate::folder_catalog_ops::known_folder_paths(&mut tx).await?,
    };

    // Subtags first: a note in a subfolder needs no place in the ones above.
    let notes: Vec<(String, String, String, String, String)> =
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT link.id, link.session_id, tag.id, tag.name, link.updated_at
             {PENDING_NOTE_TAGS} ORDER BY length(tag.name) DESC, tag.name, link.id"
        )))
        .fetch_all(&mut *tx)
        .await?;
    for (link, session_id, tag_id, name, used_at) in notes {
        let tag = TagUse {
            tag_id,
            name,
            used_at,
        };
        if let Some(folder) = filing.folder_of(&mut tx, &tag).await? {
            crate::file_session_in_folder(&mut tx, &session_id, &folder).await?;
        }
        sqlx::query("UPDATE session_tags SET filed_at = updated_at WHERE id = ?")
            .bind(link)
            .execute(&mut *tx)
            .await?;
    }

    let items: Vec<(String, String, String, String, String)> =
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT link.item_type, link.item_id, tag.id, tag.name, link.created_at
             {PENDING_ITEM_TAGS} ORDER BY length(tag.name) DESC, tag.name, link.item_id"
        )))
        .fetch_all(&mut *tx)
        .await?;
    for (item_type, item_id, tag_id, name, used_at) in items {
        let tag = TagUse {
            tag_id,
            name,
            used_at,
        };
        if let Some(folder) = filing.folder_of(&mut tx, &tag).await? {
            crate::file_item_in_folder(&mut tx, &item_type, &item_id, &folder).await?;
        }
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE item_tags SET filed_at = {NOW}
             WHERE item_type = ? AND item_id = ? AND tag_id = ?"
        )))
        .bind(item_type)
        .bind(item_id)
        .bind(tag.tag_id)
        .execute(&mut *tx)
        .await?;
    }

    let defaults: Vec<(String, String, String, String, String)> =
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT id, path, default_tags_json, filed_tags_json, default_folders_json
             {PENDING_FOLDER_TAGS} ORDER BY path"
        )))
        .fetch_all(&mut *tx)
        .await?;
    for (id, path, tags, filed, folders) in defaults {
        let list = |json: &str| serde_json::from_str::<Vec<String>>(json).unwrap_or_default();
        let filed = list(&filed);
        let mut folders = list(&folders);
        for tag in list(&tags) {
            if filed.contains(&tag) {
                continue;
            }
            if let Some(folder) = filing.folder(&mut tx, &tag).await?
                && !is_under(&path, &folder)
                && !folders.contains(&folder)
            {
                folders.push(folder);
            }
        }
        sqlx::query(
            "UPDATE folders SET default_folders_json = ?, filed_tags_json = default_tags_json
             WHERE id = ?",
        )
        .bind(serde_json::json!(folders).to_string())
        .bind(id)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await
}

/// Whether the database has the folders tags became: the CLI reads databases
/// without migrating them, so one last opened by an older build may not.
pub async fn tags_are_folders(pool: &SqlitePool) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'item_folders')",
    )
    .fetch_one(pool)
    .await
}

/// A restored note's tags count as changed when it was deleted, which must
/// not turn them into folders again.
pub async fn keep_session_tags_filed(
    conn: &mut SqliteConnection,
    session_id: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE session_tags SET filed_at = updated_at
         WHERE session_id = ? AND filed_at IS NOT NULL",
    )
    .bind(session_id)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

pub(crate) async fn move_tag_folders(
    conn: &mut SqliteConnection,
    old_path: &str,
    new_path: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "UPDATE tags SET folder_path = ?2 || substr(folder_path, length(?1) + 1) WHERE {}",
        under_path_sql("folder_path")
    )))
    .bind(old_path)
    .bind(new_path)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

pub(crate) async fn forget_tag_folders(
    conn: &mut SqliteConnection,
    path: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "UPDATE tags SET folder_path = NULL, folder_deleted_at = {NOW} WHERE {}",
        under_path_sql("folder_path")
    )))
    .bind(path)
    .execute(&mut *conn)
    .await?;
    Ok(())
}
