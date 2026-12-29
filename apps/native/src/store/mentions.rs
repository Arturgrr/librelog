//! What a note can point to: other notes, people, organizations and folders.

use anlg_db_core::Db;

use super::{add_note_folder, folder_paths, load, load_contacts};
use crate::{editor::Mention, views::plain};

const MOST_TAGS: usize = 6;

fn mention(id: &str, kind: &str, label: &str) -> Option<Mention> {
    let label = label.trim();
    (!label.is_empty()).then(|| Mention {
        id: id.into(),
        kind: kind.into(),
        label: label.into(),
    })
}

/// The first of each list, then the second of each.
fn interleaved(lists: Vec<Vec<Mention>>) -> Vec<Mention> {
    let mut lists: Vec<_> = lists.into_iter().map(Vec::into_iter).collect();
    let mut all = Vec::new();
    loop {
        let before = all.len();
        all.extend(lists.iter_mut().filter_map(Iterator::next));
        if all.len() == before {
            return all;
        }
    }
}

/// What has the words in its name. `except` is the note they are for.
pub async fn suggest_mentions(db: &Db, query: &str, except: &str) -> anyhow::Result<Vec<Mention>> {
    let notes = load(db).await?.notes;
    let contacts = load_contacts(db).await?;
    let folders = folder_paths(db).await?;
    let query = plain(query.trim());
    let found = |list: Vec<Option<Mention>>| -> Vec<Mention> {
        let list = list.into_iter().flatten();
        list.filter(|it| plain(&it.label).contains(&query))
            .collect()
    };
    let notes = notes.iter().filter(|note| note.id != except);
    let (people, organizations) = (contacts.people.iter(), contacts.organizations.iter());
    Ok(interleaved(vec![
        found(
            notes
                .map(|it| mention(&it.id, "session", &it.title))
                .collect(),
        ),
        found(
            people
                .map(|it| mention(&it.id, "human", &it.name))
                .collect(),
        ),
        found(
            organizations
                .map(|it| mention(&it.id, "organization", &it.name))
                .collect(),
        ),
        found(
            folders
                .iter()
                .map(|path| mention(path, "folder", path))
                .collect(),
        ),
    ]))
}

/// The folders, written as tags.
pub async fn suggest_tags(db: &Db, query: &str) -> anyhow::Result<Vec<Mention>> {
    let wanted = anlg_db_app::folder_key(query);
    Ok(folder_paths(db)
        .await?
        .iter()
        .filter_map(|path| mention(path, "tag", &anlg_db_app::folder_key(path)))
        .filter(|tag| tag.label.contains(&wanted))
        .take(MOST_TAGS)
        .collect())
}

/// Puts the note where a `#tag` says, making the folder when there is none.
pub async fn file_by_tag(db: &Db, note: &str, tag: &str) -> anyhow::Result<()> {
    let folders = folder_paths(db).await?.into_iter().collect();
    let Some(folder) = anlg_db_app::folder_for_tag(&folders, tag) else {
        return Ok(());
    };
    let filed: Vec<String> = sqlx::query_scalar(
        "SELECT folder_path FROM sessions WHERE id = ?1
         UNION ALL SELECT folder_path FROM session_extra_folders WHERE session_id = ?1",
    )
    .bind(note)
    .fetch_all(db.pool())
    .await?;
    if filed.iter().any(|path| super::is_under(path, &folder)) {
        return Ok(());
    }
    add_note_folder(db, note, &folder).await
}

/// The folder a `#tag` names.
pub async fn folder_of_tag(db: &Db, tag: &str) -> anyhow::Result<Option<String>> {
    let key = anlg_db_app::folder_key(tag);
    let folders = folder_paths(db).await?;
    Ok(folders
        .into_iter()
        .find(|path| anlg_db_app::folder_key(path) == key))
}
