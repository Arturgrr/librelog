use serde::{Deserialize, Serialize};
use specta::Type;
use sqlx::SqlitePool;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct CatalogNoteAttachmentRequest {
    pub session_id: String,
    pub attachment_id: String,
    pub filename: String,
    pub content_type: String,
    pub size_bytes: i64,
    pub sha256: String,
}

pub async fn catalog_note_attachment(
    pool: &SqlitePool,
    request: CatalogNoteAttachmentRequest,
) -> Result<(), String> {
    let relative_path = format!("attachments/{}", request.attachment_id);
    let metadata_id = uuid::Uuid::new_v4().to_string();
    let delete_job_id = uuid::Uuid::new_v4().to_string();
    let upload_job_id = uuid::Uuid::new_v4().to_string();

    let mut transaction = pool
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(|error| error.to_string())?;

    anlg_db_app::enqueue_replaced_attachment_delete_by_path(
        &mut transaction,
        &delete_job_id,
        &request.session_id,
        &relative_path,
        &request.sha256,
        request.size_bytes,
    )
    .await
    .map_err(|error| error.to_string())?;

    let updated = anlg_db_app::update_note_attachment(
        &mut transaction,
        &request.filename,
        &request.content_type,
        request.size_bytes,
        &request.sha256,
        &request.attachment_id,
        &request.session_id,
        &relative_path,
    )
    .await
    .map_err(|error| error.to_string())?;

    let inserted = anlg_db_app::insert_note_attachment(
        &mut transaction,
        &metadata_id,
        &request.filename,
        &relative_path,
        &request.content_type,
        request.size_bytes,
        &request.sha256,
        &request.attachment_id,
        &request.session_id,
    )
    .await
    .map_err(|error| error.to_string())?;

    let local_state = anlg_db_app::upsert_attachment_local_state_by_path(
        &mut transaction,
        &request.session_id,
        &relative_path,
    )
    .await
    .map_err(|error| error.to_string())?;
    if local_state != 1 {
        let _ = transaction.rollback().await;
        return Err(format!(
            "transaction statement 3 affected {local_state} rows; expected 1"
        ));
    }

    anlg_db_app::enqueue_attachment_upload_by_path(
        &mut transaction,
        &upload_job_id,
        &request.session_id,
        &relative_path,
    )
    .await
    .map_err(|error| error.to_string())?;

    transaction
        .commit()
        .await
        .map_err(|error| error.to_string())?;

    if updated + inserted != 1 {
        return Err("attachment session is unavailable".to_string());
    }
    Ok(())
}
