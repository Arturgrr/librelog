use std::collections::HashSet;

use anlg_db_core::Db;
use anlg_fs_sync_core::{FsSyncCore, audio};
use anlg_note_library::move_contents::{MoveSessionContentsRequest, move_session_contents};
use anlg_note_summaries::{
    SessionContentCorrectionsRequest, SessionDocumentUpdate, TitleCorrection, TranscriptCorrection,
    apply_session_content_corrections,
};
use anyhow::Context as _;
use serde_json::{Value, json};
use sqlx::SqliteConnection;

use super::{
    EMPTY_NOTE, now, read_note,
    recordings::{list_recording, recording},
    summary::read_document,
};

/// How many changes of a summary can be undone.
const KEPT: i64 = 20;

/// The document as the text a model writes.
fn markdown(document: &Value) -> String {
    let text = anlg_tiptap::tiptap_json_to_md(document).unwrap_or_default();
    text.trim().to_owned()
}

fn document(markdown: &str) -> anyhow::Result<Value> {
    anlg_tiptap::md_to_tiptap_json(markdown).map_err(anyhow::Error::msg)
}

fn same_text(one: &Value, other: &Value) -> bool {
    markdown(one) == markdown(other)
}

/// Whether an edit is of what the person wrote or of a summary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditOf {
    Memo,
    Summary,
}

impl EditOf {
    fn name(self) -> &'static str {
        match self {
            Self::Memo => "memo_replace",
            Self::Summary => "summary_replace",
        }
    }
}

/// A text that the assistant wants in place of another.
#[derive(Clone, Debug, PartialEq)]
pub struct Proposal {
    pub id: String,
    /// The use of the tool that made it. Some providers give the same one twice.
    pub call: String,
    pub note: String,
    pub of: EditOf,
    /// The page it replaces.
    pub page: String,
    pub current: String,
    pub proposed: String,
}

async fn changed_at(db: &Db, page: &str, note: &str) -> anyhow::Result<Option<String>> {
    Ok(sqlx::query_scalar(
        "SELECT updated_at FROM session_documents
         WHERE id = ? AND session_id = ? AND deleted_at IS NULL",
    )
    .bind(page)
    .bind(note)
    .fetch_optional(db.pool())
    .await?)
}

/// Keeps the edit until the person applies or declines it.
pub async fn propose_edit(db: &Db, proposal: &Proposal) -> anyhow::Result<()> {
    let base = changed_at(db, &proposal.page, &proposal.note).await?;
    let mut write = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    anlg_db_app::insert_pending_session_proposal(
        &mut write,
        &proposal.id,
        &proposal.note,
        proposal.of.name(),
        &proposal.page,
        &base.unwrap_or_default(),
        &proposal.current,
        &proposal.proposed,
        "chat",
    )
    .await?;
    write.commit().await?;
    Ok(())
}

async fn settle_proposal(db: &Db, id: &str, status: &str) -> anyhow::Result<()> {
    let mut write = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    anlg_db_app::set_pending_session_proposal_status(&mut write, id, status, &now()).await?;
    write.commit().await?;
    Ok(())
}

pub async fn decline_edit(db: &Db, id: &str) -> anyhow::Result<()> {
    settle_proposal(db, id, "declined").await
}

/// Writes the edit, unless its text changed since it was proposed.
pub async fn apply_edit(db: &Db, id: &str) -> anyhow::Result<()> {
    let row: Option<(String, String, String, String, String)> = sqlx::query_as(
        "SELECT session_id, kind, target_id, base_updated_at, proposed_markdown
         FROM session_proposals WHERE id = ? AND status = 'pending'",
    )
    .bind(id)
    .fetch_optional(db.pool())
    .await?;
    let (note, kind, page, base, proposed) = row.context("the edit is not waiting any more")?;
    let now_at = changed_at(db, &page, &note).await?;
    anyhow::ensure!(
        now_at.is_none_or(|at| at == base),
        "the note changed after the edit was proposed"
    );
    let body = document(&proposed)?.to_string();
    let mut write = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    let written = if kind == EditOf::Memo.name() {
        sqlx::query(
            "INSERT INTO session_documents (
               id, workspace_id, session_id, kind, body_format, body,
               created_by, updated_by, created_at, updated_at, deleted_at)
             SELECT ?1, workspace_id, id, 'note', 'prosemirror_json', ?3,
               owner_user_id, owner_user_id, ?4, ?4, NULL
             FROM sessions WHERE id = ?2 AND deleted_at IS NULL
             ON CONFLICT(id) DO UPDATE SET
               body_format = excluded.body_format, body = excluded.body,
               updated_by = excluded.updated_by, updated_at = excluded.updated_at
             WHERE updated_at = ?5",
        )
        .bind(&page)
        .bind(&note)
        .bind(&body)
        .bind(now())
        .bind(&base)
        .execute(&mut *write)
        .await?
        .rows_affected()
    } else {
        sqlx::query(
            "UPDATE session_documents
             SET body = ?, body_format = 'prosemirror_json', updated_at = ?
             WHERE id = ? AND session_id = ? AND updated_at = ? AND deleted_at IS NULL",
        )
        .bind(&body)
        .bind(now())
        .bind(&page)
        .bind(&note)
        .bind(&base)
        .execute(&mut *write)
        .await?
        .rows_affected()
    };
    anyhow::ensure!(written == 1, "the note changed after the edit was proposed");
    if kind != EditOf::Memo.name() {
        drop_promise(&mut write, &note, &page, &body).await?;
    }
    write.commit().await?;
    settle_proposal(db, id, "applied").await
}

/// Forgets the summary that was to be written over a text that is new now.
async fn drop_promise(
    write: &mut SqliteConnection,
    note: &str,
    page: &str,
    body: &str,
) -> anyhow::Result<()> {
    sqlx::query(
        "DELETE FROM app_settings
         WHERE id = ?1 AND json_valid(value_json)
           AND json_extract(value_json, '$.noteId') = ?2
           AND json_extract(value_json, '$.body') <> ?3",
    )
    .bind(format!(
        "{}{note}",
        anlg_note_summaries::PENDING_AUTO_ENHANCE_SETTING_PREFIX
    ))
    .bind(page)
    .bind(body)
    .execute(write)
    .await?;
    Ok(())
}

#[derive(sqlx::FromRow)]
struct StoredSummary {
    body: String,
    body_format: String,
    generation: String,
    updated_at: String,
    title: String,
}

impl StoredSummary {
    async fn load(db: &Db, page: &str) -> anyhow::Result<Option<Self>> {
        Ok(sqlx::query_as(
            "SELECT document.body, document.body_format,
               document.generation_metadata_json AS generation, document.updated_at,
               session.title
             FROM session_documents AS document
             JOIN sessions AS session ON session.id = document.session_id
             WHERE document.id = ? AND document.kind IN ('summary', 'template_output')
               AND document.deleted_at IS NULL",
        )
        .bind(page)
        .fetch_optional(db.pool())
        .await?)
    }

    /// With the title that the editor adds to a summary without one.
    fn document(&self) -> Value {
        titled(read_document(&self.body, &self.body_format).0, &self.title)
    }
}

fn node_text(node: &Value, text: &mut String) {
    if let Some(more) = node["text"].as_str() {
        text.push_str(more);
    }
    for child in node["content"].as_array().into_iter().flatten() {
        node_text(child, text);
    }
}

/// The document with the title of its note as its first line.
fn titled(mut document: Value, title: &str) -> Value {
    let title = title.trim();
    if title.is_empty() {
        return document;
    }
    if !document.is_object() {
        document = json!({"type": "doc"});
    }
    let mut blocks = document["content"].as_array().cloned().unwrap_or_default();
    let line = json!({
        "type": "heading",
        "attrs": {"level": 1},
        "content": [{"type": "text", "text": title}],
    });
    let first = blocks.first().map(|first| {
        let mut text = String::new();
        node_text(first, &mut text);
        let heading = first["type"] == "heading" && first["attrs"]["level"] == 1;
        (
            heading,
            first["type"] == "paragraph",
            text.trim().to_owned(),
        )
    });
    match first {
        Some((true, _, text)) if text == title => return document,
        Some((true, _, text)) if text.is_empty() => blocks[0] = line,
        Some((_, true, text)) if text == title => blocks[0] = line,
        _ => blocks.insert(0, line),
    }
    document["content"] = Value::Array(blocks);
    document
}

#[derive(Clone, Debug, PartialEq)]
pub enum SummaryEdit {
    /// It is in the note, under this name.
    Applied(String),
    Unchanged,
    /// Someone changed the summary after the model read it, so they should see
    /// what would be replaced first.
    NeedsReview,
}

/// Writes the assistant's text over a summary, which can then be undone.
/// `asked_at` is when the model was given the note, in milliseconds.
pub async fn edit_summary(
    db: &Db,
    note: &str,
    page: &str,
    text: &str,
    asked_at: i64,
) -> anyhow::Result<SummaryEdit> {
    let stored = StoredSummary::load(db, page)
        .await?
        .context("the summary is gone")?;
    let before = stored.document();
    let changed_at = chrono::DateTime::parse_from_rfc3339(&stored.updated_at);
    if changed_at.is_ok_and(|at| at.timestamp_millis() > asked_at) {
        // A second change in one answer follows the assistant's own first one.
        let last: Option<String> = sqlx::query_scalar(
            "SELECT after_body FROM summary_edits
             WHERE document_id = ? AND status <> 'undone' ORDER BY created_at DESC LIMIT 1",
        )
        .bind(page)
        .fetch_optional(db.pool())
        .await?;
        let own = last.is_some_and(|last| {
            serde_json::from_str(&last).is_ok_and(|last| same_text(&last, &before))
        });
        if !own {
            return Ok(SummaryEdit::NeedsReview);
        }
    }
    let after = keep_unchanged(&before, &titled(document(text)?, &stored.title));
    if same_text(&before, &after) {
        return Ok(SummaryEdit::Unchanged);
    }
    let id = uuid::Uuid::new_v4().to_string();
    let now = now();
    let body = after.to_string();
    let mut write = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    if !replace_summary(&mut write, note, page, &stored.body, &body, &now).await? {
        return Ok(SummaryEdit::NeedsReview);
    }
    sqlx::query(
        "INSERT INTO summary_edits (
           id, session_id, document_id, before_body, after_body, generation,
           status, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'applied', ?7, ?7)",
    )
    .bind(&id)
    .bind(note)
    .bind(page)
    .bind(before.to_string())
    .bind(&body)
    .bind(&stored.generation)
    .bind(&now)
    .execute(&mut *write)
    .await?;
    sqlx::query(
        "DELETE FROM summary_edits WHERE document_id = ?1 AND id NOT IN (
           SELECT id FROM summary_edits WHERE document_id = ?1
           ORDER BY created_at DESC, id DESC LIMIT ?2)",
    )
    .bind(page)
    .bind(KEPT)
    .execute(&mut *write)
    .await?;
    write.commit().await?;
    Ok(SummaryEdit::Applied(id))
}

/// Says whether the summary was still the one it replaces.
async fn replace_summary(
    write: &mut SqliteConnection,
    note: &str,
    page: &str,
    from: &str,
    to: &str,
    now: &str,
) -> anyhow::Result<bool> {
    let replaced = sqlx::query(
        "UPDATE session_documents
         SET body = ?, body_format = 'prosemirror_json', updated_at = ?
         WHERE id = ? AND body = ? AND deleted_at IS NULL",
    )
    .bind(to)
    .bind(now)
    .bind(page)
    .bind(from)
    .execute(&mut *write)
    .await?
    .rows_affected();
    drop_promise(write, note, page, to).await?;
    Ok(replaced == 1)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Undone {
    Whole,
    /// But where someone wrote over the change.
    ExceptEdits,
    Nothing,
}

/// Takes the assistant's change back out, never what someone wrote since.
pub async fn undo_summary_edit(db: &Db, id: &str) -> anyhow::Result<Undone> {
    let edit: Option<(String, String, String, String)> = sqlx::query_as(
        "SELECT session_id, document_id, before_body, after_body FROM summary_edits
         WHERE id = ? AND status <> 'undone'",
    )
    .bind(id)
    .fetch_optional(db.pool())
    .await?;
    let Some((note, page, before, after)) = edit else {
        return Ok(Undone::Nothing);
    };
    let Some(stored) = StoredSummary::load(db, &page).await? else {
        return Ok(Undone::Nothing);
    };
    let current = stored.document();
    let (document, kept_edits) = undo_change(
        &serde_json::from_str(&before)?,
        &serde_json::from_str(&after)?,
        &current,
    );
    if same_text(&document, &current) {
        return Ok(Undone::Nothing);
    }
    let now = now();
    let mut write = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    let body = document.to_string();
    anyhow::ensure!(
        replace_summary(&mut write, &note, &page, &stored.body, &body, &now).await?,
        "the summary changed meanwhile"
    );
    sqlx::query("UPDATE summary_edits SET status = 'undone', updated_at = ? WHERE id = ?")
        .bind(&now)
        .bind(id)
        .execute(&mut *write)
        .await?;
    write.commit().await?;
    Ok(if kept_edits {
        Undone::ExceptEdits
    } else {
        Undone::Whole
    })
}

/// Stops showing a change in the note. It can still be undone.
pub async fn keep_summary_edit(db: &Db, id: &str) -> anyhow::Result<()> {
    sqlx::query("UPDATE summary_edits SET status = 'kept', updated_at = ? WHERE id = ?")
        .bind(now())
        .bind(id)
        .execute(db.pool())
        .await?;
    Ok(())
}

/// The changes among these that can still be undone.
pub async fn undoable_edits(db: &Db, ids: &[String]) -> anyhow::Result<HashSet<String>> {
    let ids: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM summary_edits
         WHERE status <> 'undone' AND id IN (SELECT value FROM json_each(?))",
    )
    .bind(json!(ids).to_string())
    .fetch_all(db.pool())
    .await?;
    Ok(ids.into_iter().collect())
}

/// A change of the assistant that the note shows.
#[derive(Clone, Debug, PartialEq, sqlx::FromRow)]
pub struct ShownEdit {
    pub id: String,
    #[sqlx(rename = "before_body")]
    pub before: String,
    #[sqlx(rename = "after_body")]
    pub after: String,
}

/// The assistant's latest change to a summary, while the note still shows it.
pub async fn shown_summary_edit(db: &Db, page: &str) -> anyhow::Result<Option<ShownEdit>> {
    Ok(sqlx::query_as(
        "SELECT edit.id, edit.before_body, edit.after_body FROM summary_edits AS edit
         JOIN session_documents AS document ON document.id = edit.document_id
         WHERE edit.document_id = ? AND edit.generation = document.generation_metadata_json
           AND edit.status = 'applied'
           AND NOT EXISTS (SELECT 1 FROM summary_edits AS later
             WHERE later.document_id = edit.document_id
               AND later.created_at > edit.created_at AND later.status <> 'undone')
         ORDER BY edit.created_at DESC LIMIT 1",
    )
    .bind(page)
    .fetch_optional(db.pool())
    .await?)
}

/// A transcript as it is stored, for a word of it to be corrected.
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct TranscriptText {
    pub id: String,
    pub words_json: String,
    pub memo: String,
}

pub async fn transcript_texts(db: &Db, note: &str) -> anyhow::Result<Vec<TranscriptText>> {
    Ok(sqlx::query_as(
        "SELECT id, words_json, memo FROM transcripts
         WHERE session_id = ? AND deleted_at IS NULL ORDER BY started_at_ms, id",
    )
    .bind(note)
    .fetch_all(db.pool())
    .await?)
}

/// What a correction changes in a note: all of it, or nothing when any of it
/// changed meanwhile.
#[derive(Clone, Debug, Default)]
pub struct Correction {
    /// The page, its text and format now, and the new text.
    pub summaries: Vec<(String, String, String, String)>,
    /// The transcript now, with its new words and text.
    pub transcripts: Vec<(TranscriptText, String, String)>,
    pub title: Option<(String, String)>,
}

pub async fn correct_note(db: &Db, note: &str, correction: Correction) -> anyhow::Result<()> {
    let summaries = correction
        .summaries
        .into_iter()
        .map(|(id, body, format, text)| {
            anyhow::Ok(SessionDocumentUpdate {
                id,
                current_body: body,
                current_body_format: format,
                next_body: document(&text)?.to_string(),
            })
        })
        .collect::<Result<_, _>>()?;
    let request = SessionContentCorrectionsRequest {
        session_id: note.to_owned(),
        summaries,
        transcripts: correction
            .transcripts
            .into_iter()
            .map(|(now, words, memo)| TranscriptCorrection {
                id: now.id,
                current_words_json: now.words_json,
                current_memo: now.memo,
                next_words_json: words,
                next_memo: memo,
            })
            .collect(),
        title: correction
            .title
            .map(|(current_title, next_title)| TitleCorrection {
                current_title,
                next_title,
            }),
    };
    apply_session_content_corrections(db.pool(), request)
        .await
        .map_err(anyhow::Error::msg)
}

#[derive(Debug, thiserror::Error)]
pub enum MoveRefusal {
    #[error("The source meeting could not be loaded.")]
    NoSource,
    #[error("The target meeting could not be loaded.")]
    NoTarget,
    #[error("The source meeting has no recording, transcript, or notes to move.")]
    Nothing,
    #[error(
        "The target meeting already has a recording or transcript. Move into an empty meeting, or delete the existing recording first."
    )]
    Taken,
    #[error("The move could not be completed. Nothing was changed.")]
    Failed(#[from] anyhow::Error),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Moved {
    pub from: String,
    pub to: String,
    pub recording: bool,
    pub transcripts: usize,
    pub summaries: usize,
    pub notes: bool,
    pub tasks: i64,
}

/// Puts what a meeting has in another one that has no recording.
pub async fn move_contents(
    db: &Db,
    files: &FsSyncCore,
    source: &str,
    target: &str,
) -> Result<Moved, MoveRefusal> {
    let from = read_note(db, source).await?.ok_or(MoveRefusal::NoSource)?;
    let to = read_note(db, target).await?.ok_or(MoveRefusal::NoTarget)?;
    let transcripts = transcript_texts(db, source).await?.len();
    let tasks: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM action_items WHERE session_id = ? AND deleted_at IS NULL",
    )
    .bind(source)
    .fetch_one(db.pool())
    .await
    .context("count the tasks")?;
    let recorded = recording(files, source)?.is_some();
    let notes = !matches!(from.markdown.trim(), "" | "&nbsp;");
    if !recorded && transcripts == 0 && from.summaries.is_empty() && !notes && tasks == 0 {
        return Err(MoveRefusal::Nothing);
    }
    if recording(files, target)?.is_some() || !transcript_texts(db, target).await?.is_empty() {
        return Err(MoveRefusal::Taken);
    }
    let copied = recorded && copy_recording(db, files, source, target).await?;
    let text = [&to.markdown, &from.markdown]
        .map(|text| text.trim())
        .into_iter()
        .filter(|text| !matches!(*text, "" | "&nbsp;"))
        .collect::<Vec<_>>()
        .join("\n\n");
    let request = MoveSessionContentsRequest {
        source_session_id: source.to_owned(),
        target_session_id: target.to_owned(),
        rewrite_audio_ids: copied,
        next_target_note: notes
            .then(|| document(&text).map(|document| document.to_string()))
            .transpose()?,
        empty_source_note: notes.then(|| EMPTY_NOTE.to_owned()),
    };
    if let Err(error) = move_session_contents(db.pool(), request).await {
        if copied && let Err(error) = super::delete_recording(db, files, target).await {
            tracing::error!(%error, "a copied recording stayed");
        }
        return Err(anyhow::Error::msg(error).into());
    }
    if copied && let Err(error) = super::delete_recording(db, files, source).await {
        tracing::error!(%error, "a moved recording stayed in the old note too");
    }
    Ok(Moved {
        from: from.title,
        to: to.title,
        recording: copied,
        transcripts,
        summaries: from.summaries.len(),
        notes,
        tasks,
    })
}

async fn copy_recording(
    db: &Db,
    files: &FsSyncCore,
    source: &str,
    target: &str,
) -> anyhow::Result<bool> {
    let (from, to) = (
        files.resolve_session_dir(source)?,
        files.resolve_session_dir(target)?,
    );
    if !tokio::task::spawn_blocking(move || audio::copy(&from, &to)).await?? {
        return Ok(false);
    }
    list_recording(db, files, target).await?;
    let status: Option<String> = sqlx::query_scalar(
        "SELECT json_extract(metadata_json, '$.transcript_status') FROM session_attachments
         WHERE id = ? AND json_valid(metadata_json)",
    )
    .bind(anlg_db_app::session_audio_attachment_id(source))
    .fetch_optional(db.pool())
    .await?
    .flatten();
    if status.as_deref() == Some("complete") {
        let mut write = db.pool().acquire().await?;
        anlg_db_app::mark_session_audio_transcription_complete(&mut write, target).await?;
    }
    Ok(true)
}

const LISTS: [&str; 3] = ["bulletList", "orderedList", "taskList"];

/// A block of a document, told from others by its text.
#[derive(Clone)]
struct Block {
    node: Value,
    key: String,
    /// The keys of a list's items.
    points: HashSet<String>,
}

fn is_list(node: &Value) -> bool {
    node["type"].as_str().is_some_and(|it| LISTS.contains(&it))
}

fn blocks(parent: &Value) -> Vec<Block> {
    let top = parent["type"] == "doc";
    let nodes = parent["content"].as_array().into_iter().flatten();
    nodes
        .map(|node| {
            let wrapped = if top {
                node.clone()
            } else {
                with_content(parent, vec![node.clone()])
            };
            Block {
                key: markdown(&json!({"type": "doc", "content": [wrapped]})),
                points: if is_list(node) {
                    blocks(node).into_iter().map(|item| item.key).collect()
                } else {
                    HashSet::new()
                },
                node: node.clone(),
            }
        })
        .filter(|block| {
            !block.key.is_empty()
                || block.node["type"] != "paragraph"
                || block.node["content"].is_array()
        })
        .collect()
}

fn with_content(node: &Value, content: Vec<Value>) -> Value {
    let mut node = node.clone();
    node["content"] = Value::Array(content);
    node
}

fn same_blocks(one: &[Block], other: &[Block]) -> bool {
    one.len() == other.len()
        && one
            .iter()
            .zip(other)
            .all(|(one, other)| one.key == other.key)
}

/// Whether `all` has every one of `some`, in order, maybe with more between.
fn contains(all: &[Block], some: &[Block]) -> bool {
    let mut next = some.iter().peekable();
    for block in all {
        next.next_if(|wanted| wanted.key == block.key);
    }
    next.peek().is_none()
}

fn same_list(one: &[Block], other: &[Block]) -> bool {
    matches!((one, other), ([one], [other])
        if one.node["type"] == other.node["type"] && is_list(&one.node))
}

/// The same block, or the same list with some of its points changed.
fn alike(one: &Block, other: &Block) -> bool {
    one.key == other.key
        || (one.node["type"] == other.node["type"] && !one.points.is_disjoint(&other.points))
}

/// The pairs of the longest run of blocks that both sides have, in order.
fn pairs(left: &[Block], right: &[Block]) -> Vec<(usize, usize)> {
    let alike: Vec<Vec<bool>> = left
        .iter()
        .map(|one| right.iter().map(|other| alike(one, other)).collect())
        .collect();
    let mut lengths = vec![vec![0u32; right.len() + 1]; left.len() + 1];
    for i in (0..left.len()).rev() {
        for j in (0..right.len()).rev() {
            lengths[i][j] = if alike[i][j] {
                lengths[i + 1][j + 1] + 1
            } else {
                lengths[i + 1][j].max(lengths[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut pairs = Vec::new();
    while i < left.len() && j < right.len() {
        if alike[i][j] {
            pairs.push((i, j));
            i += 1;
            j += 1;
        } else if lengths[i + 1][j] >= lengths[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    pairs
}

fn nodes(blocks: &[Block]) -> impl Iterator<Item = Value> {
    blocks.iter().map(|block| block.node.clone())
}

/// What a model wrote in place of `before`, with every block that it left as it
/// was taken from there: its text has no room for the sources of a point.
fn keep_unchanged(before: &Value, after: &Value) -> Value {
    let (left, right) = (blocks(before), blocks(after));
    let mut kept = Vec::new();
    let (mut i, mut j) = (0, 0);
    let end = (left.len(), right.len());
    for (next_i, next_j) in pairs(&left, &right).into_iter().chain([end]) {
        let (old, new) = (&left[i..next_i], &right[j..next_j]);
        if same_list(old, new) {
            kept.push(keep_unchanged(&old[0].node, &new[0].node));
        } else {
            kept.extend(nodes(new));
        }
        if let (Some(old), Some(new)) = (left.get(next_i), right.get(next_j)) {
            kept.push(if old.key == new.key {
                old.node.clone()
            } else {
                keep_unchanged(&old.node, &new.node)
            });
        }
        i = next_i + 1;
        j = next_j + 1;
    }
    with_content(after, kept)
}

/// `current` with everything that went from `before` to `after` taken back,
/// except where someone wrote over it. Says whether there was such a place.
fn undo_change(before: &Value, after: &Value, current: &Value) -> (Value, bool) {
    let mut kept_edits = false;
    let mut content = undo_blocks(before, after, current, &mut kept_edits);
    if content.is_empty() {
        content.push(json!({"type": "paragraph"}));
    }
    (with_content(current, content), kept_edits)
}

fn undo_blocks(
    before: &Value,
    after: &Value,
    current: &Value,
    kept_edits: &mut bool,
) -> Vec<Value> {
    let (base, old, now) = (blocks(after), blocks(before), blocks(current));
    let in_old: std::collections::HashMap<_, _> = pairs(&base, &old).into_iter().collect();
    let in_now: std::collections::HashMap<_, _> = pairs(&base, &now).into_iter().collect();
    let stable = (0..base.len())
        .filter_map(|index| Some((index, *in_old.get(&index)?, *in_now.get(&index)?)))
        .chain([(base.len(), old.len(), now.len())]);
    let mut out = Vec::new();
    let mut undo_list = |out: &mut Vec<Value>, base: &Block, old: &Block, now: &Block| {
        let items = undo_blocks(&old.node, &base.node, &now.node, kept_edits);
        if !items.is_empty() {
            out.push(with_content(&now.node, items));
        }
    };
    let mut wrote_over = false;
    let mut from = (0, 0, 0);
    for to in stable {
        let base_gap = &base[from.0..to.0];
        let old_gap = &old[from.1..to.1];
        let now_gap = &now[from.2..to.2];
        if same_blocks(now_gap, base_gap) {
            out.extend(nodes(old_gap));
        } else if same_blocks(base_gap, old_gap) || same_blocks(now_gap, old_gap) {
            out.extend(nodes(now_gap));
        } else if base_gap.is_empty() {
            // The change took text out here and someone wrote more: both stay.
            out.extend(nodes(old_gap).chain(nodes(now_gap)));
        } else if same_list(base_gap, old_gap) && same_list(base_gap, now_gap) {
            undo_list(&mut out, &base_gap[0], &old_gap[0], &now_gap[0]);
        } else if contains(now_gap, base_gap) {
            // Someone only wrote around the change.
            let mut next = 0;
            for block in now_gap {
                if base_gap.get(next).is_none_or(|it| it.key != block.key) {
                    out.push(block.node.clone());
                } else {
                    if next == 0 {
                        out.extend(nodes(old_gap));
                    }
                    next += 1;
                }
            }
        } else {
            out.extend(nodes(now_gap));
            wrote_over = true;
        }
        if let (Some(base), Some(old), Some(now)) = (base.get(to.0), old.get(to.1), now.get(to.2)) {
            if base.key == old.key {
                out.push(now.node.clone());
            } else if base.key == now.key {
                out.push(old.node.clone());
            } else {
                undo_list(&mut out, base, old, now);
            }
        }
        from = (to.0 + 1, to.1 + 1, to.2 + 1);
    }
    *kept_edits |= wrote_over;
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{Store, create_note, rename_note};

    fn doc(text: &str) -> Value {
        document(text).unwrap()
    }

    #[test]
    fn a_change_is_undone_but_not_what_was_written_since() {
        let before = doc("# Plan\n\nOne\n\n- a\n- b\n\nEnd");
        let after = doc("# Plan\n\nTwo\n\n- a\n- c\n\nEnd");
        let current = doc("# Plan\n\nTwo\n\n- a\n- c\n- mine\n\nEnd\n\nAlso mine");
        let (undone, kept) = undo_change(&before, &after, &current);
        assert_eq!(
            markdown(&undone),
            markdown(&doc(
                "# Plan\n\nOne\n\n- a\n- b\n- mine\n\nEnd\n\nAlso mine"
            ))
        );
        assert!(!kept);

        let current = doc("# Plan\n\nTwo, I say\n\n- a\n- c\n\nEnd");
        let (undone, kept) = undo_change(&before, &after, &current);
        assert_eq!(
            markdown(&undone),
            markdown(&doc("# Plan\n\nTwo, I say\n\n- a\n- b\n\nEnd"))
        );
        assert!(kept);
    }

    #[test]
    fn blocks_a_model_left_alone_keep_what_its_text_has_no_room_for() {
        let before = json!({"type": "doc", "content": [
            {"type": "paragraph", "attrs": {"mine": 1}, "content": [{"type": "text", "text": "Same"}]},
            {"type": "paragraph", "content": [{"type": "text", "text": "Old"}]},
        ]});
        let kept = keep_unchanged(&before, &doc("Same\n\nNew"));
        assert_eq!(kept["content"][0], before["content"][0]);
        assert_eq!(markdown(&kept), "Same\n\nNew");
    }

    async fn note_with_summary(db: &Db) -> (String, String) {
        let note = create_note(db, "").await.unwrap();
        rename_note(db, &note, "Kickoff").await.unwrap();
        let page = anlg_note_summaries::ensure_summary(db.pool(), &note, "", "Summary")
            .await
            .unwrap();
        sqlx::query("UPDATE session_documents SET body = ?, updated_at = ? WHERE id = ?")
            .bind(doc("# Kickoff\n\nWe start.").to_string())
            .bind("2026-01-01T00:00:00.000Z")
            .bind(&page.id)
            .execute(db.pool())
            .await
            .unwrap();
        (note, page.id)
    }

    async fn summary_of(db: &Db, note: &str) -> String {
        let note = read_note(db, note).await.unwrap().unwrap();
        note.summaries[0].markdown.trim().to_owned()
    }

    #[test]
    fn a_summary_is_edited_at_once_unless_someone_changed_it_since() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        store.block_on(|db| async move {
            let (note, page) = note_with_summary(&db).await;
            let asked_at = chrono::Utc::now().timestamp_millis() - 1;
            let edit = |text: &'static str| edit_summary(&db, &note, &page, text, asked_at);
            let SummaryEdit::Applied(id) = edit("We start in May.").await.unwrap() else {
                panic!("it was not applied");
            };
            assert_eq!(
                summary_of(&db, &note).await,
                "# Kickoff\n\nWe start in May."
            );
            assert_eq!(
                edit("We start in May.").await.unwrap(),
                SummaryEdit::Unchanged
            );
            let shown = shown_summary_edit(&db, &page).await.unwrap().unwrap();
            assert_eq!(shown.id, id);
            assert!(shown.before.contains("We start.") && shown.after.contains("in May"));
            assert_eq!(undo_summary_edit(&db, &id).await.unwrap(), Undone::Whole);
            assert_eq!(summary_of(&db, &note).await, "# Kickoff\n\nWe start.");
            assert_eq!(undo_summary_edit(&db, &id).await.unwrap(), Undone::Nothing);
            // The undo is a change of the person's, made after the question.
            assert_eq!(edit("We stop.").await.unwrap(), SummaryEdit::NeedsReview);
        });
    }

    #[test]
    fn a_proposal_is_applied_only_over_the_text_it_was_made_for() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        store.block_on(|db| async move {
            let (note, _) = note_with_summary(&db).await;
            let proposal = |id: &str| Proposal {
                call: id.into(),
                id: id.into(),
                note: note.clone(),
                of: EditOf::Memo,
                page: note.clone(),
                current: String::new(),
                proposed: "Agenda".into(),
            };
            let memo = || async { read_note(&db, &note).await.unwrap().unwrap().markdown };
            propose_edit(&db, &proposal("one")).await.unwrap();
            propose_edit(&db, &proposal("two")).await.unwrap();
            propose_edit(&db, &proposal("three")).await.unwrap();
            decline_edit(&db, "one").await.unwrap();
            assert!(apply_edit(&db, "one").await.is_err());
            assert_eq!(memo().await, "");
            tokio::time::sleep(std::time::Duration::from_millis(3)).await;
            apply_edit(&db, "two").await.unwrap();
            assert_eq!(memo().await, "Agenda");
            assert!(apply_edit(&db, "three").await.is_err());
        });
    }

    #[test]
    fn the_text_of_a_meeting_moves_to_another() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        let files = store.files();
        store.block_on(|db| async move {
            let (note, _) = note_with_summary(&db).await;
            let target = create_note(&db, "").await.unwrap();
            let moved = move_contents(&db, &files, &note, &target).await.unwrap();
            assert_eq!(
                (moved.summaries, moved.notes, moved.recording),
                (1, false, false)
            );
            assert_eq!(summary_of(&db, &target).await, "# Kickoff\n\nWe start.");
            let again = move_contents(&db, &files, &note, &target).await;
            assert!(matches!(again, Err(MoveRefusal::Nothing)));
        });
    }
}
