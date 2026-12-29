use std::sync::LazyLock;

use regex::Regex;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use unicode_normalization::UnicodeNormalization as _;

use super::{Outcome, Question, Toolbox, error, failed, object};
use crate::{
    store::{
        self, Correction, EditOf, NoteReading, Proposal, Settings, SummaryEdit, SummaryText,
        read_note, transcript_texts,
    },
    views::settings,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Edit {
    #[serde(default)]
    session_id: Option<String>,
    #[serde(default)]
    enhanced_note_id: Option<String>,
    content: String,
}

#[derive(Clone, Copy, Default, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Target {
    Summary,
    Transcript,
    #[default]
    SummaryAndTranscript,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Correct {
    #[serde(default)]
    session_id: Option<String>,
    #[serde(default)]
    target: Target,
    #[serde(default)]
    enhanced_note_id: Option<String>,
    old_text: String,
    new_text: String,
    #[serde(default)]
    dictionary_terms: Vec<String>,
}

#[derive(Deserialize)]
pub(super) struct Rename {
    meeting_id: String,
    title: String,
}

fn summary_title(summary: &SummaryText) -> &str {
    match summary.title.trim() {
        "" => "Summary",
        title => title,
    }
}

fn candidates(note: &NoteReading) -> Value {
    let summaries = note.summaries.iter().map(|summary| {
        let mut out = json!({
            "enhancedNoteId": summary.id,
            "title": summary_title(summary),
            "position": summary.order,
        });
        if !summary.template.is_empty() {
            out["templateId"] = json!(summary.template);
        }
        out
    });
    summaries.collect()
}

impl Toolbox {
    pub(super) async fn edit_memo(&self, call: &str, input: Edit) -> Outcome {
        let id = match self.note(input.session_id) {
            Ok(Some(id)) => id,
            Ok(None) => {
                return Ok(error(
                    "No active session selected. Provide sessionId explicitly when calling edit_memo.",
                ));
            }
            Err(refusal) => return Ok(error(refusal)),
        };
        let Some(note) = read_note(&self.db, &id).await.map_err(failed)? else {
            return Ok(error("Session not found."));
        };
        let page = store::memo_page(&self.db, &id).await.map_err(failed)?;
        self.review_edit(Proposal {
            id: uuid::Uuid::new_v4().to_string(),
            call: call.to_owned(),
            note: id,
            of: EditOf::Memo,
            page,
            current: note.markdown,
            proposed: input.content,
        })
        .await
    }

    pub(super) async fn edit_summary(&self, call: &str, input: Edit) -> Outcome {
        let id = match self.note(input.session_id) {
            Ok(Some(id)) => id,
            Ok(None) => {
                return Ok(error(
                    "No active session selected. Provide sessionId explicitly when calling edit_summary.",
                ));
            }
            Err(refusal) => return Ok(error(refusal)),
        };
        let note = read_note(&self.db, &id).await.map_err(failed)?;
        let Some(note) = note.filter(|note| !note.summaries.is_empty()) else {
            return Ok(error("No summaries found for this session"));
        };
        let find = |page: &str| note.summaries.iter().find(|summary| summary.id == page);
        let summary = match input.enhanced_note_id.as_deref() {
            Some(page) => match find(page) {
                Some(summary) => Some(summary),
                None => {
                    let mut output = error("That summary does not belong to the target session.");
                    output["candidates"] = candidates(&note);
                    return Ok(output);
                }
            },
            None => self
                .shown_summary(&id)
                .and_then(find)
                .or_else(|| note.summaries.iter().find(|it| it.template.is_empty()))
                .or_else(|| note.summaries.first().filter(|_| note.summaries.len() == 1)),
        };
        let Some(summary) = summary else {
            let mut output = error(
                "Multiple summaries exist for this session. Specify enhancedNoteId explicitly.",
            );
            output["candidates"] = candidates(&note);
            return Ok(output);
        };
        let settings = Settings::load(&self.db).await.map_err(failed)?;
        if !settings.is_on("chat_review_summary_edits") {
            let edit =
                store::edit_summary(&self.db, &id, &summary.id, &input.content, self.started_at);
            match edit.await {
                Ok(SummaryEdit::Applied(edit)) => {
                    return Ok(json!({"status": "applied", "editId": edit}));
                }
                Ok(SummaryEdit::Unchanged) => return Ok(json!({"status": "applied"})),
                Ok(SummaryEdit::NeedsReview) => {}
                Err(error) => {
                    tracing::error!(%error, "a summary was not edited");
                    return Ok(self::error("Failed to apply the summary edit."));
                }
            }
        }
        let latest = read_note(&self.db, &id).await.map_err(failed)?;
        let latest = latest.into_iter().flat_map(|note| note.summaries);
        let current = latest.into_iter().find(|it| it.id == summary.id);
        self.review_edit(Proposal {
            id: uuid::Uuid::new_v4().to_string(),
            call: call.to_owned(),
            note: id,
            of: EditOf::Summary,
            page: summary.id.clone(),
            current: current.map(|it| it.markdown).unwrap_or_default(),
            proposed: input.content,
        })
        .await
    }

    fn shown_summary(&self, note: &str) -> Option<&str> {
        let (of, page) = self.summary.as_ref()?;
        (of == note).then_some(&**page)
    }

    /// Changes the text only once the person agrees.
    async fn review_edit(&self, proposal: Proposal) -> Outcome {
        let (id, what) = match proposal.of {
            EditOf::Memo => (proposal.id.clone(), "memo"),
            EditOf::Summary => (proposal.id.clone(), "summary"),
        };
        if let Err(error) = store::propose_edit(&self.db, &proposal).await {
            tracing::error!(%error, "a proposed edit was not kept");
            return Ok(self::error(&format!(
                "Failed to save the proposed {what} edit."
            )));
        }
        if !self.ask(Question::Edit(proposal)).await {
            store::decline_edit(&self.db, &id).await.map_err(failed)?;
            return Ok(json!({"status": "declined"}));
        }
        Ok(match store::apply_edit(&self.db, &id).await {
            Ok(()) => json!({"status": "applied"}),
            Err(error) => {
                tracing::error!(%error, "an edit was not applied");
                self::error(&format!("Failed to apply the {what} edit."))
            }
        })
    }

    pub(super) async fn rename_meeting(&self, input: Rename) -> Outcome {
        let id = input.meeting_id;
        if let Some(refusal) = self.reach.refusal(&id) {
            return Err(refusal.into());
        }
        let title = input.title.trim();
        if title.is_empty() {
            return Err("The title is empty.".into());
        }
        let Some(note) = read_note(&self.db, &id).await.map_err(failed)? else {
            return Ok(json!({"status": "not_found", "meeting_id": id}));
        };
        let correction = Correction {
            title: Some((note.title.clone(), title.to_owned())),
            ..Correction::default()
        };
        store::correct_note(&self.db, &id, correction)
            .await
            .map_err(failed)?;
        Ok(json!({
            "status": "renamed", "meeting_id": id, "previous_title": note.title, "title": title,
        }))
    }

    pub(super) async fn correct(&self, input: Correct) -> Outcome {
        let named = input.session_id.is_some();
        let id = match self.note(input.session_id) {
            Ok(Some(id)) => id,
            Ok(None) => {
                return Ok(error(
                    "No active session selected. Provide sessionId explicitly when calling apply_session_correction.",
                ));
            }
            Err(refusal) => return Ok(error(refusal)),
        };
        let with_id = |status: &str, message: &str| {
            Ok(json!({"status": status, "message": message, "sessionId": id}))
        };
        let (old, new) = (&*input.old_text, input.new_text.trim());
        if new.is_empty() {
            return with_id("error", "Replacement text cannot be blank.");
        }
        if old.is_empty() {
            return with_id("error", "The text to replace cannot be blank.");
        }
        let Some(note) = read_note(&self.db, &id).await.map_err(failed)? else {
            return with_id("error", "The target session could not be loaded.");
        };
        let page = input.enhanced_note_id.or_else(|| {
            let shown = self.shown_summary(&id).filter(|_| !named);
            shown.map(str::to_owned)
        });
        let mut in_summary = input.target != Target::Transcript;
        let in_transcript = input.target != Target::Summary;
        if let Some(page) = &page
            && in_summary
            && !note.summaries.iter().any(|summary| summary.id == *page)
        {
            if input.target == Target::Summary {
                return with_id(
                    "error",
                    "The requested summary does not belong to the target session.",
                );
            }
            in_summary = false;
        }

        let mut correction = Correction::default();
        let mut summary_changes = Vec::new();
        let mut transcript_changes = Vec::new();
        let mut title_change = Value::Null;
        if in_summary {
            for summary in &note.summaries {
                if page.as_ref().is_some_and(|page| *page != summary.id) {
                    continue;
                }
                let (text, count) = replace_exact(&summary.markdown, old, new);
                if count > 0 {
                    summary_changes.push(json!({
                        "enhancedNoteId": summary.id,
                        "title": summary_title(summary),
                        "replacements": count,
                    }));
                    let (id, body) = (summary.id.clone(), summary.body.clone());
                    correction
                        .summaries
                        .push((id, body, summary.format.clone(), text));
                }
            }
            let (title, count) = replace_exact(&note.title, old, new);
            if count > 0 && title != note.title {
                title_change = json!({"replacements": count, "nextTitle": title});
                correction.title = Some((note.title.clone(), title));
            }
        }
        if in_transcript && !words_of(new).is_empty() {
            for transcript in transcript_texts(&self.db, &id).await.map_err(failed)? {
                let words: Vec<Value> =
                    serde_json::from_str(&transcript.words_json).unwrap_or_default();
                let words: Vec<_> = words.into_iter().map(object).collect();
                let has_words = !words.is_empty();
                let (words, in_words) = replace_words(words, old, new);
                let (memo, in_memo) = replace_said(&transcript.memo, old, new);
                let half =
                    has_words && !transcript.memo.is_empty() && (in_words == 0 || in_memo == 0);
                if in_words + in_memo == 0 || half {
                    continue;
                }
                transcript_changes.push(json!({
                    "transcriptId": transcript.id,
                    "wordReplacements": in_words,
                    "memoReplacements": in_memo,
                }));
                let words = if in_words > 0 {
                    json!(words).to_string()
                } else {
                    transcript.words_json.clone()
                };
                correction.transcripts.push((transcript, words, memo));
            }
        }
        if summary_changes.is_empty() && transcript_changes.is_empty() && title_change.is_null() {
            return with_id(
                "not_found",
                "No exact match found. Read the note and call apply_session_correction with the exact current text.",
            );
        }
        if let Err(error) = store::correct_note(&self.db, &id, correction).await {
            tracing::error!(%error, "a correction was not applied");
            return with_id(
                "error",
                "The note changed before the correction could be committed. Read the note and retry.",
            );
        }

        let mut messages = Vec::new();
        let missing: Vec<_> = [
            (in_summary && summary_changes.is_empty() && title_change.is_null())
                .then_some("summary"),
            (in_transcript && transcript_changes.is_empty()).then_some("transcript"),
        ]
        .into_iter()
        .flatten()
        .collect();
        if !missing.is_empty() {
            messages.push(format!(
                "Applied correction where matched, but no matching {} text was found.",
                missing.join(" or ")
            ));
        }
        let added = match self.learn(&input.dictionary_terms).await {
            Ok(added) => added,
            Err(error) => {
                tracing::error!(%error, "the terms of a correction were not kept");
                messages.push(
                    "The correction was applied, but dictionary terms could not be saved.".into(),
                );
                Vec::new()
            }
        };
        let mut output = json!({
            "status": if missing.is_empty() { "applied" } else { "partial" },
            "sessionId": id,
            "summaryChanges": summary_changes,
            "transcriptChanges": transcript_changes,
            "titleChange": title_change,
            "dictionaryChanges": {"addedTerms": added},
        });
        if !messages.is_empty() {
            output["message"] = messages.join(" ").into();
        }
        Ok(output)
    }

    /// Adds terms to the dictionary, and says which were new.
    async fn learn(&self, terms: &[String]) -> anyhow::Result<Vec<String>> {
        if terms.is_empty() {
            return Ok(Vec::new());
        }
        let mut settings = Settings::load(&self.db).await?;
        let mut added = Vec::new();
        for term in terms {
            let one = std::slice::from_ref(term);
            let (values, new, _) = settings::with_more_terms(&settings, one, &[]);
            if new > 0 {
                added.push(term.trim().to_owned());
                for (key, value) in values {
                    settings.set(key, value.clone());
                    store::set_setting(&self.db, key, value).await?;
                }
            }
        }
        Ok(added)
    }
}

fn replace_exact(text: &str, old: &str, new: &str) -> (String, usize) {
    match text.matches(old).count() {
        0 => (text.to_owned(), 0),
        count => (text.replace(old, new), count),
    }
}

/// Replaces it in any case, but not inside of a word.
fn replace_whole(text: &str, old: &str, new: &str) -> (String, usize) {
    let Ok(find) = Regex::new(&format!("(?i){}", regex::escape(old))) else {
        return (text.to_owned(), 0);
    };
    let mut out = String::new();
    let (mut kept, mut count) = (0, 0);
    for found in find.find_iter(text) {
        let before = text[..found.start()].chars().next_back();
        let after = text[found.end()..].chars().next();
        if before.is_some_and(char::is_alphanumeric) || after.is_some_and(char::is_alphanumeric) {
            continue;
        }
        out.push_str(&text[kept..found.start()]);
        out.push_str(new);
        kept = found.end();
        count += 1;
    }
    out.push_str(&text[kept..]);
    (out, count)
}

fn words_of(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(|word| {
            let trimmed = word.trim_matches(|letter: char| !letter.is_alphanumeric());
            if trimmed.is_empty() { word } else { trimmed }.to_owned()
        })
        .collect()
}

/// A word without what two ways of writing it can differ in.
fn plain(word: &str) -> String {
    let word: String = word.nfkc().collect();
    word.to_lowercase()
        .chars()
        .filter(|letter| letter.is_alphanumeric())
        .collect()
}

fn plain_words(text: &str) -> Vec<String> {
    let words = words_of(text).into_iter().map(|word| plain(&word));
    words.filter(|word| !word.is_empty()).collect()
}

type Word = Map<String, Value>;

fn word_text(word: &Word) -> &str {
    word.get("text").and_then(Value::as_str).unwrap_or_default()
}

/// The new words in the time of the ones that they replace.
fn in_place_of(old: &[Word], new: &[String]) -> Vec<Word> {
    let (Some(first), Some(last)) = (old.first(), old.last()) else {
        return Vec::new();
    };
    let start = first.get("start_ms").and_then(Value::as_f64);
    let end = last.get("end_ms").and_then(Value::as_f64).or(start);
    let step = match (start, end) {
        (Some(start), Some(end)) => (end - start).max(0.) / new.len() as f64,
        _ => 0.,
    };
    let id = first.get("id").and_then(Value::as_str).unwrap_or("word");
    let words = new.iter().enumerate().map(|(index, text)| {
        let mut word = first.clone();
        word.insert("text".into(), json!(text));
        if index > 0 {
            word.insert("id".into(), json!(format!("{id}:correction:{index}")));
        }
        if let Some(start) = start {
            let at = |index: usize| (start + step * index as f64).round() as i64;
            word.insert("start_ms".into(), json!(at(index)));
            word.insert("end_ms".into(), json!(at(index + 1)));
        }
        word
    });
    words.collect()
}

fn replace_words(words: Vec<Word>, old: &str, new: &str) -> (Vec<Word>, usize) {
    let (target, new_words) = (plain_words(old), words_of(new));
    if target.is_empty() || new_words.is_empty() || target.len() > words.len() {
        return (words, 0);
    }
    let mut next = Vec::with_capacity(words.len());
    let (mut index, mut count) = (0, 0);
    while index < words.len() {
        if target.len() == 1 && new_words.len() == 1 {
            let (text, found) = replace_whole(word_text(&words[index]), old, new);
            if found > 0 {
                let mut word = words[index].clone();
                word.insert("text".into(), json!(text));
                next.push(word);
                count += found;
                index += 1;
                continue;
            }
        }
        let here = words[index..].iter().take(target.len());
        let same = here.clone().count() == target.len()
            && here
                .zip(&target)
                .all(|(word, wanted)| plain(word_text(word)) == *wanted);
        if same {
            next.extend(in_place_of(&words[index..index + target.len()], &new_words));
            index += target.len();
            count += 1;
        } else {
            next.push(words[index].clone());
            index += 1;
        }
    }
    (next, count)
}

static WORDS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\p{L}\p{N}]+(?:['’_-][\p{L}\p{N}]+)*").expect("words"));

/// Replaces a phrase whatever stands between its words.
fn replace_phrase(text: &str, old: &str, new: &str) -> (String, usize) {
    let target = plain_words(old);
    let words: Vec<_> = WORDS
        .find_iter(text)
        .map(|found| (plain(found.as_str()), found.range()))
        .collect();
    let mut out = String::new();
    let (mut kept, mut index, mut count) = (0, 0, 0);
    while !target.is_empty() && index + target.len() <= words.len() {
        let here = &words[index..index + target.len()];
        if here.iter().zip(&target).all(|((word, _), it)| word == it) {
            out.push_str(&text[kept..here[0].1.start]);
            out.push_str(new);
            kept = here[here.len() - 1].1.end;
            index += target.len();
            count += 1;
        } else {
            index += 1;
        }
    }
    out.push_str(&text[kept..]);
    (out, count)
}

fn replace_said(text: &str, old: &str, new: &str) -> (String, usize) {
    let one_word = plain_words(old).len() == 1 && words_of(new).len() == 1;
    let replaced = if one_word {
        replace_whole(text, old, new)
    } else {
        replace_exact(text, old, new)
    };
    if replaced.1 > 0 {
        replaced
    } else {
        replace_phrase(text, old, new)
    }
}
