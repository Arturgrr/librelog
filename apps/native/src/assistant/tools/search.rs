use std::collections::HashSet;

use anlg_db_core::Db;
use anlg_template_app::{ContextBlock, Participant, SessionContext, Template, render};
use chrono::{DateTime, Days, Local, NaiveTime, TimeZone as _};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Outcome, Toolbox, failed};
use crate::store::{
    NoteReading, meeting_capture_lines, read_note, read_transcript, transcript_texts,
};

const RESULTS: usize = 5;
const MOST_RESULTS: usize = 10;
/// How much around a match is shown.
const AROUND: usize = 180;
const SNIPPETS: usize = 3;
/// A question limited to some meetings is searched wider, as what is outside
/// goes away afterwards.
const DAY: i64 = 24 * 60 * 60 * 1000;

#[derive(Deserialize)]
pub(super) struct SearchContent {
    query: String,
    #[serde(default)]
    meeting_ids: Option<Vec<String>>,
    #[serde(default)]
    limit: Option<usize>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct FindRelated {
    meeting_id: Option<String>,
    limit: Option<usize>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct SearchMeetings {
    query: String,
    filters: Option<Filters>,
    limit: Option<usize>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Filters {
    created_at: Option<Created>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum Created {
    Absolute {
        gte: Option<f64>,
        lte: Option<f64>,
        gt: Option<f64>,
        lt: Option<f64>,
        eq: Option<f64>,
    },
    Relative {
        recent_days: u64,
    },
}

impl Created {
    fn holds(&self, ms: i64) -> bool {
        match *self {
            Self::Absolute {
                gte,
                lte,
                gt,
                lt,
                eq,
            } => {
                let ms = ms as f64;
                eq.is_none_or(|it| ms == it)
                    && gte.is_none_or(|it| ms >= it)
                    && lte.is_none_or(|it| ms <= it)
                    && gt.is_none_or(|it| ms > it)
                    && lt.is_none_or(|it| ms < it)
            }
            Self::Relative { recent_days } => {
                let today = Local::now().date_naive();
                let first = today - Days::new(recent_days.saturating_sub(1).min(36_500));
                let start = |day: chrono::NaiveDate| {
                    let start = Local.from_local_datetime(&day.and_time(NaiveTime::MIN));
                    start.earliest().map(|start| start.timestamp_millis())
                };
                start(first).is_some_and(|first| ms >= first)
                    && start(today + Days::new(1)).is_none_or(|end| ms < end)
            }
        }
    }
}

/// A match, the best place first.
struct Match {
    id: String,
    title: String,
    created_at: String,
    score: usize,
    snippets: Vec<(String, String)>,
}

fn title_of(note: &NoteReading) -> String {
    let title = note.title.trim();
    if title.is_empty() { "Untitled" } else { title }.to_owned()
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn ms(time: &str) -> i64 {
    DateTime::parse_from_rfc3339(time).map_or(0, |time| time.timestamp_millis())
}

/// The words of a question worth looking for on their own.
fn terms(query: &str) -> Vec<String> {
    let mut terms: Vec<String> = Vec::new();
    let query = query.to_lowercase();
    let inside = |letter: char| letter.is_alphanumeric() || "@-.".contains(letter);
    for term in query.split(|letter| !inside(letter)) {
        if term.chars().count() > 1 && !terms.iter().any(|other| other == term) {
            terms.push(term.to_owned());
        }
    }
    terms
}

/// A text with its lowercase form, which can have another length.
struct Haystack<'a> {
    text: &'a str,
    lower: String,
    /// Where each byte of the lowercase form comes from.
    from: Vec<usize>,
}

impl<'a> Haystack<'a> {
    fn new(text: &'a str) -> Self {
        let mut lower = String::with_capacity(text.len());
        let mut from = Vec::with_capacity(text.len());
        for (at, letter) in text.char_indices() {
            for small in letter.to_lowercase() {
                lower.push(small);
                from.resize(lower.len(), at);
            }
        }
        Self { text, lower, from }
    }

    fn snippet(&self, needle: &str) -> Option<String> {
        let at = self.lower.find(needle)?;
        let start = self.from[at];
        let end = self.from.get(at + needle.len()).copied();
        let end = end.unwrap_or(self.text.len());
        let before = self.text[..start].char_indices().rev().take(AROUND).last();
        let first = before.map_or(start, |(at, _)| at);
        let after = self.text[end..].char_indices().nth(AROUND);
        let last = after.map_or(self.text.len(), |(at, _)| end + at);
        Some(format!(
            "{}{}{}",
            if first > 0 { "..." } else { "" },
            one_line(&self.text[first..last]),
            if last < self.text.len() { "..." } else { "" },
        ))
    }
}

/// Everything of a note that can be searched, by name.
async fn sections(db: &Db, note: &NoteReading) -> anyhow::Result<Vec<(String, String)>> {
    let mut sections = vec![
        ("Raw note".to_owned(), note.markdown.clone()),
        ("Meeting chat".to_owned(), note.chat.join("\n")),
        (
            "Captures attached in the meeting".to_owned(),
            meeting_capture_lines(db, &note.id).await?,
        ),
    ];
    for summary in &note.summaries {
        let title = summary.title.trim();
        let title = if title.is_empty() {
            "Enhanced note"
        } else {
            title
        };
        sections.push((title.to_owned(), summary.markdown.clone()));
    }
    let mut said = Vec::new();
    for transcript in transcript_texts(db, &note.id).await? {
        let memo = transcript.memo.trim();
        said.push(if memo.is_empty() {
            let words: Vec<Value> =
                serde_json::from_str(&transcript.words_json).unwrap_or_default();
            let words: Vec<_> = words.iter().filter_map(|it| it["text"].as_str()).collect();
            one_line(&words.join(" "))
        } else {
            memo.to_owned()
        });
    }
    said.retain(|text| !text.is_empty());
    sections.push(("Transcript".to_owned(), said.join("\n\n")));
    sections.retain(|(_, text)| !text.trim().is_empty());
    Ok(sections)
}

async fn find_in(db: &Db, id: &str, query: &str) -> anyhow::Result<Option<Match>> {
    let Some(note) = read_note(db, id).await? else {
        return Ok(None);
    };
    let query = query.to_lowercase();
    let terms = terms(&query);
    let mut score = 0;
    let mut snippets = Vec::new();
    let title = title_of(&note);
    if title.to_lowercase().contains(&query) {
        score += 8;
        snippets.push(("Title".to_owned(), title.clone()));
    }
    let people: Vec<_> = note
        .people
        .iter()
        .map(|person| person.display_name.trim())
        .filter(|name| name.to_lowercase().contains(&query))
        .collect();
    if !people.is_empty() {
        score += 8;
        snippets.push(("Participants".to_owned(), people.join(", ")));
    }
    for (name, text) in sections(db, &note).await? {
        let text = Haystack::new(&text);
        let mut found = Vec::new();
        if let Some(snippet) = text.snippet(&query) {
            score += 20;
            found.push((name.clone(), snippet));
        }
        for term in &terms {
            if let Some(snippet) = text.snippet(term) {
                score += 3;
                if found.len() < SNIPPETS {
                    found.push((name.clone(), snippet));
                }
            }
        }
        snippets.extend(found);
    }
    snippets.truncate(SNIPPETS);
    Ok((score > 0).then_some(Match {
        id: note.id,
        title,
        created_at: note.created_at,
        score,
        snippets,
    }))
}

/// The best matches first, of all of `notes`.
async fn find(db: &Db, notes: &[String], query: &str) -> anyhow::Result<Vec<Match>> {
    let mut matches = Vec::new();
    for note in notes {
        matches.extend(find_in(db, note, query).await?);
    }
    matches.sort_by_key(|found| std::cmp::Reverse(found.score));
    Ok(matches)
}

/// A note as the model reads it: all of it, but for who may not see it.
pub async fn note_context(
    db: &Db,
    id: &str,
    now_ms: Option<i64>,
) -> anyhow::Result<Option<SessionContext>> {
    let Some(note) = read_note(db, id).await? else {
        return Ok(None);
    };
    let some = |text: String| Some(text).filter(|text| !text.trim().is_empty());
    let summaries: Vec<_> = note
        .summaries
        .iter()
        .map(|summary| &*summary.markdown)
        .filter(|text| !text.is_empty())
        .collect();
    let mut transcript = read_transcript(db, id).await?;
    if let (Some(transcript), Some(now)) = (&mut transcript, now_ms) {
        let began = transcript.started_at.and_then(|at| i64::try_from(at).ok());
        transcript.now_ms = began.map(|began| (now - began).max(0));
    }
    Ok(Some(SessionContext {
        session_id: Some(note.id),
        title: some(note.title),
        date: some(note.created_at),
        raw_content: some(note.markdown),
        enhanced_content: some(summaries.join("\n\n---\n\n")),
        meeting_chat: some(note.chat.join("\n")),
        transcript,
        participants: note
            .people
            .into_iter()
            .filter(|person| !person.display_name.is_empty())
            .map(|person| Participant {
                name: person.display_name,
                job_title: some(person.job_title),
                organization: some(person.organization_name.trim().to_owned()),
            })
            .collect(),
        event: None,
    }))
}

impl Toolbox {
    pub(super) async fn search_content(&self, input: SearchContent) -> Outcome {
        let query = input.query.trim();
        if query.is_empty() {
            return Ok(json!({
                "query": input.query, "results": [], "message": "Query is empty",
            }));
        }
        let mut notes = self.searchable().await?;
        if let Some(inside) = self.notes_of_folders().await? {
            notes.retain(|note| inside.contains(note));
        }
        if let Some(chosen) = input.meeting_ids.filter(|it| !it.is_empty()) {
            notes.retain(|note| chosen.contains(note));
        }
        let limit = input.limit.unwrap_or(RESULTS).clamp(1, MOST_RESULTS);
        let found = find(&self.db, &notes, query).await.map_err(failed)?;
        let results = found.into_iter().take(limit).map(|found| {
            let snippets = found.snippets.iter();
            let snippets =
                snippets.map(|(section, text)| json!({"section": section, "text": text}));
            json!({
                "meeting_id": found.id,
                "title": found.title,
                "date": found.created_at,
                "score": found.score,
                "snippets": snippets.collect::<Vec<_>>(),
            })
        });
        Ok(json!({
            "query": query,
            "scanned": notes.len(),
            "results": results.collect::<Vec<_>>(),
        }))
    }

    pub(super) async fn search_meetings(&self, input: SearchMeetings) -> Outcome {
        let created = input.filters.and_then(|filters| filters.created_at);
        let limit = input.limit.unwrap_or(RESULTS).min(MOST_RESULTS);
        let mut notes = self.searchable().await?;
        if let Some(inside) = self.notes_of_folders().await? {
            notes.retain(|note| inside.contains(note));
        }
        let times: Vec<(String, String, String)> =
            sqlx::query_as("SELECT id, title, created_at FROM sessions WHERE deleted_at IS NULL")
                .fetch_all(self.db.pool())
                .await
                .map_err(failed)?;
        let times: std::collections::HashMap<_, _> = times
            .into_iter()
            .map(|(id, title, created_at)| (id, (title, ms(&created_at))))
            .collect();
        let time = |note: &str| times.get(note).map_or(0, |(_, time)| *time);
        if let Some(created) = &created {
            notes.retain(|note| created.holds(time(note)));
        }
        let query = input.query.trim();
        let results: Vec<_> = if query.is_empty() {
            let title = |note: &String| times.get(note).map(|(title, _)| title.clone());
            notes
                .iter()
                .take(limit)
                .map(|note| {
                    json!({
                        "id": note, "title": title(note), "excerpt": "", "score": 0,
                        "created_at": time(note),
                    })
                })
                .collect()
        } else {
            let found = find(&self.db, &notes, query).await.map_err(failed)?;
            let excerpt = |found: &Match| found.snippets.first().map(|(_, text)| text.clone());
            found
                .iter()
                .take(limit)
                .map(|found| {
                    json!({
                        "id": found.id, "title": found.title, "excerpt": excerpt(found),
                        "score": found.score, "created_at": time(&found.id),
                    })
                })
                .collect()
        };
        Ok(json!({"results": results}))
    }

    pub(super) async fn find_related(&self, input: FindRelated) -> Outcome {
        let nothing = |message: &str, note: Option<&str>| {
            let mut output = json!({"status": "error", "message": message, "results": []});
            if let Some(note) = note {
                output["meeting_id"] = note.into();
            }
            Ok(output)
        };
        let note = match self.note(input.meeting_id) {
            Ok(Some(note)) => note,
            Ok(None) => return nothing("No meeting is currently open", None),
            Err(refusal) => return nothing(refusal, None),
        };
        let notes = self.searchable().await?;
        let base = if notes.contains(&note) {
            read_note(&self.db, &note).await.map_err(failed)?
        } else {
            None
        };
        let Some(base) = base else {
            return nothing(&format!("Could not read note {note}"), Some(&note));
        };
        let people: HashSet<_> = base.people.iter().map(|it| &*it.human_id).collect();
        let mut related = Vec::new();
        for other in &notes {
            if *other == note {
                continue;
            }
            let Some(other) = read_note(&self.db, other).await.map_err(failed)? else {
                continue;
            };
            let shared = other
                .people
                .iter()
                .filter(|person| people.contains(&*person.human_id));
            let mut reasons: Vec<_> = shared
                .map(|person| match person.display_name.trim() {
                    "" => "shared participant".to_owned(),
                    name => format!("shared participant: {name}"),
                })
                .collect();
            let mut score = reasons.len() as i64 * 8;
            let apart = (ms(&base.created_at) - ms(&other.created_at)).abs();
            if apart <= 7 * DAY {
                reasons.push("nearby date".to_owned());
                score += (7 - apart / DAY).max(1);
            }
            if score > 0 {
                related.push((score, other, reasons));
            }
        }
        related.sort_by_key(|(score, ..)| std::cmp::Reverse(*score));
        let limit = input.limit.unwrap_or(RESULTS).clamp(1, MOST_RESULTS);
        let results = related
            .into_iter()
            .take(limit)
            .map(|(score, note, reasons)| {
                json!({
                    "meeting_id": note.id,
                    "title": title_of(&note),
                    "date": note.created_at,
                    "score": score,
                    "reasons": reasons,
                })
            });
        Ok(json!({
            "status": "ok",
            "meeting_id": note,
            "title": title_of(&base),
            "results": results.collect::<Vec<_>>(),
        }))
    }

    pub(super) async fn search_by_meaning(&self, _input: Value) -> Outcome {
        Ok(json!({
            "status": "unavailable",
            "message": "Search by meaning is off. It can be turned on in Settings > Assistant.",
            "results": [],
        }))
    }

    /// The meetings that a search found, whole, for the model alone.
    pub async fn read_found(&self, output: &Value) -> anyhow::Result<Option<String>> {
        let ids: Vec<_> = output["results"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|result| result["id"].as_str())
            .filter(|id| self.reach.has(id))
            .collect();
        let mut contexts = Vec::new();
        for id in ids {
            contexts.extend(note_context(&self.db, id, None).await?);
        }
        render_contexts(contexts, None)
    }
}

pub fn render_contexts(
    contexts: Vec<SessionContext>,
    current: Option<&str>,
) -> anyhow::Result<Option<String>> {
    if contexts.is_empty() {
        return Ok(None);
    }
    let block = render(Template::ContextBlock(ContextBlock {
        contexts,
        current_session_id: current.map(str::to_owned),
    }))?;
    Ok(Some(block.trim().to_owned()).filter(|block| !block.is_empty()))
}
