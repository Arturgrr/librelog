use sqlx::SqlitePool;

pub use anlg_note_library::attachments::{
    CatalogNoteAttachmentRequest, CatalogSessionAudioRequest, SessionAudioRequest,
    catalog_note_attachment, catalog_session_audio, tombstone_session_audio,
};

pub async fn mark_session_audio_transcription_complete(
    pool: &SqlitePool,
    request: SessionAudioRequest,
) -> Result<(), String> {
    let mut transaction = pool
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(|error| error.to_string())?;

    anlg_db_app::mark_session_audio_transcription_complete(&mut transaction, &request.session_id)
        .await
        .map_err(|error| error.to_string())?;

    transaction
        .commit()
        .await
        .map_err(|error| error.to_string())
}

pub async fn mark_session_audio_absent(
    pool: &SqlitePool,
    request: SessionAudioRequest,
) -> Result<(), String> {
    anlg_db_app::mark_session_audio_absent(pool, &request.session_id)
        .await
        .map_err(|error| error.to_string())
}
