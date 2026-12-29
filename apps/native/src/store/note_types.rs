use anlg_db_core::Db;
use anyhow::Context as _;
use sqlx::SqliteConnection;

use super::now;

/// A type of notes, or a subtype when it has a `parent`.
#[derive(Clone, Debug, Default, PartialEq, sqlx::FromRow)]
pub struct NoteType {
    pub id: String,
    /// Empty for a type.
    pub parent: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NoteTypes {
    pub list: Vec<NoteType>,
    /// The type and the subtype of a note, empty when it has none.
    pub chosen: (String, String),
}

impl NoteTypes {
    /// The subtypes of a type, or the types themselves.
    pub fn under(&self, parent: &str) -> impl Iterator<Item = &NoteType> {
        self.list.iter().filter(move |it| it.parent == parent)
    }

    pub fn find(&self, id: &str) -> Option<&NoteType> {
        self.list.iter().find(|it| it.id == id)
    }
}

pub fn same_name(one: &str, other: &str) -> bool {
    one.trim().to_lowercase() == other.trim().to_lowercase()
}

const LIST: &str = "SELECT id, parent_id AS parent, name FROM note_types
     WHERE deleted_at IS NULL AND (parent_id = '' OR parent_id IN (
       SELECT id FROM note_types WHERE parent_id = '' AND deleted_at IS NULL))
     ORDER BY sort_order, created_at, id";

/// Every type, and the ones of a note.
pub async fn load_note_types(db: &Db, note: Option<&str>) -> anyhow::Result<NoteTypes> {
    let list: Vec<NoteType> = sqlx::query_as(LIST).fetch_all(db.pool()).await?;
    let mut types = NoteTypes {
        list,
        chosen: Default::default(),
    };
    if let Some(note) = note {
        let chosen: Option<(String, String)> =
            sqlx::query_as("SELECT note_type_id, note_subtype_id FROM sessions WHERE id = ?")
                .bind(note)
                .fetch_optional(db.pool())
                .await?;
        let (kind, sub) = chosen.unwrap_or_default();
        let is = |id: &str, parent: &str| types.find(id).is_some_and(|it| it.parent == parent);
        if is(&kind, "") {
            let sub = Some(sub).filter(|sub| is(sub, &kind)).unwrap_or_default();
            types.chosen = (kind, sub);
        }
    }
    Ok(types)
}

async fn find(connection: &mut SqliteConnection, id: &str) -> anyhow::Result<NoteType> {
    sqlx::query_as(
        "SELECT id, parent_id AS parent, name FROM note_types WHERE id = ? AND deleted_at IS NULL",
    )
    .bind(id)
    .fetch_optional(connection)
    .await?
    .context("the note type is gone")
}

async fn siblings(
    connection: &mut SqliteConnection,
    parent: &str,
) -> anyhow::Result<Vec<(String, String, i64)>> {
    Ok(sqlx::query_as(
        "SELECT id, name, sort_order FROM note_types WHERE parent_id = ? AND deleted_at IS NULL",
    )
    .bind(parent)
    .fetch_all(connection)
    .await?)
}

/// Makes a type, or gives back the one that has the name.
pub async fn create_note_type(db: &Db, parent: &str, name: &str) -> anyhow::Result<String> {
    let name = name.trim();
    anyhow::ensure!(!name.is_empty(), "a note type needs a name");
    let mut transaction = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    if !parent.is_empty() {
        let parent = find(&mut transaction, parent).await?;
        anyhow::ensure!(parent.parent.is_empty(), "a subtype has no subtypes");
    }
    let siblings = siblings(&mut transaction, parent).await?;
    if let Some((id, ..)) = siblings.iter().find(|(_, it, _)| same_name(it, name)) {
        return Ok(id.clone());
    }
    let id = uuid::Uuid::new_v4().to_string();
    let last = siblings.iter().map(|(.., order)| *order).max();
    sqlx::query(
        "INSERT INTO note_types (id, parent_id, name, sort_order, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
    )
    .bind(&id)
    .bind(parent)
    .bind(name)
    .bind(last.map_or(0, |last| last + 1))
    .bind(now())
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await?;
    Ok(id)
}

pub async fn rename_note_type(db: &Db, id: &str, name: &str) -> anyhow::Result<()> {
    let name = name.trim();
    anyhow::ensure!(!name.is_empty(), "a note type needs a name");
    let mut transaction = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    let parent = find(&mut transaction, id).await?.parent;
    let siblings = siblings(&mut transaction, &parent).await?;
    let taken = siblings
        .iter()
        .any(|(other, it, _)| other != id && same_name(it, name));
    anyhow::ensure!(!taken, "another note type has this name");
    sqlx::query("UPDATE note_types SET name = ?, updated_at = ? WHERE id = ?")
        .bind(name)
        .bind(now())
        .bind(id)
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await?;
    Ok(())
}

/// The notes keep the id, which stands for no type from then on.
pub async fn delete_note_type(db: &Db, id: &str) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE note_types SET deleted_at = ?1, updated_at = ?1
         WHERE (id = ?2 OR parent_id = ?2) AND deleted_at IS NULL",
    )
    .bind(now())
    .bind(id)
    .execute(db.pool())
    .await?;
    Ok(())
}

/// Gives a note a type and a subtype of it. An empty one takes it away.
pub async fn set_note_type(db: &Db, note: &str, kind: &str, sub: &str) -> anyhow::Result<()> {
    let mut transaction = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    let sub = if kind.is_empty() { "" } else { sub };
    if !kind.is_empty() {
        let kind = find(&mut transaction, kind).await?;
        anyhow::ensure!(kind.parent.is_empty(), "a subtype is not a type");
    }
    if !sub.is_empty() {
        let sub = find(&mut transaction, sub).await?;
        anyhow::ensure!(sub.parent == kind, "the subtype is of another type");
    }
    sqlx::query(
        "UPDATE sessions SET note_type_id = ?, note_subtype_id = ?, updated_at = ?
         WHERE id = ? AND deleted_at IS NULL",
    )
    .bind(kind)
    .bind(sub)
    .bind(now())
    .bind(note)
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    #[test]
    fn a_note_keeps_its_type_until_it_is_deleted() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        store.block_on(|db| async move {
            sqlx::raw_sql("INSERT INTO sessions (id, title) VALUES ('n', 'Note')")
                .execute(db.pool())
                .await
                .unwrap();
            let class = create_note_type(&db, "", " Class ").await.unwrap();
            assert_eq!(create_note_type(&db, "", "class").await.unwrap(), class);
            let client = create_note_type(&db, "", "Client").await.unwrap();
            let maths = create_note_type(&db, &class, "Maths").await.unwrap();
            assert!(create_note_type(&db, &maths, "Deeper").await.is_err());
            assert!(rename_note_type(&db, &client, "CLASS").await.is_err());
            rename_note_type(&db, &class, "Lesson").await.unwrap();

            assert!(set_note_type(&db, "n", &client, &maths).await.is_err());
            set_note_type(&db, "n", &class, &maths).await.unwrap();
            let types = load_note_types(&db, Some("n")).await.unwrap();
            assert_eq!(types.chosen, (class.clone(), maths.clone()));
            let names: Vec<_> = types.under("").map(|it| &it.name).collect();
            assert_eq!(names, ["Lesson", "Client"]);

            delete_note_type(&db, &class).await.unwrap();
            let types = load_note_types(&db, Some("n")).await.unwrap();
            assert_eq!(types.chosen, Default::default());
            assert_eq!(types.list.len(), 1);
        });
    }
}
