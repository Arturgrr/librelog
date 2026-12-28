use sqlx::SqliteConnection;

#[derive(Clone, Copy)]
pub struct PendingAutoEnhanceMatch<'a> {
    pub pending_setting_id: &'a str,
    pub generation: &'a str,
    pub expected_body: &'a str,
    pub expected_body_format: &'a str,
}

pub struct GeneratedSummaryBodyUpdate<'a> {
    pub note_id: &'a str,
    pub session_id: &'a str,
    pub current_body: &'a str,
    pub current_body_format: &'a str,
    pub next_body: &'a str,
    pub updated_at: &'a str,
    pub pending_auto_enhance: Option<PendingAutoEnhanceMatch<'a>>,
}

pub async fn update_generated_summary_body(
    conn: &mut SqliteConnection,
    update: GeneratedSummaryBodyUpdate<'_>,
) -> Result<u64, sqlx::Error> {
    let GeneratedSummaryBodyUpdate {
        note_id,
        session_id,
        current_body,
        current_body_format,
        next_body,
        updated_at,
        pending_auto_enhance,
    } = update;
    let result = if let Some(pending) = pending_auto_enhance {
        sqlx::query(
            "UPDATE session_documents
             SET body = ?, body_format = 'prosemirror_json', updated_at = ?
             WHERE id = ?
               AND session_id = ?
               AND kind IN ('summary', 'template_output')
               AND body = ?
               AND body_format = ?
               AND deleted_at IS NULL
               AND EXISTS (
                 SELECT 1 FROM sessions
                 WHERE sessions.id = ? AND sessions.deleted_at IS NULL
               )
               AND EXISTS (
                 SELECT 1
                 FROM app_settings AS pending
                 WHERE pending.id = ?
                   AND json_valid(pending.value_json)
                   AND json_extract(pending.value_json, '$.noteId') = ?
                   AND json_extract(pending.value_json, '$.generation') = ?
                   AND json_extract(pending.value_json, '$.body') = ?
                   AND json_extract(pending.value_json, '$.bodyFormat') = ?
                   AND session_documents.body =
                     json_extract(pending.value_json, '$.body')
                   AND session_documents.body_format =
                     json_extract(pending.value_json, '$.bodyFormat')
               )",
        )
        .bind(next_body)
        .bind(updated_at)
        .bind(note_id)
        .bind(session_id)
        .bind(current_body)
        .bind(current_body_format)
        .bind(session_id)
        .bind(pending.pending_setting_id)
        .bind(note_id)
        .bind(pending.generation)
        .bind(pending.expected_body)
        .bind(pending.expected_body_format)
        .execute(&mut *conn)
        .await?
    } else {
        sqlx::query(
            "UPDATE session_documents
             SET body = ?, body_format = 'prosemirror_json', updated_at = ?
             WHERE id = ?
               AND session_id = ?
               AND kind IN ('summary', 'template_output')
               AND body = ?
               AND body_format = ?
               AND deleted_at IS NULL
               AND EXISTS (
                 SELECT 1 FROM sessions
                 WHERE sessions.id = ? AND sessions.deleted_at IS NULL
               )",
        )
        .bind(next_body)
        .bind(updated_at)
        .bind(note_id)
        .bind(session_id)
        .bind(current_body)
        .bind(current_body_format)
        .bind(session_id)
        .execute(&mut *conn)
        .await?
    };

    Ok(result.rows_affected())
}

pub async fn delete_pending_auto_enhance(
    conn: &mut SqliteConnection,
    pending_setting_id: &str,
    note_id: &str,
    current_body: &str,
    pending_auto_enhance: Option<&PendingAutoEnhanceMatch<'_>>,
) -> Result<u64, sqlx::Error> {
    let result = if let Some(pending) = pending_auto_enhance {
        sqlx::query(
            "DELETE FROM app_settings
             WHERE id = ?
               AND json_valid(value_json)
               AND json_extract(value_json, '$.noteId') = ?
               AND json_extract(value_json, '$.generation') = ?
               AND json_extract(value_json, '$.body') = ?
               AND json_extract(value_json, '$.bodyFormat') = ?",
        )
        .bind(pending_setting_id)
        .bind(note_id)
        .bind(pending.generation)
        .bind(pending.expected_body)
        .bind(pending.expected_body_format)
        .execute(&mut *conn)
        .await?
    } else {
        sqlx::query(
            "DELETE FROM app_settings
             WHERE id = ?
               AND json_valid(value_json)
               AND json_extract(
                 CASE
                   WHEN json_valid(value_json) THEN value_json
                   ELSE '{}'
                 END,
                 '$.noteId'
               ) = ?
               AND json_extract(
                 CASE
                   WHEN json_valid(value_json) THEN value_json
                   ELSE '{}'
                 END,
                 '$.body'
               ) = ?",
        )
        .bind(pending_setting_id)
        .bind(note_id)
        .bind(current_body)
        .execute(&mut *conn)
        .await?
    };

    Ok(result.rows_affected())
}
