//! What the summary of a contact is made from.

use anlg_db_core::Db;
use anlg_note_library::contacts::{UpdateHumanContactSummaryRequest, update_human_contact_summary};
use anyhow::Context as _;
use serde_json::{Value, json};

use super::summary::{Said, read_document};
use crate::helper::contact::ContactSummary;

/// A meeting with someone.
#[derive(Clone, Debug, Default, PartialEq, sqlx::FromRow)]
pub struct Met {
    pub id: String,
    pub title: String,
    pub created_at: String,
    /// When anything about it last changed.
    pub updated_at: String,
    pub locked: bool,
}

/// Who the person is, what was written about them and the meetings with them,
/// the last one first.
pub async fn load_met(
    db: &Db,
    person: &str,
) -> anyhow::Result<(Value, Option<ContactSummary>, Vec<Met>)> {
    let (name, email, job, organization, memo, metadata): (
        String,
        String,
        String,
        String,
        String,
        String,
    ) = sqlx::query_as(
        "SELECT human.name, human.email, human.job_title, COALESCE(organization.name, ''),
           human.memo, human.metadata_json
         FROM humans AS human
         LEFT JOIN organizations AS organization
           ON organization.id = human.organization_id AND organization.deleted_at IS NULL
         WHERE human.id = ? AND human.deleted_at IS NULL",
    )
    .bind(person)
    .fetch_optional(db.pool())
    .await?
    .context("the contact is gone")?;
    let told = |text: &str| Some(text.trim().to_owned()).filter(|text| !text.is_empty());
    let about = json!({
        "name": told(&name),
        "email": told(&email),
        "job_title": told(&job),
        "organization": told(&organization),
        "notes": told(&memo),
    });
    let mut metadata: Value = serde_json::from_str(&metadata).unwrap_or_default();
    let saved = metadata
        .get_mut("contactSummary")
        .and_then(|saved| serde_json::from_value(saved.take()).ok());
    let meetings = sqlx::query_as(
        "SELECT session.id, session.title, session.created_at, session.locked <> 0 AS locked,
           MAX(
             session.updated_at,
             COALESCE((SELECT MAX(updated_at) FROM session_participants
               WHERE session_id = session.id AND human_id = ?1
                 AND source <> 'excluded' AND deleted_at IS NULL), ''),
             COALESCE((SELECT MAX(updated_at) FROM session_documents
               WHERE session_id = session.id AND kind IN ('note', 'summary', 'template_output')
                 AND deleted_at IS NULL), ''),
             COALESCE((SELECT MAX(updated_at) FROM transcripts
               WHERE session_id = session.id AND deleted_at IS NULL), '')
           ) AS updated_at
         FROM sessions AS session
         WHERE session.deleted_at IS NULL AND EXISTS (
           SELECT 1 FROM session_participants
           WHERE session_id = session.id AND human_id = ?1
             AND source <> 'excluded' AND deleted_at IS NULL)
         ORDER BY session.created_at DESC, session.id",
    )
    .bind(person)
    .fetch_all(db.pool())
    .await?;
    Ok((about, saved, meetings))
}

/// The texts of a meeting, as Markdown.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeetingText {
    pub summaries: Vec<String>,
    pub notes: String,
    pub said: String,
}

pub async fn meeting_text(db: &Db, note: &str) -> anyhow::Result<MeetingText> {
    let documents: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT kind, body, body_format FROM session_documents
         WHERE session_id = ? AND kind IN ('note', 'summary', 'template_output')
           AND deleted_at IS NULL
         ORDER BY created_at, id",
    )
    .bind(note)
    .fetch_all(db.pool())
    .await?;
    let mut text = MeetingText::default();
    for (kind, body, format) in documents {
        let (_, markdown) = read_document(&body, &format);
        if kind == "note" {
            text.notes = markdown;
        } else {
            text.summaries.push(markdown);
        }
    }
    let empty =
        text.notes.trim().is_empty() && text.summaries.iter().all(|it| it.trim().is_empty());
    if empty {
        let (said, ..) = Said::load(db, note).await?;
        let said: Vec<_> = said.segments.into_iter().map(|it| it.text).collect();
        text.said = said.join(" ");
    }
    Ok(text)
}

pub async fn save_contact_summary(
    db: &Db,
    person: &str,
    summary: &ContactSummary,
) -> anyhow::Result<()> {
    let request = UpdateHumanContactSummaryRequest {
        human_id: person.to_owned(),
        summary_json: serde_json::to_string(summary)?,
    };
    update_human_contact_summary(db.pool(), request)
        .await
        .map_err(anyhow::Error::msg)
}
