//! The files kept in a folder, that the AI reads when it summarizes its notes.

use std::path::Path;

use anlg_db_core::Db;
use anlg_fs_sync_core::FsSyncCore;
use anlg_note_library::folder_materials::{
    CatalogFolderMaterialRequest, TombstoneFolderMaterialRequest, catalog_folder_material,
    tombstone_folder_material,
};
use anyhow::Context as _;

use super::files::mime_of;

#[derive(Clone, Debug, PartialEq, sqlx::FromRow)]
pub struct Material {
    pub id: String,
    pub filename: String,
    pub content_type: String,
    pub size_bytes: i64,
    pub relative_path: String,
}

pub async fn folder_materials(db: &Db, folder: &str) -> anyhow::Result<Vec<Material>> {
    Ok(sqlx::query_as(
        "SELECT id, filename, content_type, size_bytes, relative_path FROM folder_attachments
         WHERE folder_path = ? AND deleted_at IS NULL ORDER BY filename, id",
    )
    .bind(folder)
    .fetch_all(db.pool())
    .await?)
}

/// Copies a file into the folder.
pub async fn add_material(
    db: &Db,
    files: &FsSyncCore,
    folder: &str,
    file: &Path,
) -> anyhow::Result<()> {
    anyhow::ensure!(file.is_file(), "only files can be added");
    let name = file
        .file_name()
        .and_then(|name| name.to_str())
        .context("the file has no readable name")?;
    let copied = files.folder_attachment_copy(folder, file, name)?;
    let listed = catalog_folder_material(
        db.pool(),
        CatalogFolderMaterialRequest {
            folder_path: folder.to_owned(),
            attachment_id: copied.attachment_id.clone(),
            filename: name.to_owned(),
            content_type: mime_of(name),
            size_bytes: copied.size_bytes as i64,
            sha256: copied.sha256,
        },
    )
    .await;
    if let Err(error) = listed {
        if let Err(error) = files.folder_attachment_remove(folder, &copied.attachment_id) {
            tracing::warn!(%error, "could not take back a file");
        }
        anyhow::bail!(error);
    }
    Ok(())
}

/// Takes a file out of the folder, by where it says that it is.
pub async fn remove_material(
    db: &Db,
    files: &FsSyncCore,
    folder: &str,
    relative_path: &str,
) -> anyhow::Result<()> {
    let name = super::folders::name(relative_path).to_owned();
    let request = TombstoneFolderMaterialRequest {
        folder_path: folder.to_owned(),
        attachment_id: name.clone(),
    };
    tombstone_folder_material(db.pool(), request)
        .await
        .map_err(anyhow::Error::msg)?;
    files.folder_attachment_remove(folder, &name)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    #[test]
    fn a_folder_keeps_files_of_the_same_name_apart() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(&folder.path().join("app")).unwrap();
        let source = folder.path().join("plan.txt");
        std::fs::write(&source, "what we will do").unwrap();
        let files = store.files();
        store.block_on(|db| async move {
            for _ in 0..2 {
                add_material(&db, &files, "Work", &source).await.unwrap();
            }
            let kept = folder_materials(&db, "Work").await.unwrap();
            let names: Vec<_> = kept.iter().map(|it| it.filename.as_str()).collect();
            assert_eq!(names, ["plan.txt", "plan.txt"]);
            assert_ne!(kept[0].relative_path, kept[1].relative_path);
            assert_eq!(kept[0].size_bytes, 15);
            assert_eq!(files.folder_attachment_list("Work").unwrap().len(), 2);

            remove_material(&db, &files, "Work", &kept[0].relative_path)
                .await
                .unwrap();
            assert_eq!(folder_materials(&db, "Work").await.unwrap().len(), 1);
            assert_eq!(files.folder_attachment_list("Work").unwrap().len(), 1);
        });
    }
}
