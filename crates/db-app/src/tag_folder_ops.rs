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

#[cfg(test)]
mod tests {
    use anlg_db_core::Db;

    use super::*;

    async fn test_db(sql: &str) -> Db {
        let db = Db::connect_memory_plain().await.unwrap();
        crate::prepare_schema(&db).await.unwrap();
        run(&db, sql).await;
        file_tags_into_folders(db.pool()).await.unwrap();
        db
    }

    async fn run(db: &Db, sql: &str) {
        sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
            .execute(db.pool())
            .await
            .unwrap();
    }

    async fn list(db: &Db, sql: &str) -> Vec<String> {
        sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_owned()))
            .fetch_all(db.pool())
            .await
            .unwrap()
    }

    const FOLDERS: &str = "SELECT path FROM folders WHERE deleted_at IS NULL ORDER BY path";
    const NOTES: &str = "SELECT session_id || ':' || folder_path FROM session_extra_folders
         ORDER BY session_id, folder_path";
    const ITEMS: &str = "SELECT item_type || ' ' || item_id || ':' || folder_path
         FROM item_folders ORDER BY item_type, item_id, folder_path";

    #[tokio::test]
    async fn tags_become_the_folders_they_match_or_new_ones() {
        let db = test_db(
            "INSERT INTO folders (id, path, default_tags_json) VALUES
               ('f1', 'Client Work', '[\"client-work\",\"billing\"]'), ('f2', 'Ação', '[]');
             INSERT INTO sessions (id, folder_path, deleted_at) VALUES
               ('a', 'Client Work/ACME', NULL), ('b', '', NULL), ('trashed', '', '2026-12-01');
             INSERT INTO tags (id, name) VALUES ('client-work', 'client-work'), ('ação', 'ação'),
               ('acao', 'acao'), ('project', 'project'), ('project/check out', 'project/check-out');
             INSERT INTO session_tags (id, session_id, tag_id, deleted_at) VALUES
               ('1', 'a', 'client-work', NULL), ('2', 'b', 'project', NULL),
               ('3', 'b', 'project/check out', NULL), ('4', 'b', 'ação', NULL),
               ('5', 'b', 'acao', '2026-11-01'), ('6', 'trashed', 'acao', '2026-12-01');
             INSERT INTO action_items (id) VALUES ('task');
             INSERT INTO item_tags (item_type, item_id, tag_id) VALUES
               ('task', 'task', 'client-work');",
        )
        .await;

        assert_eq!(
            list(&db, FOLDERS).await,
            [
                "Ação",
                "Client Work",
                "acao",
                "billing",
                "project",
                "project/check-out"
            ]
        );
        assert_eq!(
            list(&db, NOTES).await,
            ["b:Ação", "b:project/check-out", "trashed:acao"]
        );
        assert_eq!(list(&db, ITEMS).await, ["task task:Client Work"]);
        assert_eq!(
            list(
                &db,
                "SELECT default_folders_json FROM folders WHERE id = 'f1'"
            )
            .await,
            ["[\"billing\"]"]
        );
    }

    #[tokio::test]
    async fn a_template_keeps_the_parent_tag_beside_the_subtag() {
        let db = test_db(
            "INSERT INTO tags (id, name) VALUES ('p', 'project'), ('x', 'project/x');
             INSERT INTO item_tags (item_type, item_id, tag_id) VALUES
               ('template', 't', 'p'), ('template', 't', 'x'),
               ('capture', 'c', 'p'), ('capture', 'c', 'x');",
        )
        .await;
        assert_eq!(
            list(&db, ITEMS).await,
            [
                "capture c:project/x",
                "template t:project",
                "template t:project/x"
            ]
        );
    }

    #[tokio::test]
    async fn running_again_adds_only_what_an_older_build_tagged_since() {
        let db = test_db(
            "INSERT INTO sessions (id) VALUES ('a'), ('b'), ('c');
             INSERT INTO tags (id, name) VALUES ('kept', 'kept'), ('gone', 'gone');
             INSERT INTO session_tags (id, session_id, tag_id) VALUES
               ('1', 'a', 'kept'), ('2', 'a', 'gone'), ('3', 'b', 'kept');",
        )
        .await;
        let mut conn = db.pool().acquire().await.unwrap();
        crate::delete_folder(&mut conn, "gone").await.unwrap();
        crate::move_folder(&mut conn, "kept", "Clients/Kept")
            .await
            .unwrap();
        crate::ensure_folder(&mut conn, "Clients/Kept")
            .await
            .unwrap();
        drop(conn);
        run(
            &db,
            "DELETE FROM session_extra_folders WHERE session_id = 'b'",
        )
        .await;
        // From a backup: tagged before the folder was deleted.
        run(
            &db,
            "INSERT INTO session_tags (id, session_id, tag_id, created_at, updated_at) VALUES
               ('4', 'c', 'gone', '2020-01-01T00:00:00.000Z', '2020-01-01T00:00:00.000Z'),
               ('5', 'c', 'kept', '2020-01-01T00:00:00.000Z', '2020-01-01T00:00:00.000Z')",
        )
        .await;
        for _ in 0..2 {
            file_tags_into_folders(db.pool()).await.unwrap();
            assert_eq!(list(&db, FOLDERS).await, ["Clients", "Clients/Kept"]);
            assert_eq!(list(&db, NOTES).await, ["a:Clients/Kept", "c:Clients/Kept"]);
        }

        // An older build used the deleted folder's tag again.
        run(
            &db,
            "UPDATE session_tags SET updated_at = '2999-01-01T00:00:00.000Z' WHERE id = '2'",
        )
        .await;
        file_tags_into_folders(db.pool()).await.unwrap();
        assert_eq!(
            list(&db, FOLDERS).await,
            ["Clients", "Clients/Kept", "gone"]
        );
    }

    #[tokio::test]
    async fn joining_and_deleting_folders_keeps_every_membership_right() {
        let db = test_db(
            "INSERT INTO folders (id, path, instructions, default_folders_json) VALUES
               ('f1', 'Old', 'about old', '[]'), ('f2', 'Old/Sub', '', '[]'),
               ('f3', 'New', 'about new', '[\"Old/Sub\"]'), ('f4', 'Older', '', '[]');
             INSERT INTO sessions (id, folder_path) VALUES
               ('a', 'Old'), ('b', 'New'), ('c', 'Older');
             INSERT INTO session_extra_folders (session_id, folder_path) VALUES
               ('a', 'New'), ('b', 'Old/Sub'), ('c', 'Old');
             INSERT INTO action_items (id, session_id) VALUES ('t1', ''), ('t2', '');
             INSERT INTO item_folders (item_type, item_id, folder_path) VALUES
               ('task', 't1', 'Old'), ('task', 't1', 'New'), ('task', 't2', 'Old/Sub');",
        )
        .await;
        let mut conn = db.pool().acquire().await.unwrap();
        crate::move_folder(&mut conn, "Old", "New").await.unwrap();
        drop(conn);
        assert_eq!(list(&db, FOLDERS).await, ["New", "New/Sub", "Older"]);
        assert_eq!(list(&db, NOTES).await, ["b:New/Sub", "c:New"]);
        assert_eq!(list(&db, ITEMS).await, ["task t1:New", "task t2:New/Sub"]);
        assert_eq!(
            list(
                &db,
                "SELECT default_folders_json || instructions FROM folders WHERE id = 'f3'"
            )
            .await,
            ["[\"New/Sub\"]about new\n\nabout old"]
        );

        let mut conn = db.pool().acquire().await.unwrap();
        crate::delete_folder(&mut conn, "New").await.unwrap();
        drop(conn);
        assert_eq!(list(&db, FOLDERS).await, ["Older"]);
        assert_eq!(
            list(
                &db,
                "SELECT id || ':' || folder_path FROM sessions ORDER BY id"
            )
            .await,
            ["a:", "b:", "c:Older"]
        );
        assert!(list(&db, NOTES).await.is_empty());
        assert!(list(&db, ITEMS).await.is_empty());
        assert_eq!(list(&db, "SELECT id FROM action_items").await.len(), 2);

        run(
            &db,
            "INSERT INTO item_folders VALUES ('task', 't1', 'Older', '')",
        )
        .await;
        run(&db, "DELETE FROM action_items WHERE id = 't1'").await;
        assert!(list(&db, ITEMS).await.is_empty());
    }
}
