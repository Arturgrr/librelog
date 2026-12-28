use std::cmp::Reverse;

use anlg_summary::text_hash;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{FromRow, SqliteConnection, SqlitePool};
use uuid::Uuid;

use crate::{
    generated_summary::{PENDING_AUTO_ENHANCE_SETTING_PREFIX, PendingAutoEnhanceGuard},
    transaction_utils::js_iso8601_timestamp,
};

const FORMAT: &str = "prosemirror_json";
/// Names the transcript that a summary was made from: the version changes whenever the words do.
const SIGNATURE: &str = "SELECT COALESCE(group_concat(signature, ','), '') FROM (
   SELECT id || ':' || content_version AS signature FROM transcripts
   WHERE session_id = ? AND deleted_at IS NULL ORDER BY id)";

/// Where a summary of a note is written.
#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct SummaryDocument {
    pub id: String,
    pub title: String,
    pub body: String,
    pub body_format: String,
    pub template_id: String,
    pub sort_order: i64,
}

/// A summary that was promised to a note and that a restart of the app still owes.
#[derive(Debug, Clone, PartialEq, Eq, Hash, FromRow)]
pub struct PendingSummary {
    pub session_id: String,
    pub note_id: String,
    pub body: String,
    pub body_format: String,
    pub generation: String,
}

impl PendingSummary {
    pub fn guard(&self) -> PendingAutoEnhanceGuard {
        PendingAutoEnhanceGuard {
            generation: self.generation.clone(),
            expected_body: self.body.clone(),
            expected_body_format: self.body_format.clone(),
        }
    }
}

/// Whether there is more in a stored summary than the note's title.
pub fn has_summary_content(body: &str, session_title: &str) -> bool {
    let body = body.trim();
    let Some(blocks) = serde_json::from_str::<Value>(body)
        .ok()
        .filter(|document| document["type"] == "doc")
        .map(|document| document["content"].as_array().cloned().unwrap_or_default())
    else {
        return !body.is_empty();
    };
    let title = session_title.trim();
    let is_title = |block: &Value| {
        !title.is_empty()
            && block["type"] == "heading"
            && block["attrs"] == json!({ "level": 1 })
            && text_of(block).trim() == title
    };
    let skipped = blocks.first().is_some_and(is_title).into();
    blocks.iter().skip(skipped).any(is_meaningful)
}

fn is_meaningful(node: &Value) -> bool {
    const CONTAINERS: &[&str] = &[
        "doc",
        "text",
        "paragraph",
        "heading",
        "bulletList",
        "orderedList",
        "listItem",
        "blockquote",
        "codeBlock",
    ];
    if node["text"]
        .as_str()
        .is_some_and(|text| !text.trim().is_empty())
    {
        return true;
    }
    if !node["type"]
        .as_str()
        .is_some_and(|kind| CONTAINERS.contains(&kind))
    {
        return true;
    }
    node["content"]
        .as_array()
        .is_some_and(|children| children.iter().any(is_meaningful))
}

fn text_of(node: &Value) -> String {
    node["text"].as_str().map(str::to_owned).unwrap_or_else(|| {
        let children = node["content"].as_array().into_iter().flatten();
        children.map(text_of).collect()
    })
}

/// The one among a note's summaries that a new one goes to, unless it was asked for elsewhere.
pub fn main_summary<'a>(
    documents: &'a [SummaryDocument],
    session_title: &str,
    template_id: &str,
) -> Option<&'a SummaryDocument> {
    documents.iter().min_by_key(|document| {
        (
            Reverse(has_summary_content(&document.body, session_title)),
            document.template_id != template_id,
            !document.template_id.is_empty(),
            document.sort_order,
            &document.id,
        )
    })
}

pub async fn list_summaries(
    connection: &mut SqliteConnection,
    session_id: &str,
) -> sqlx::Result<Vec<SummaryDocument>> {
    sqlx::query_as(
        "SELECT id, title, body, body_format, template_id, sort_order FROM session_documents
         WHERE session_id = ? AND kind IN ('summary', 'template_output') AND deleted_at IS NULL
         ORDER BY sort_order, id",
    )
    .bind(session_id)
    .fetch_all(connection)
    .await
}

/// The summary of a note with a template, made when there is none. `title` is what a new one is
/// called.
pub async fn ensure_summary(
    pool: &SqlitePool,
    session_id: &str,
    template_id: &str,
    title: &str,
) -> sqlx::Result<SummaryDocument> {
    let now = js_iso8601_timestamp();
    let mut transaction = pool.begin_with("BEGIN IMMEDIATE").await?;
    let session_title: String =
        sqlx::query_scalar("SELECT title FROM sessions WHERE id = ? AND deleted_at IS NULL")
            .bind(session_id)
            .fetch_one(&mut *transaction)
            .await?;
    let first_id = format!("summary:{session_id}");
    let mut documents = list_summaries(&mut transaction, session_id).await?;
    let mut restored = false;
    if documents.is_empty() {
        // Its id is taken by the one that was deleted, so that one comes back.
        let changed = sqlx::query(
            "UPDATE session_documents SET deleted_at = NULL, updated_at = ?
             WHERE id = ? AND session_id = ? AND kind IN ('summary', 'template_output')
               AND deleted_at IS NOT NULL",
        )
        .bind(&now)
        .bind(&first_id)
        .bind(session_id)
        .execute(&mut *transaction)
        .await?;
        restored = changed.rows_affected() == 1;
        documents = list_summaries(&mut transaction, session_id).await?;
    }
    let existing = documents
        .iter()
        .filter(|document| document.template_id == template_id || restored)
        .min_by_key(|document| Reverse(has_summary_content(&document.body, &session_title)));
    let document = match existing {
        Some(existing) => existing.clone(),
        None => {
            let document = SummaryDocument {
                id: if documents.is_empty() {
                    first_id
                } else {
                    Uuid::new_v4().to_string()
                },
                title: title.into(),
                body: String::new(),
                body_format: FORMAT.into(),
                template_id: template_id.into(),
                sort_order: documents
                    .iter()
                    .map(|document| document.sort_order)
                    .fold(0, i64::max)
                    + 1,
            };
            sqlx::query(
                "INSERT INTO session_documents (
                   id, workspace_id, session_id, kind, template_id, title, body_format, body,
                   sort_order, created_by, updated_by, created_at, updated_at)
                 SELECT ?1, workspace_id, id, ?2, ?3, ?4, ?5, '', ?6, owner_user_id,
                   owner_user_id, ?7, ?7
                 FROM sessions WHERE id = ?8",
            )
            .bind(&document.id)
            .bind(kind(template_id))
            .bind(template_id)
            .bind(title)
            .bind(FORMAT)
            .bind(document.sort_order)
            .bind(&now)
            .bind(session_id)
            .execute(&mut *transaction)
            .await?;
            document
        }
    };
    transaction.commit().await?;
    Ok(document)
}

fn kind(template_id: &str) -> &'static str {
    if template_id.is_empty() {
        "summary"
    } else {
        "template_output"
    }
}

/// Empties a summary and gives it to another template, or to none.
pub async fn replace_summary_template(
    pool: &SqlitePool,
    session_id: &str,
    note_id: &str,
    template_id: &str,
    title: &str,
) -> sqlx::Result<SummaryDocument> {
    sqlx::query_as(
        "UPDATE session_documents
         SET kind = ?, template_id = ?, title = ?, body_format = ?, body = '', updated_at = ?
         WHERE id = ? AND session_id = ? AND kind IN ('summary', 'template_output')
           AND deleted_at IS NULL
           AND EXISTS (SELECT 1 FROM sessions WHERE id = session_id AND deleted_at IS NULL)
         RETURNING id, title, body, body_format, template_id, sort_order",
    )
    .bind(kind(template_id))
    .bind(template_id)
    .bind(title)
    .bind(FORMAT)
    .bind(js_iso8601_timestamp())
    .bind(note_id)
    .bind(session_id)
    .fetch_one(pool)
    .await
}

/// Promises a summary, so that it is written even if the app closes before.
pub async fn promise_summary(
    pool: &SqlitePool,
    session_id: &str,
    document: &SummaryDocument,
) -> sqlx::Result<PendingSummary> {
    let pending = PendingSummary {
        session_id: session_id.into(),
        note_id: document.id.clone(),
        body: document.body.clone(),
        body_format: document.body_format.clone(),
        generation: Uuid::new_v4().to_string(),
    };
    let value = json!({
        "noteId": pending.note_id,
        "body": pending.body,
        "bodyFormat": pending.body_format,
        "generation": pending.generation,
    });
    sqlx::query(
        "INSERT INTO app_settings (id, value_json, updated_at) VALUES (?, ?, ?)
         ON CONFLICT(id) DO UPDATE SET
           value_json = excluded.value_json, updated_at = excluded.updated_at",
    )
    .bind(format!("{PENDING_AUTO_ENHANCE_SETTING_PREFIX}{session_id}"))
    .bind(value.to_string())
    .bind(js_iso8601_timestamp())
    .execute(pool)
    .await?;
    Ok(pending)
}

/// The promised summaries that can still be written: nobody wrote in them meanwhile and their
/// notes have a transcript.
pub async fn list_pending_summaries(pool: &SqlitePool) -> sqlx::Result<Vec<PendingSummary>> {
    sqlx::query_as(
        "WITH pending AS (
           SELECT substr(id, length(?1) + 1) AS session_id, updated_at,
             json_extract(value_json, '$.noteId') AS note_id,
             json_extract(value_json, '$.body') AS body,
             json_extract(value_json, '$.bodyFormat') AS body_format,
             json_extract(value_json, '$.generation') AS generation
           FROM (SELECT id, updated_at,
                   CASE WHEN json_valid(value_json) THEN value_json ELSE '{}' END AS value_json
                 FROM app_settings WHERE substr(id, 1, length(?1)) = ?1)
         )
         SELECT pending.session_id, note_id, pending.body, pending.body_format, generation
         FROM pending
         JOIN sessions ON sessions.id = pending.session_id AND sessions.deleted_at IS NULL
         JOIN session_documents AS document
           ON document.id = note_id AND document.session_id = pending.session_id
           AND document.kind IN ('summary', 'template_output') AND document.deleted_at IS NULL
           AND document.body = pending.body AND document.body_format = pending.body_format
         WHERE generation IS NOT NULL
           AND EXISTS (SELECT 1 FROM transcripts
             WHERE session_id = pending.session_id AND deleted_at IS NULL
               AND words_json NOT IN ('', '[]'))
         ORDER BY pending.updated_at, pending.session_id",
    )
    .bind(PENDING_AUTO_ENHANCE_SETTING_PREFIX)
    .fetch_all(pool)
    .await
}

/// Takes the promise back, unless a newer one took its place.
pub async fn forget_pending_summary(
    pool: &SqlitePool,
    pending: &PendingSummary,
) -> sqlx::Result<()> {
    sqlx::query(
        "DELETE FROM app_settings
         WHERE id = ? AND json_valid(value_json) AND json_extract(value_json, '$.generation') = ?",
    )
    .bind(format!(
        "{PENDING_AUTO_ENHANCE_SETTING_PREFIX}{}",
        pending.session_id
    ))
    .bind(&pending.generation)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn transcript_signature(pool: &SqlitePool, session_id: &str) -> sqlx::Result<String> {
    sqlx::query_scalar(SIGNATURE)
        .bind(session_id)
        .fetch_one(pool)
        .await
}

/// Remembers what a summary that was just saved says and the transcript it was made from.
pub async fn record_generation(
    pool: &SqlitePool,
    note_id: &str,
    transcript_signature: &str,
    fallback_model: Option<&str>,
) -> sqlx::Result<()> {
    let mut transaction = pool.begin_with("BEGIN IMMEDIATE").await?;
    let saved: Option<(String, String)> = sqlx::query_as(
        "SELECT document.body, session.title FROM session_documents AS document
         JOIN sessions AS session ON session.id = document.session_id
         WHERE document.id = ? AND document.deleted_at IS NULL",
    )
    .bind(note_id)
    .fetch_optional(&mut *transaction)
    .await?;
    let Some((body, title)) = saved else {
        return Ok(());
    };
    let document: Value = serde_json::from_str(&body).unwrap_or_default();
    sqlx::query(
        "UPDATE session_documents
         SET generation_metadata_json = json_set(
           CASE WHEN json_valid(generation_metadata_json)
             THEN generation_metadata_json ELSE '{}' END,
           '$.summaryTextHash', ?, '$.transcriptSignature', ?, '$.fallbackModel', ?)
         WHERE id = ?",
    )
    .bind(text_hash(&document, &title))
    .bind(transcript_signature)
    .bind(fallback_model)
    .bind(note_id)
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await
}

/// What happened to a summary and its transcript since it was written. Says nothing about the
/// ones from before this was remembered.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Freshness {
    pub edited: bool,
    pub transcript_changed: bool,
    /// The model that wrote it because the chosen one failed.
    pub fallback_model: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Generation {
    summary_text_hash: Value,
    transcript_signature: Value,
    fallback_model: Value,
}

pub fn freshness(
    metadata: &str,
    document: &Value,
    session_title: &str,
    transcript_signature: &str,
) -> Freshness {
    let generation: Generation = serde_json::from_str(metadata).unwrap_or_default();
    Freshness {
        edited: generation
            .summary_text_hash
            .as_str()
            .is_some_and(|hash| hash != text_hash(document, session_title)),
        transcript_changed: generation
            .transcript_signature
            .as_str()
            .is_some_and(|signature| signature != transcript_signature),
        fallback_model: generation
            .fallback_model
            .as_str()
            .filter(|model| !model.is_empty())
            .map(str::to_owned),
    }
}

/// Keeps a summary as it is for the transcript of now.
pub async fn accept_transcript_change(pool: &SqlitePool, note_id: &str) -> sqlx::Result<()> {
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "UPDATE session_documents
         SET generation_metadata_json = json_set(generation_metadata_json,
           '$.transcriptSignature', ({}))
         WHERE id = ? AND json_valid(generation_metadata_json)
           AND json_type(generation_metadata_json, '$.transcriptSignature') = 'text'",
        SIGNATURE.replace(
            "session_id = ?",
            "session_id = session_documents.session_id"
        ),
    )))
    .bind(note_id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Stops saying that the fallback model wrote a summary.
pub async fn dismiss_fallback_model(pool: &SqlitePool, note_id: &str) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE session_documents
         SET generation_metadata_json = json_remove(generation_metadata_json, '$.fallbackModel')
         WHERE id = ? AND json_valid(generation_metadata_json)",
    )
    .bind(note_id)
    .execute(pool)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use anlg_db_core::Db;

    use super::*;

    const TEXT: &str = r#"{"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"Hi"}]}]}"#;

    async fn note() -> Db {
        let db = Db::connect_memory_plain().await.unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        run(
            &db,
            "INSERT INTO sessions (id, title, owner_user_id) VALUES ('n', 'Plan', 'me')",
        )
        .await;
        db
    }

    async fn run(db: &Db, sql: &'static str) {
        sqlx::query(sql).execute(db.pool()).await.unwrap();
    }

    #[test]
    fn the_title_alone_is_not_a_summary() {
        let document = |blocks: Value| json!({ "type": "doc", "content": blocks }).to_string();
        let title = json!({
            "type": "heading",
            "attrs": { "level": 1 },
            "content": [{ "type": "text", "text": "Plan" }],
        });
        for (body, expected) in [
            (String::new(), false),
            ("# Plan".into(), true),
            (document(json!([title])), false),
            (document(json!([title, { "type": "paragraph" }])), false),
            (document(json!([title, title])), true),
            (document(json!([{ "type": "image" }])), true),
        ] {
            assert_eq!(has_summary_content(&body, "Plan"), expected, "{body}");
        }
        assert!(has_summary_content(&document(json!([title])), "Other"));
    }

    #[tokio::test]
    async fn each_template_has_one_summary_and_a_deleted_first_one_comes_back() {
        let db = note().await;
        let ensure = |template| ensure_summary(db.pool(), "n", template, "Summary");
        let first = ensure("").await.unwrap();
        assert_eq!(first.id, "summary:n");
        assert_eq!(ensure("").await.unwrap(), first);
        let other = ensure("t").await.unwrap();
        assert_ne!(other.id, first.id);
        assert_eq!(other.sort_order, 2);

        run(&db, "UPDATE session_documents SET deleted_at = 'x'").await;
        assert_eq!(ensure("t").await.unwrap().id, "summary:n");
    }

    #[tokio::test]
    async fn a_promise_is_kept_until_someone_writes_in_the_summary() {
        let db = note().await;
        let document = ensure_summary(db.pool(), "n", "", "Summary").await.unwrap();
        let old = promise_summary(db.pool(), "n", &document).await.unwrap();
        let pending = promise_summary(db.pool(), "n", &document).await.unwrap();
        let list = async || list_pending_summaries(db.pool()).await.unwrap();
        assert_eq!(list().await, []);
        run(
            &db,
            "INSERT INTO transcripts (id, session_id, words_json) VALUES ('t', 'n', '[{}]')",
        )
        .await;
        forget_pending_summary(db.pool(), &old).await.unwrap();
        assert_eq!(list().await, std::slice::from_ref(&pending));
        run(&db, "UPDATE session_documents SET body = 'mine'").await;
        assert_eq!(list().await, []);
        run(&db, "UPDATE session_documents SET body = ''").await;
        forget_pending_summary(db.pool(), &pending).await.unwrap();
        assert_eq!(list().await, []);
    }

    #[tokio::test]
    async fn a_summary_knows_when_it_or_its_transcript_changed() {
        let db = note().await;
        run(
            &db,
            "INSERT INTO transcripts (id, session_id, words_json) VALUES ('t', 'n', '[{}]')",
        )
        .await;
        let id = ensure_summary(db.pool(), "n", "", "Summary")
            .await
            .unwrap()
            .id;
        sqlx::query("UPDATE session_documents SET body = ?")
            .bind(TEXT)
            .execute(db.pool())
            .await
            .unwrap();
        let signature = transcript_signature(db.pool(), "n").await.unwrap();
        record_generation(db.pool(), &id, &signature, Some("spare"))
            .await
            .unwrap();
        let state = async |body: &str| {
            let metadata: String =
                sqlx::query_scalar("SELECT generation_metadata_json FROM session_documents")
                    .fetch_one(db.pool())
                    .await
                    .unwrap();
            let signature = transcript_signature(db.pool(), "n").await.unwrap();
            let document = serde_json::from_str(body).unwrap();
            freshness(&metadata, &document, "Plan", &signature)
        };
        let fresh = Freshness {
            fallback_model: Some("spare".into()),
            ..Freshness::default()
        };
        assert_eq!(state(TEXT).await, fresh);
        assert!(state(&TEXT.replace("Hi", "Ho")).await.edited);

        run(
            &db,
            "UPDATE transcripts SET words_json = '[{},{}]', content_version = content_version + 1",
        )
        .await;
        assert!(state(TEXT).await.transcript_changed);
        accept_transcript_change(db.pool(), &id).await.unwrap();
        dismiss_fallback_model(db.pool(), &id).await.unwrap();
        assert_eq!(state(TEXT).await, Freshness::default());
    }
}
