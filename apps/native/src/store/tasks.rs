use anlg_db_core::Db;
use chrono::Local;
use sqlx::SqliteConnection;

use super::{folders, now, owner};

#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    pub id: String,
    pub note_id: String,
    pub note_title: String,
    pub text: String,
    pub done: bool,
    /// `YYYY-MM-DD`, or empty.
    pub due: String,
    pub date: String,
    pub owner_id: String,
    pub owner_name: String,
    /// Its own folders and the ones of its note.
    pub folders: Vec<String>,
    pub own_folders: Vec<String>,
    /// Someone wrote it, so it can go to another note or folder.
    pub movable: bool,
}

/// Where a task is.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Place {
    #[default]
    Nowhere,
    Folder(String),
    Note {
        id: String,
        title: String,
    },
}

impl Task {
    pub fn place(&self) -> Place {
        if !self.note_id.is_empty() {
            Place::Note {
                id: self.note_id.clone(),
                title: self.note_title.clone(),
            }
        } else {
            self.own_folders
                .first()
                .cloned()
                .map_or(Place::Nowhere, Place::Folder)
        }
    }
}

/// What someone changes in a task.
#[derive(Clone, Debug, PartialEq)]
pub struct TaskEdit {
    pub text: String,
    pub owner_name: String,
    pub mine: bool,
    pub due: String,
}

async fn put_in_folder(conn: &mut SqliteConnection, id: &str, path: &str) -> anyhow::Result<()> {
    let path = folders::ensure(conn, path).await?;
    sqlx::query(
        "INSERT OR IGNORE INTO item_folders (item_type, item_id, folder_path)
         VALUES ('task', ?, ?)",
    )
    .bind(id)
    .bind(path)
    .execute(conn)
    .await?;
    Ok(())
}

fn note_of(place: &Place) -> &str {
    match place {
        Place::Note { id, .. } => id,
        _ => "",
    }
}

/// Adds a task for today.
pub async fn add_task(db: &Db, text: &str, place: &Place) -> anyhow::Result<()> {
    let id = uuid::Uuid::new_v4().to_string();
    let owner = owner(db).await?;
    let today = Local::now().format("%Y-%m-%d").to_string();
    let mut transaction = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    sqlx::query(
        "INSERT INTO action_items
           (id, source_type, session_id, assignee_human_id, text, due_at, created_by, updated_by)
         VALUES (?1, 'user', ?2, ?3, ?4, ?5, ?3, ?3)",
    )
    .bind(&id)
    .bind(note_of(place))
    .bind(&owner)
    .bind(text)
    .bind(today)
    .execute(&mut *transaction)
    .await?;
    if let Place::Folder(path) = place {
        put_in_folder(&mut transaction, &id, path).await?;
    }
    transaction.commit().await?;
    Ok(())
}

pub async fn set_task_done(db: &Db, id: &str, done: bool) -> anyhow::Result<()> {
    let now = now();
    sqlx::query(
        "UPDATE action_items SET status = ?, completed_at = ?, updated_at = ? WHERE id = ?",
    )
    .bind(if done { "done" } else { "todo" })
    .bind(done.then_some(&now))
    .bind(&now)
    .bind(id)
    .execute(db.pool())
    .await?;
    Ok(())
}

/// Marked as edited, so that a new summary doesn't write over it.
pub async fn update_task(db: &Db, id: &str, edit: &TaskEdit) -> anyhow::Result<()> {
    let name = if edit.mine {
        ""
    } else {
        edit.owner_name.trim()
    };
    let owner_id = if edit.mine {
        owner(db).await?
    } else {
        person_named(db, name).await?
    };
    sqlx::query(
        "UPDATE action_items
         SET text = ?, assignee_name = ?, assignee_human_id = ?, due_at = ?,
           metadata_json = json_set(
             CASE WHEN json_valid(metadata_json) THEN metadata_json ELSE '{}' END,
             '$.edited', json('true')),
           updated_at = ?
         WHERE id = ?",
    )
    .bind(edit.text.trim())
    .bind(name)
    .bind(owner_id)
    .bind(&edit.due)
    .bind(now())
    .bind(id)
    .execute(db.pool())
    .await?;
    Ok(())
}

/// The person with this name, when there is only one.
async fn person_named(db: &Db, name: &str) -> anyhow::Result<String> {
    if name.is_empty() {
        return Ok(String::new());
    }
    let mut people: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM humans WHERE deleted_at IS NULL AND lower(trim(name)) = lower(?) LIMIT 2",
    )
    .bind(name)
    .fetch_all(db.pool())
    .await?;
    Ok(if people.len() == 1 {
        people.remove(0)
    } else {
        String::new()
    })
}

/// Takes a task someone wrote from one place to another. Its other folders stay.
pub async fn move_task(db: &Db, id: &str, from: &Place, to: &Place) -> anyhow::Result<()> {
    let mut transaction = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    sqlx::query(
        "UPDATE action_items SET session_id = ?, updated_at = ?
         WHERE id = ? AND source_type = 'user'",
    )
    .bind(note_of(to))
    .bind(now())
    .bind(id)
    .execute(&mut *transaction)
    .await?;
    if let Place::Folder(path) = from {
        leave_folder(&mut transaction, id, path).await?;
    }
    if let Place::Folder(path) = to {
        put_in_folder(&mut transaction, id, path).await?;
    }
    transaction.commit().await?;
    folders::tell(db);
    Ok(())
}

async fn leave_folder(conn: &mut SqliteConnection, id: &str, path: &str) -> anyhow::Result<()> {
    sqlx::query(
        "DELETE FROM item_folders WHERE item_type = 'task' AND item_id = ? AND folder_path = ?",
    )
    .bind(id)
    .bind(path)
    .execute(conn)
    .await?;
    Ok(())
}

pub async fn remove_task_folder(db: &Db, id: &str, path: &str) -> anyhow::Result<()> {
    let mut connection = db.pool().acquire().await?;
    leave_folder(&mut connection, id, path).await?;
    folders::tell(db);
    Ok(())
}

pub async fn delete_task(db: &Db, id: &str) -> anyhow::Result<()> {
    let mut transaction = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    sqlx::query("UPDATE action_items SET deleted_at = ?1, updated_at = ?1 WHERE id = ?2")
        .bind(now())
        .bind(id)
        .execute(&mut *transaction)
        .await?;
    sqlx::query("DELETE FROM item_folders WHERE item_type = 'task' AND item_id = ?")
        .bind(id)
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{Store, create_note, load};

    #[test]
    fn a_task_goes_between_notes_and_folders_and_keeps_its_others() {
        let profile = tempfile::tempdir().unwrap();
        let store = Store::open(profile.path()).unwrap();
        store.block_on(|db| async move {
            let note = Place::Note {
                id: create_note(&db, "work").await.unwrap(),
                title: String::new(),
            };
            let home = Place::Folder("home".into());
            let task = async || load(&db).await.unwrap().tasks.remove(0);
            add_task(&db, "call", &home).await.unwrap();
            let id = task().await.id;
            sqlx::query("INSERT INTO item_folders (item_type, item_id, folder_path) VALUES ('task', ?, 'z')")
                .bind(&id)
                .execute(db.pool())
                .await
                .unwrap();
            assert_eq!(task().await.place(), home);
            move_task(&db, &id, &home, &note).await.unwrap();
            let moved = task().await;
            assert_eq!(moved.place(), note);
            assert_eq!(moved.folders, ["work", "z"]);
            assert_eq!(moved.own_folders, ["z"]);
            move_task(&db, &id, &note, &Place::Nowhere).await.unwrap();
            remove_task_folder(&db, &id, "z").await.unwrap();
            assert_eq!(task().await.place(), Place::Nowhere);
            delete_task(&db, &id).await.unwrap();
            assert!(load(&db).await.unwrap().tasks.is_empty());
        });
    }

    #[test]
    fn an_edit_names_the_owner_and_is_marked_for_the_next_summary() {
        let profile = tempfile::tempdir().unwrap();
        let store = Store::open(profile.path()).unwrap();
        store.block_on(|db| async move {
            add_task(&db, "call", &Place::Nowhere).await.unwrap();
            sqlx::query("INSERT INTO humans (id, name) VALUES ('h1', 'Lia')")
                .execute(db.pool())
                .await
                .unwrap();
            let id = load(&db).await.unwrap().tasks[0].id.clone();
            let mut edit = TaskEdit {
                text: " call Lia ".into(),
                owner_name: " lia ".into(),
                mine: false,
                due: String::new(),
            };
            update_task(&db, &id, &edit).await.unwrap();
            let task = load(&db).await.unwrap().tasks.remove(0);
            assert_eq!((task.text.as_str(), task.due.as_str()), ("call Lia", ""));
            assert_eq!(
                (task.owner_id.as_str(), task.owner_name.as_str()),
                ("h1", "Lia")
            );
            let edited: i64 = sqlx::query_scalar(
                "SELECT json_extract(metadata_json, '$.edited') FROM action_items",
            )
            .fetch_one(db.pool())
            .await
            .unwrap();
            assert_eq!(edited, 1);

            edit.mine = true;
            update_task(&db, &id, &edit).await.unwrap();
            let contents = load(&db).await.unwrap();
            assert_eq!(contents.tasks[0].owner_id, contents.owner_id);
        });
    }
}
