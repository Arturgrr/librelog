//! Note and folder writes for the CLI. Each one runs in a `BEGIN IMMEDIATE`
//! transaction, as the desktop app's own writes do, so it never interleaves
//! with an edit in the app.

use serde::Serialize;
use serde_json::{Value, json};
use sqlx::{SqliteConnection, SqlitePool};

use crate::{Error, MeetingListItem, Result, normalize_folder_path};

/// The tables a note write changes; the running app refreshes them.
pub const NOTE_TABLES: [&str; 4] = [
    "sessions",
    "session_documents",
    "folders",
    "session_extra_folders",
];

pub(crate) const MAX_TITLE_CHARS: usize = 500;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CreateNoteInput {
    pub title: String,
    pub markdown: Option<String>,
    pub folder_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CreatedFolder {
    pub path: String,
    pub created: bool,
}

pub(crate) fn database(action: &'static str) -> impl Fn(sqlx::Error) -> Error {
    move |source| Error::Database { action, source }
}

pub(crate) async fn now(conn: &mut SqliteConnection) -> Result<String> {
    sqlx::query_scalar("SELECT strftime('%Y-%m-%dT%H:%M:%fZ', 'now')")
        .fetch_one(conn)
        .await
        .map_err(database("read the time"))
}

fn title(title: &str) -> Result<String> {
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    if title.chars().count() > MAX_TITLE_CHARS {
        return Err(Error::Invalid(format!(
            "a title has at most {MAX_TITLE_CHARS} characters"
        )));
    }
    Ok(title)
}

fn folder(path: &str) -> Result<String> {
    normalize_folder_path(path)
        .ok_or_else(|| Error::Invalid(format!("invalid folder path '{path}'")))
}

/// Markdown as the editor's document, or an empty document.
pub(crate) fn document(markdown: &str) -> Result<Value> {
    if markdown.trim().is_empty() {
        return Ok(json!({ "type": "doc", "content": [{ "type": "paragraph" }] }));
    }
    let document = anlg_tiptap::md_to_tiptap_json(markdown).map_err(Error::Invalid)?;
    let errors = anlg_tiptap::validate_tiptap_json(&document);
    if !errors.is_empty() {
        return Err(Error::Invalid(format!(
            "the Markdown could not be turned into a note ({} problems)",
            errors.len()
        )));
    }
    Ok(document)
}

pub(crate) async fn ensure_folders(conn: &mut SqliteConnection, path: &str) -> Result<bool> {
    let existed: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM folders WHERE path = ? AND deleted_at IS NULL)",
    )
    .bind(path)
    .fetch_one(&mut *conn)
    .await
    .map_err(database("look up the folder"))?;
    if !existed {
        let written = anlg_db_app::folder_as_written(conn, path)
            .await
            .map_err(database("look up the folder"))?;
        // Not used instead: it may be outside what the agent was given.
        if written != path {
            return Err(Error::Conflict(format!(
                "a folder like '{path}' exists with other capitals; use it as it is written"
            )));
        }
    }
    anlg_db_app::ensure_folder(conn, path)
        .await
        .map_err(database("create the folder"))?;
    Ok(!existed)
}

async fn require_folder(conn: &mut SqliteConnection, path: &str) -> Result<()> {
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM folders WHERE path = ? AND deleted_at IS NULL)
             OR EXISTS(SELECT 1 FROM sessions WHERE folder_path = ? AND deleted_at IS NULL)",
    )
    .bind(path)
    .bind(path)
    .fetch_one(conn)
    .await
    .map_err(database("look up the folder"))?;
    if exists {
        Ok(())
    } else {
        Err(Error::NotFound(format!(
            "folder '{path}' (create it with notes create-folder)"
        )))
    }
}

async fn meeting_item(conn: &mut SqliteConnection, id: &str) -> Result<MeetingListItem> {
    sqlx::query_as::<_, anlg_db_app::SessionListItem>(
        "SELECT id, title, kind, status, created_at, updated_at, started_at, ended_at, series_id,
                folder_path
         FROM sessions WHERE id = ? AND deleted_at IS NULL AND sensitive = 0",
    )
    .bind(id)
    .fetch_optional(conn)
    .await
    .map_err(database("load the note"))?
    .map(MeetingListItem::from)
    .ok_or_else(|| Error::NotFound(format!("note '{id}'")))
}

pub(crate) async fn in_transaction<T>(
    pool: &SqlitePool,
    write: impl AsyncFnOnce(&mut SqliteConnection) -> Result<T>,
) -> Result<T> {
    let mut transaction = pool
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(database("start writing"))?;
    let value = write(&mut transaction).await?;
    transaction.commit().await.map_err(database("save"))?;
    Ok(value)
}

pub async fn create_folder(pool: &SqlitePool, path: &str) -> Result<CreatedFolder> {
    let path = folder(path)?;
    if path.is_empty() {
        return Err(Error::Invalid(
            "name the folder, such as Projects/Launch".into(),
        ));
    }
    in_transaction(pool, async |conn| {
        let created = ensure_folders(conn, &path).await?;
        Ok(CreatedFolder {
            path: path.clone(),
            created,
        })
    })
    .await
}

/// A new note, as the app makes one: a session with its note document and the
/// recording user as its owner participant.
pub async fn create_note(pool: &SqlitePool, input: CreateNoteInput) -> Result<MeetingListItem> {
    let title = title(&input.title)?;
    let body = document(input.markdown.as_deref().unwrap_or_default())?.to_string();
    let folder_path = folder(input.folder_path.as_deref().unwrap_or_default())?;
    let id = uuid::Uuid::new_v4().to_string();
    in_transaction(pool, async |conn| {
        if !folder_path.is_empty() {
            require_folder(conn, &folder_path).await?;
        }
        let now = now(conn).await?;
        let failed = database("create the note");
        anlg_db_app::insert_session(conn, &id, &title, "", "", &folder_path, &now)
            .await
            .map_err(&failed)?;
        anlg_db_app::insert_empty_session_note(conn, &id, &body, &now)
            .await
            .map_err(&failed)?;
        anlg_db_app::upsert_session_owner_human(conn, &id, &now)
            .await
            .map_err(&failed)?;
        anlg_db_app::insert_owner_session_participant(
            conn,
            &uuid::Uuid::new_v4().to_string(),
            &id,
            &now,
        )
        .await
        .map_err(&failed)?;
        meeting_item(conn, &id).await
    })
    .await
}

/// Adds Markdown to the end of a note's document.
pub async fn append_to_note(
    pool: &SqlitePool,
    id: &str,
    markdown: &str,
) -> Result<MeetingListItem> {
    if markdown.trim().is_empty() {
        return Err(Error::Invalid("there is no text to add".into()));
    }
    let added = document(markdown)?;
    in_transaction(pool, async |conn| {
        meeting_item(conn, id).await?;
        let note: Option<(String, String, String)> = sqlx::query_as(
            "SELECT id, body, body_format FROM session_documents
             WHERE session_id = ? AND kind = 'note' AND deleted_at IS NULL
             ORDER BY id = session_id DESC, created_at LIMIT 1",
        )
        .bind(id)
        .fetch_optional(&mut *conn)
        .await
        .map_err(database("load the note"))?;
        let now = now(conn).await?;
        let Some((document_id, body, format)) = note else {
            anlg_db_app::insert_empty_session_note(conn, id, &added.to_string(), &now)
                .await
                .map_err(database("add to the note"))?;
            return meeting_item(conn, id).await;
        };
        let mut current = match format.as_str() {
            "prosemirror_json" if body.trim().is_empty() => json!({ "type": "doc", "content": [] }),
            "prosemirror_json" => serde_json::from_str::<Value>(&body).map_err(|_| {
                Error::Conflict("the note can't be read; edit it in the app".into())
            })?,
            _ => document(&body)?,
        };
        let content = current
            .as_object_mut()
            .filter(|object| object.get("type").and_then(Value::as_str) == Some("doc"))
            .map(|object| {
                object
                    .entry("content")
                    .or_insert_with(|| Value::Array(Vec::new()))
            })
            .and_then(Value::as_array_mut)
            .ok_or_else(|| Error::Conflict("the note can't be read; edit it in the app".into()))?;
        // A note left with only its first empty paragraph starts with the new text.
        if content.len() == 1
            && content[0].get("type").and_then(Value::as_str) == Some("paragraph")
            && content[0]
                .get("content")
                .and_then(Value::as_array)
                .is_none_or(Vec::is_empty)
        {
            content.clear();
        }
        content.extend(
            added
                .get("content")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default(),
        );
        let updated = sqlx::query(
            "UPDATE session_documents
             SET body = ?, body_format = 'prosemirror_json', updated_at = ?
             WHERE id = ? AND deleted_at IS NULL AND body = ? AND body_format = ?",
        )
        .bind(current.to_string())
        .bind(&now)
        .bind(&document_id)
        .bind(&body)
        .bind(&format)
        .execute(&mut *conn)
        .await
        .map_err(database("add to the note"))?;
        if updated.rows_affected() == 0 {
            return Err(Error::Conflict("the note changed; try again".into()));
        }
        sqlx::query("UPDATE sessions SET updated_at = ? WHERE id = ?")
            .bind(&now)
            .bind(id)
            .execute(&mut *conn)
            .await
            .map_err(database("add to the note"))?;
        meeting_item(conn, id).await
    })
    .await
}

pub async fn rename_note(pool: &SqlitePool, id: &str, next: &str) -> Result<MeetingListItem> {
    let next = title(next)?;
    in_transaction(pool, async |conn| {
        let current = meeting_item(conn, id).await?;
        let now = now(conn).await?;
        anlg_db_app::update_session_title(conn, id, &current.title, &next, &now)
            .await
            .map_err(database("rename the note"))?;
        meeting_item(conn, id).await
    })
    .await
}

/// Moves a note into `folder_path`, or out of every folder when it is empty.
pub async fn move_note(pool: &SqlitePool, id: &str, folder_path: &str) -> Result<MeetingListItem> {
    let folder_path = folder(folder_path)?;
    in_transaction(pool, async |conn| {
        meeting_item(conn, id).await?;
        if !folder_path.is_empty() {
            require_folder(conn, &folder_path).await?;
        }
        let now = now(conn).await?;
        sqlx::query("UPDATE sessions SET folder_path = ?, updated_at = ? WHERE id = ?")
            .bind(&folder_path)
            .bind(&now)
            .bind(id)
            .execute(&mut *conn)
            .await
            .map_err(database("move the note"))?;
        sqlx::query("DELETE FROM session_extra_folders WHERE session_id = ? AND folder_path = ?")
            .bind(id)
            .bind(&folder_path)
            .execute(&mut *conn)
            .await
            .map_err(database("move the note"))?;
        meeting_item(conn, id).await
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn database() -> anlg_db_core::Db {
        let db = anlg_db_core::Db::connect_memory_plain().await.unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        db
    }

    #[tokio::test]
    async fn creates_edits_and_files_notes() {
        let db = database().await;
        let pool = db.pool();

        assert!(
            create_note(
                pool,
                CreateNoteInput {
                    title: "Ideas".into(),
                    markdown: None,
                    folder_path: Some("Projects/Launch".into()),
                }
            )
            .await
            .is_err(),
            "a missing folder is not created by accident"
        );
        let folder = create_folder(pool, "Projects/Launch/").await.unwrap();
        assert_eq!(folder.path, "Projects/Launch");
        assert!(folder.created);
        assert!(
            !create_folder(pool, "Projects/Launch")
                .await
                .unwrap()
                .created
        );
        let folders = crate::list_folders(pool, Default::default()).await.unwrap();
        assert_eq!(
            folders
                .folders
                .iter()
                .map(|folder| folder.path.as_str())
                .collect::<Vec<_>>(),
            ["Projects", "Projects/Launch"]
        );

        let note = create_note(
            pool,
            CreateNoteInput {
                title: "  Launch   ideas ".into(),
                markdown: Some("# Plan\n\n- Ship it".into()),
                folder_path: Some("Projects/Launch".into()),
            },
        )
        .await
        .unwrap();
        assert_eq!(note.title, "Launch ideas");
        assert_eq!(note.folder_path.as_deref(), Some("Projects/Launch"));

        // A second note document with the same text keeps it when the first changes.
        sqlx::query(
            "INSERT INTO session_documents (id, session_id, kind, body_format, body)
             SELECT 'copy', session_id, kind, body_format, body FROM session_documents
             WHERE id = ?",
        )
        .bind(&note.id)
        .execute(pool)
        .await
        .unwrap();
        append_to_note(pool, &note.id, "Follow up with **Ana**")
            .await
            .unwrap();
        let bodies: Vec<String> = sqlx::query_scalar(
            "SELECT body FROM session_documents WHERE session_id = ? ORDER BY id = 'copy'",
        )
        .bind(&note.id)
        .fetch_all(pool)
        .await
        .unwrap();
        assert_ne!(bodies[0], bodies[1]);
        sqlx::query("DELETE FROM session_documents WHERE id = 'copy'")
            .execute(pool)
            .await
            .unwrap();
        rename_note(pool, &note.id, "Launch plan").await.unwrap();
        assert!(create_folder(pool, "projects/Other").await.is_err());
        create_folder(pool, "Work").await.unwrap();
        sqlx::query("INSERT INTO session_extra_folders (session_id, folder_path) VALUES (?, 'Work'), (?, 'Projects')")
            .bind(&note.id)
            .bind(&note.id)
            .execute(pool)
            .await
            .unwrap();
        move_note(pool, &note.id, "Work").await.unwrap();
        let extra: Vec<String> =
            sqlx::query_scalar("SELECT folder_path FROM session_extra_folders")
                .fetch_all(pool)
                .await
                .unwrap();
        assert_eq!(extra, ["Projects"]);
        let moved = move_note(pool, &note.id, "").await.unwrap();
        assert_eq!(moved.folder_path, None);

        let meeting = crate::get_meeting(
            pool,
            crate::GetMeetingInput {
                meeting_id: note.id.clone(),
            },
        )
        .await
        .unwrap();
        assert_eq!(meeting.title, "Launch plan");
        assert_eq!(
            meeting.note.unwrap().markdown,
            "# Plan\n\n- Ship it\n\nFollow up with **Ana**"
        );
        assert!(
            move_note(pool, "missing", "").await.is_err(),
            "unknown notes are refused"
        );
    }
}
