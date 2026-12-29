use std::collections::{BTreeSet, HashMap};

use anlg_db_core::Db;
use anlg_fs_sync_core::{FsSyncCore, path::normalize_folder_path};
use anlg_note_library::folder_catalog::{
    DeleteFolderCatalogRequest, RenameFolderCatalogRequest, UpdateFolderIconRequest,
    delete_folder_catalog, rename_folder_catalog, update_folder_icon,
};
use anyhow::Context as _;

use super::{Settings, TemplateIcon, is_under, now, paths, set_settings};

/// Not a table: comes before the note that was put in a folder.
const FILED: &str = "filed:";
/// The folder that the watched recordings go to.
const WATCHED: &str = "watched_folder_destination";

/// What a folder has before its icon is chosen, by the database and by the apps.
const USUAL_COLORS: [&str; 2] = ["#9ca3af", "#808080"];

/// How folders are ordered: by their names at each level, whatever their case.
pub fn sort_key(path: &str) -> Vec<String> {
    path.split('/').map(str::to_lowercase).collect()
}

pub fn name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

pub fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(parent, _)| parent)
}

pub fn inside(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.to_owned()
    } else {
        format!("{parent}/{name}")
    }
}

/// The path of a folder as someone writes it, or nothing when it names none.
pub fn typed_path(text: &str) -> Option<String> {
    let parts: Vec<_> = text
        .trim()
        .trim_start_matches('#')
        .split('/')
        .map(str::trim)
        .collect();
    normalize_folder_path(&parts.join("/"))
        .ok()
        .filter(|path| !path.is_empty())
}

/// Where a folder goes when it is dropped on `parent`, or on the top level when
/// that is empty. Nothing when it can't go there or already is.
pub fn drop_target(dragged: &str, parent: &str) -> Option<String> {
    if !parent.is_empty() && is_under(parent, dragged) {
        return None;
    }
    let target = inside(parent, name(dragged));
    (target != dragged).then_some(target)
}

/// The folder already where another would go. A name that only differs in case
/// is the same folder on most disks.
pub fn in_the_way<'a>(folders: &'a [String], from: &str, to: &str) -> Option<&'a str> {
    let wanted = to.to_lowercase();
    folders
        .iter()
        .find(|folder| *folder == to)
        .or_else(|| {
            folders
                .iter()
                .find(|folder| *folder != from && folder.to_lowercase() == wanted)
        })
        .map(String::as_str)
}

/// `path` after the folder `from` went to `to`; nothing when it was deleted.
pub fn moved(path: &str, from: &str, to: Option<&str>) -> Option<String> {
    if !is_under(path, from) {
        return Some(path.to_owned());
    }
    to.map(|to| format!("{to}{}", &path[from.len()..]))
}

/// Makes the folder and the ones above it, and returns its path as the folders
/// already there are written.
pub(super) async fn ensure(
    conn: &mut sqlx::SqliteConnection,
    path: &str,
) -> anyhow::Result<String> {
    let path = anlg_db_app::folder_as_written(conn, path).await?;
    anlg_db_app::ensure_folder(conn, &path).await?;
    Ok(path)
}

pub async fn create_folder(db: &Db, files: &FsSyncCore, path: &str) -> anyhow::Result<String> {
    let mut transaction = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    let path = ensure(&mut transaction, path).await?;
    transaction.commit().await?;
    files.create_folder(&path)?;
    Ok(path)
}

/// Moves or renames the folder with everything in it. `join` allows it to go
/// into a folder that is already there.
pub async fn move_folder(
    db: &Db,
    files: &FsSyncCore,
    from: &str,
    to: &str,
    join: bool,
) -> anyhow::Result<()> {
    let request = RenameFolderCatalogRequest {
        old_path: from.to_owned(),
        new_path: to.to_owned(),
        merge: join,
    };
    rename_folder_catalog(db.pool(), files, request)
        .await
        .map_err(anyhow::Error::msg)?;
    follow(db, from, Some(to)).await;
    Ok(())
}

/// Deletes the folder and its subfolders. The notes and tasks in them stay.
pub async fn delete_folder(db: &Db, files: &FsSyncCore, path: &str) -> anyhow::Result<()> {
    let request = DeleteFolderCatalogRequest {
        path: path.to_owned(),
    };
    delete_folder_catalog(db.pool(), files, request)
        .await
        .map_err(anyhow::Error::msg)?;
    follow(db, path, None).await;
    Ok(())
}

/// What the settings and the automations say of a folder that is elsewhere now.
async fn follow(db: &Db, from: &str, to: Option<&str>) {
    let followed = async {
        let watched = Settings::load(db).await?.text(WATCHED);
        if is_under(&watched, from) {
            let path = moved(&watched, from, to).unwrap_or_default();
            set_settings(db, [(WATCHED.into(), path.into())]).await?;
        }
        super::workflows::follow_folder(db, from, to).await
    };
    if let Err(error) = followed.await {
        tracing::error!(%error, "the automations keep the old folder");
    }
}

/// Something was put in a folder or taken out of one. SQLite says nothing of what
/// changes in a table `WITHOUT ROWID`.
pub(crate) fn tell(db: &Db) {
    db.change_notifier()
        .notify_external_change(&["item_folders".into(), "session_extra_folders".into()]);
}

/// Says that the note was put in a folder, for what waits for that.
pub fn tell_filed(db: &Db, note: &str) {
    db.change_notifier()
        .notify_external_change(&[format!("{FILED}{note}")]);
}

/// The note that a change says was put in a folder.
pub fn just_filed(table: &str) -> Option<&str> {
    table.strip_prefix(FILED)
}

/// Makes `path` the main folder of the note.
pub async fn move_note(db: &Db, note_id: &str, path: &str) -> anyhow::Result<()> {
    let mut transaction = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    let path = ensure(&mut transaction, path).await?;
    let moved = sqlx::query(
        "UPDATE sessions SET folder_path = ?, updated_at = ? WHERE id = ? AND deleted_at IS NULL",
    )
    .bind(&path)
    .bind(now())
    .bind(note_id)
    .execute(&mut *transaction)
    .await?;
    anyhow::ensure!(moved.rows_affected() == 1, "the note is gone");
    sqlx::query("DELETE FROM session_extra_folders WHERE session_id = ? AND folder_path = ?")
        .bind(note_id)
        .bind(&path)
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await?;
    tell(db);
    Ok(())
}

/// The title of a note, the folders it is in and every folder there is.
pub async fn filed(
    db: &Db,
    note_id: &str,
) -> anyhow::Result<(String, Vec<String>, BTreeSet<String>)> {
    let (title, main): (String, String) = sqlx::query_as(
        "SELECT title, folder_path FROM sessions WHERE id = ? AND deleted_at IS NULL",
    )
    .bind(note_id)
    .fetch_optional(db.pool())
    .await?
    .context("the note is gone")?;
    let more: Vec<String> = sqlx::query_scalar(
        "SELECT folder_path FROM session_extra_folders WHERE session_id = ? ORDER BY 1",
    )
    .bind(note_id)
    .fetch_all(db.pool())
    .await?;
    let current = std::iter::once(main).chain(more);
    let current = current.filter(|path| !path.is_empty()).collect();
    let every = anlg_db_app::list_folder_paths(db.pool()).await?;
    Ok((title, current, every.into_iter().collect()))
}

/// Puts the note in one more folder. A note in none gets it as its main one.
pub async fn add_note_folder(db: &Db, note_id: &str, path: &str) -> anyhow::Result<()> {
    let mut transaction = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    let path = ensure(&mut transaction, path).await?;
    let main: String =
        sqlx::query_scalar("SELECT folder_path FROM sessions WHERE id = ? AND deleted_at IS NULL")
            .bind(note_id)
            .fetch_optional(&mut *transaction)
            .await?
            .context("the note is gone")?;
    if main.is_empty() {
        sqlx::query("UPDATE sessions SET folder_path = ?, updated_at = ? WHERE id = ?")
            .bind(&path)
            .bind(now())
            .bind(note_id)
            .execute(&mut *transaction)
            .await?;
    } else if main != path {
        anlg_db_app::add_session_extra_folder(&mut transaction, note_id, &path).await?;
    }
    transaction.commit().await?;
    tell(db);
    tell_filed(db, note_id);
    Ok(())
}

/// Takes the note out of the folder; the next one it is in becomes its main.
pub async fn remove_note_folder(db: &Db, note_id: &str, path: &str) -> anyhow::Result<()> {
    let mut transaction = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    sqlx::query("DELETE FROM session_extra_folders WHERE session_id = ? AND folder_path = ?")
        .bind(note_id)
        .bind(path)
        .execute(&mut *transaction)
        .await?;
    sqlx::query(
        "UPDATE sessions SET updated_at = ?1, folder_path = COALESCE((
           SELECT MIN(folder_path) FROM session_extra_folders WHERE session_id = ?2), '')
         WHERE id = ?2 AND folder_path = ?3",
    )
    .bind(now())
    .bind(note_id)
    .bind(path)
    .execute(&mut *transaction)
    .await?;
    sqlx::query(
        "DELETE FROM session_extra_folders WHERE session_id = ?1
           AND folder_path = (SELECT folder_path FROM sessions WHERE id = ?1)",
    )
    .bind(note_id)
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await?;
    tell(db);
    Ok(())
}

pub async fn folder_paths(db: &Db) -> anyhow::Result<Vec<String>> {
    let paths = sqlx::query_scalar(
        "SELECT path FROM folders WHERE deleted_at IS NULL ORDER BY path COLLATE NOCASE",
    );
    Ok(paths.fetch_all(db.pool()).await?)
}

pub async fn folder_instructions(db: &Db, path: &str) -> anyhow::Result<String> {
    let instructions = sqlx::query_scalar(
        "SELECT instructions FROM folders WHERE path = ? AND deleted_at IS NULL",
    )
    .bind(path)
    .fetch_optional(db.pool())
    .await?;
    Ok(instructions.unwrap_or_default())
}

pub async fn set_folder_instructions(db: &Db, path: &str, text: &str) -> anyhow::Result<()> {
    let mut transaction = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    anlg_db_app::ensure_folder(&mut transaction, path).await?;
    anlg_db_app::update_folder_instructions(&mut transaction, path, text).await?;
    transaction.commit().await?;
    Ok(())
}

/// The icons that the person chose. A folder with the usual one isn't here.
pub(super) async fn icons(db: &Db) -> anyhow::Result<HashMap<String, TemplateIcon>> {
    let rows: Vec<(String, String)> =
        sqlx::query_as("SELECT path, icon_json FROM folders WHERE deleted_at IS NULL")
            .fetch_all(db.pool())
            .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(path, icon)| Some((path, icon_of(&icon)?)))
        .collect())
}

/// Older versions kept the icon as a text inside of a text.
fn icon_of(stored: &str) -> Option<TemplateIcon> {
    let mut value = serde_json::Value::String(stored.to_owned());
    for _ in 0..3 {
        let Some(text) = value.as_str() else { break };
        value = serde_json::from_str(text).ok()?;
    }
    TemplateIcon::known(value).filter(|icon| !is_usual(icon))
}

fn is_usual(icon: &TemplateIcon) -> bool {
    matches!(icon, TemplateIcon::Icon { value, color }
        if value == "folder" && USUAL_COLORS.contains(&color.as_str()))
}

pub async fn set_folder_icon(db: &Db, path: &str, icon: &TemplateIcon) -> anyhow::Result<()> {
    let request = UpdateFolderIconRequest {
        path: path.to_owned(),
        icon_json: serde_json::to_string(icon)?,
    };
    update_folder_icon(db.pool(), request)
        .await
        .map_err(anyhow::Error::msg)
}

/// What a folder gives to its notes: the folders they start in too, and the
/// template of their summaries.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FolderDefaults {
    pub path: String,
    pub folders: Vec<String>,
    pub template: String,
}

/// Only the folders that give something.
pub async fn folders_with_defaults(db: &Db) -> anyhow::Result<Vec<FolderDefaults>> {
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT path, default_folders_json, default_template_id FROM folders
         WHERE deleted_at IS NULL AND (default_folders_json <> '[]' OR default_template_id <> '')
         ORDER BY path",
    )
    .fetch_all(db.pool())
    .await?;
    Ok(rows
        .into_iter()
        .map(|(path, folders, template)| FolderDefaults {
            path,
            folders: paths(&folders),
            template,
        })
        .collect())
}

pub async fn folder_defaults(db: &Db, path: &str) -> anyhow::Result<FolderDefaults> {
    let given = folders_with_defaults(db).await?;
    Ok(given
        .into_iter()
        .find(|folder| folder.path == path)
        .unwrap_or_else(|| FolderDefaults {
            path: path.to_owned(),
            ..Default::default()
        }))
}

pub async fn set_folder_defaults(db: &Db, given: &FolderDefaults) -> anyhow::Result<()> {
    let mut transaction = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    anlg_db_app::ensure_folder(&mut transaction, &given.path).await?;
    sqlx::query(
        "UPDATE folders SET default_folders_json = ?, default_template_id = ?, updated_at = ?
         WHERE path = ? AND deleted_at IS NULL",
    )
    .bind(serde_json::to_string(&given.folders)?)
    .bind(&given.template)
    .bind(now())
    .bind(&given.path)
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await?;
    Ok(())
}

/// Puts a new note in the folders that its own, and the ones above, give.
pub(super) async fn add_default_folders(db: &Db, note: &str, path: &str) -> anyhow::Result<()> {
    let given: BTreeSet<String> = folders_with_defaults(db)
        .await?
        .into_iter()
        .filter(|folder| is_under(path, &folder.path))
        .flat_map(|folder| folder.folders)
        .filter(|folder| !is_under(path, folder))
        .collect();
    for folder in given {
        add_note_folder(db, note, &folder).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{Store, create_note, load};

    #[test]
    fn a_folder_is_dropped_anywhere_but_in_itself_or_where_it_is() {
        assert_eq!(drop_target("a/b", "c").as_deref(), Some("c/b"));
        assert_eq!(drop_target("a/b", "").as_deref(), Some("b"));
        assert_eq!(drop_target("a", "ab").as_deref(), Some("ab/a"));
        for parent in ["a", "a/b", "a/b/c"] {
            assert_eq!(drop_target("a/b", parent), None, "{parent}");
        }
        assert_eq!(drop_target("a", ""), None);
    }

    #[test]
    fn a_name_that_only_differs_in_case_is_the_same_folder() {
        let folders = ["Work", "home", "Home/a"].map(String::from);
        assert_eq!(in_the_way(&folders, "x", "work"), Some("Work"));
        assert_eq!(in_the_way(&folders, "Work", "work"), None);
        assert_eq!(in_the_way(&folders, "x", "home"), Some("home"));
        assert_eq!(in_the_way(&folders, "x", "a"), None);
    }

    #[test]
    fn an_icon_is_kept_when_it_isn_t_the_usual_one() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        let icon = TemplateIcon::Emoji {
            value: "🚀".into()
        };
        assert_eq!(
            icon_of(r#""{\"type\":\"emoji\",\"value\":\"🚀\"}""#),
            Some(icon.clone())
        );
        assert_eq!(icon_of("nothing"), None);
        store.block_on(|db| async move {
            set_folder_icon(&db, "Work/Launch", &icon).await.unwrap();
            let icons = load(&db).await.unwrap().folder_icons;
            assert_eq!(icons, [("Work/Launch".to_owned(), icon)].into());
        });
    }

    #[test]
    fn a_new_note_starts_in_what_its_folder_and_the_ones_above_give() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        store.block_on(|db| async move {
            for (path, folders) in [("Work", vec!["All"]), ("Work/A", vec!["Home", "Work"])] {
                let given = FolderDefaults {
                    path: path.into(),
                    folders: folders.into_iter().map(String::from).collect(),
                    template: String::new(),
                };
                set_folder_defaults(&db, &given).await.unwrap();
            }
            create_note(&db, "Work/A").await.unwrap();
            assert_eq!(
                load(&db).await.unwrap().notes[0].folders,
                ["Work/A", "All", "Home"]
            );
            create_note(&db, "Home").await.unwrap();
            assert_eq!(load(&db).await.unwrap().notes[0].folders, ["Home"]);
        });
    }

    #[test]
    fn what_was_in_a_folder_follows_it() {
        assert_eq!(moved("a/b", "a", Some("c/a")).as_deref(), Some("c/a/b"));
        assert_eq!(moved("ab", "a", None).as_deref(), Some("ab"));
        assert_eq!(moved("a/b", "a", None), None);
    }

    #[test]
    fn a_typed_path_is_one_a_folder_can_have() {
        assert_eq!(typed_path(" #Work / a ").as_deref(), Some("Work/a"));
        for text in ["", " / ", "a//b", "../a", "#"] {
            assert_eq!(typed_path(text), None, "{text}");
        }
    }

    #[test]
    fn notes_go_along_with_a_folder_and_outlive_it() {
        let profile = tempfile::tempdir().unwrap();
        let store = Store::open(profile.path()).unwrap();
        let files = store.files();
        store.block_on(|db| async move {
            let id = create_note(&db, "work/a").await.unwrap();
            add_note_folder(&db, &id, "home").await.unwrap();
            assert_eq!(
                create_folder(&db, &files, "Home/b").await.unwrap(),
                "home/b"
            );
            assert!(profile.path().join("sessions/home/b").is_dir());
            assert!(
                move_folder(&db, &files, "work/a", "home", false)
                    .await
                    .is_err()
            );
            move_folder(&db, &files, "work", "home/work", false)
                .await
                .unwrap();
            let contents = load(&db).await.unwrap();
            assert_eq!(contents.notes[0].folders, ["home/work/a", "home"]);
            assert_eq!(
                contents.folders,
                ["home", "home/b", "home/work", "home/work/a"]
            );

            delete_folder(&db, &files, "home/work").await.unwrap();
            let contents = load(&db).await.unwrap();
            assert_eq!(contents.notes[0].folders, ["home"]);
            assert_eq!(contents.folders, ["home", "home/b"]);
            delete_folder(&db, &files, "home").await.unwrap();
            let contents = load(&db).await.unwrap();
            assert!(contents.notes[0].folders.is_empty() && contents.folders.is_empty());
            assert!(!profile.path().join("sessions/home").exists());
        });
    }

    #[test]
    fn a_note_always_has_a_main_folder_while_it_is_in_one() {
        let profile = tempfile::tempdir().unwrap();
        let store = Store::open(profile.path()).unwrap();
        store.block_on(|db| async move {
            let id = create_note(&db, "").await.unwrap();
            let folders = async || load(&db).await.unwrap().notes.remove(0).folders;
            for path in ["b", "a", "c"] {
                add_note_folder(&db, &id, path).await.unwrap();
            }
            assert_eq!(folders().await, ["b", "a", "c"]);
            remove_note_folder(&db, &id, "b").await.unwrap();
            assert_eq!(folders().await, ["a", "c"]);
            move_note(&db, &id, "c").await.unwrap();
            assert_eq!(folders().await, ["c"]);
            remove_note_folder(&db, &id, "c").await.unwrap();
            assert!(folders().await.is_empty());
        });
    }

    #[test]
    fn the_app_hears_of_what_goes_in_a_folder() {
        let profile = tempfile::tempdir().unwrap();
        let store = Store::open(profile.path()).unwrap();
        let mut changes = store.changes();
        store.block_on(|db| async move {
            for adds in [true, false] {
                if adds {
                    crate::store::add_dictation_folder(&db, "one", "Work")
                        .await
                        .unwrap();
                } else {
                    crate::store::remove_dictation_folder(&db, "one", "Work")
                        .await
                        .unwrap();
                }
                while !changes.recv().await.unwrap().contains("item_folders") {}
            }
        });
    }
}
