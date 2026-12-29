use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use anlg_db_core::Db;
use anlg_fs_sync_core::FsSyncCore;
use anlg_note_library::attachments::{CatalogNoteAttachmentRequest, catalog_note_attachment};
use anyhow::Context as _;

/// Where the files of a note are, by the id its text uses for them.
pub type NoteFiles = HashMap<String, PathBuf>;

#[derive(Clone, Debug, PartialEq)]
pub enum NewFile {
    Stored(PathBuf),
    /// A picture that was copied from somewhere, with the ending of its name.
    Picture(Vec<u8>, &'static str),
}

#[derive(Clone, Debug, PartialEq)]
pub struct AddedFile {
    pub id: String,
    pub path: PathBuf,
    pub name: String,
    pub mime: String,
    pub size: u64,
}

/// Reads the disk, so not while drawing.
pub fn load_files(files: &FsSyncCore, note: &str) -> anyhow::Result<NoteFiles> {
    Ok(files
        .attachment_list(note)?
        .into_iter()
        .map(|file| (file.attachment_id, file.path.into()))
        .collect())
}

/// Copies a file into the note's folder. The text of the note is what shows it.
pub async fn add_file(
    db: &Db,
    files: &FsSyncCore,
    note: &str,
    file: NewFile,
) -> anyhow::Result<AddedFile> {
    let (copied, name) = match &file {
        NewFile::Stored(path) => {
            anyhow::ensure!(path.is_file(), "only files can be added");
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .context("the file has no readable name")?;
            (files.attachment_copy(note, path, name)?, name.to_owned())
        }
        NewFile::Picture(bytes, ending) => {
            let copy = tempfile::NamedTempFile::new()?;
            std::fs::write(copy.path(), bytes)?;
            let name = format!("image.{ending}");
            (files.attachment_copy(note, copy.path(), &name)?, name)
        }
    };
    let mime = mime_of(&name);
    let listed = catalog_note_attachment(
        db.pool(),
        CatalogNoteAttachmentRequest {
            session_id: note.to_owned(),
            attachment_id: copied.attachment_id.clone(),
            filename: name.clone(),
            content_type: mime.clone(),
            size_bytes: copied.size_bytes as i64,
            sha256: copied.sha256,
        },
    )
    .await;
    if let Err(error) = listed {
        if let Err(error) = files.attachment_remove(note, &copied.attachment_id) {
            tracing::warn!(%error, "could not take back a file");
        }
        anyhow::bail!(error);
    }
    Ok(AddedFile {
        id: copied.attachment_id,
        path: copied.path.into(),
        name,
        mime,
        size: copied.size_bytes,
    })
}

pub(super) fn mime_of(name: &str) -> String {
    mime_guess::from_path(Path::new(name))
        .first()
        .map(|mime| mime.essence_str().to_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{Store, create_note};

    #[test]
    fn a_file_is_copied_and_listed_and_equal_names_do_not_clash() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        let files = store.files();
        let source = folder.path().join("Plan.pdf");
        std::fs::write(&source, "plan").unwrap();
        store.block_on(|db| async move {
            let note = create_note(&db, "").await.unwrap();
            let first = add_file(&db, &files, &note, NewFile::Stored(source.clone()))
                .await
                .unwrap();
            let second = add_file(&db, &files, &note, NewFile::Stored(source.clone()))
                .await
                .unwrap();
            assert_eq!((first.mime.as_str(), first.size), ("application/pdf", 4));
            assert_ne!(first.id, second.id);
            assert!(source.exists());
            let listed = load_files(&files, &note).unwrap();
            assert_eq!(listed.len(), 2);
            assert_eq!(std::fs::read(&listed[&second.id]).unwrap(), b"plan");
            let rows: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM session_attachments WHERE session_id = ?")
                    .bind(&note)
                    .fetch_one(db.pool())
                    .await
                    .unwrap();
            assert_eq!(rows, 2);
        });
    }

    #[test]
    fn a_file_of_a_note_that_is_gone_leaves_nothing_behind() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        let files = store.files();
        let nobody = uuid::Uuid::new_v4().to_string();
        store.block_on(|db| async move {
            let picture = NewFile::Picture(vec![1, 2, 3], "png");
            assert!(add_file(&db, &files, &nobody, picture).await.is_err());
            assert!(load_files(&files, &nobody).unwrap().is_empty());
        });
    }
}
