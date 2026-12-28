use anlg_fs_sync_core::FsSyncCore;
use serde::{Deserialize, Serialize};
use specta::Type;
use sqlx::{SqliteConnection, SqlitePool};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct EnsureFolderCatalogRequest {
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct RenameFolderCatalogRequest {
    pub old_path: String,
    pub new_path: String,
    /// Joins the two when there is already a folder at `new_path`.
    pub merge: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct DeleteFolderCatalogRequest {
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct UpdateFolderInstructionsRequest {
    pub path: String,
    pub instructions: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct UpdateFolderWorkspaceRequest {
    pub path: String,
    pub workspace_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct UpdateFolderIconRequest {
    pub path: String,
    pub icon_json: String,
}

pub async fn ensure_folder_catalog(
    pool: &SqlitePool,
    request: EnsureFolderCatalogRequest,
) -> Result<(), String> {
    let mut transaction = pool
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(|error| error.to_string())?;

    for path in &request.paths {
        anlg_db_app::ensure_folder(&mut transaction, path)
            .await
            .map_err(|error| error.to_string())?;
    }

    transaction
        .commit()
        .await
        .map_err(|error| error.to_string())
}

/// Renames or moves the folder on disk and in the database, or in neither.
/// Joins the two when a folder is there, if `merge` allows it.
pub async fn rename_folder_catalog(
    pool: &SqlitePool,
    files: &FsSyncCore,
    request: RenameFolderCatalogRequest,
) -> Result<(), String> {
    let RenameFolderCatalogRequest {
        old_path,
        new_path,
        merge,
    } = request;
    let mut transaction = pool
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(|error| error.to_string())?;
    if !merge && folder_exists(&mut transaction, &new_path).await? {
        return Err("folder_target_exists".to_string());
    }

    let moved = files
        .move_folder(&old_path, &new_path)
        .map_err(|error| error.to_string())?;
    let written = async {
        for material in &moved.renamed_materials {
            anlg_db_app::rename_folder_attachment(
                &mut transaction,
                &material.folder_path,
                &material.from,
                &material.to,
            )
            .await?;
        }
        anlg_db_app::move_folder(&mut transaction, &old_path, &new_path).await?;
        anlg_db_app::ensure_folder(&mut transaction, &new_path).await?;
        transaction.commit().await
    }
    .await;
    written.map_err(|error: sqlx::Error| {
        moved.undo();
        error.to_string()
    })
}

async fn folder_exists(conn: &mut SqliteConnection, path: &str) -> Result<bool, String> {
    anlg_db_app::known_folder_paths(conn)
        .await
        .map(|paths| paths.contains(path))
        .map_err(|error| error.to_string())
}

/// Deletes the folder, its subfolders and their materials. The notes and tasks
/// in them stay, out of the folder.
pub async fn delete_folder_catalog(
    pool: &SqlitePool,
    files: &FsSyncCore,
    request: DeleteFolderCatalogRequest,
) -> Result<(), String> {
    let mut transaction = pool
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(|error| error.to_string())?;
    anlg_db_app::delete_folder(&mut transaction, &request.path)
        .await
        .map_err(|error| error.to_string())?;
    let left = anlg_db_app::known_folder_paths(&mut transaction)
        .await
        .map_err(|error| error.to_string())?;
    // A folder whose name only differs in case can have the same directory.
    if left
        .iter()
        .any(|other| files.is_inside(other, &request.path))
    {
        return transaction
            .commit()
            .await
            .map_err(|error| error.to_string());
    }
    let moved = files
        .empty_folder(&request.path)
        .map_err(|error| error.to_string())?;
    let written: Result<(), sqlx::Error> = transaction.commit().await;
    if let Err(error) = written {
        moved.undo();
        return Err(error.to_string());
    }
    // The folder is gone for the app; files left behind belong to nothing.
    if let Err(error) = files.delete_folder(&request.path) {
        tracing::warn!(%error, "a deleted folder's files could not be removed");
    }
    Ok(())
}

pub async fn update_folder_instructions(
    pool: &SqlitePool,
    request: UpdateFolderInstructionsRequest,
) -> Result<(), String> {
    let mut transaction = pool
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(|error| error.to_string())?;

    anlg_db_app::update_folder_instructions(&mut transaction, &request.path, &request.instructions)
        .await
        .map_err(|error| error.to_string())?;

    transaction
        .commit()
        .await
        .map_err(|error| error.to_string())
}

pub async fn update_folder_workspace(
    pool: &SqlitePool,
    request: UpdateFolderWorkspaceRequest,
) -> Result<(), String> {
    let mut transaction = pool
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(|error| error.to_string())?;

    anlg_db_app::update_folder_workspace(&mut transaction, &request.path, &request.workspace_id)
        .await
        .map_err(|error| error.to_string())?;

    transaction
        .commit()
        .await
        .map_err(|error| error.to_string())
}

pub async fn update_folder_icon(
    pool: &SqlitePool,
    request: UpdateFolderIconRequest,
) -> Result<(), String> {
    let mut transaction = pool
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(|error| error.to_string())?;

    anlg_db_app::ensure_folder(&mut transaction, &request.path)
        .await
        .map_err(|error| error.to_string())?;
    anlg_db_app::update_folder_icon(&mut transaction, &request.path, &request.icon_json)
        .await
        .map_err(|error| error.to_string())?;

    transaction
        .commit()
        .await
        .map_err(|error| error.to_string())
}
