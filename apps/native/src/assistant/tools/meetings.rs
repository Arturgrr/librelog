use anlg_agent_access::{
    GetMeetingInput, GetMeetingTranscriptInput, GetRecurringMeetingHistoryInput, ListMeetingsInput,
    Meeting,
};
use chrono::NaiveDate;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Outcome, Toolbox, failed};
use crate::{
    assistant::citations::format_time,
    store::{self},
};

const REVIEWED: usize = 20;
const MOST_REVIEWED: usize = 40;
const PAGE: u32 = 200;
/// Enough for a few months of meetings without reading the whole library.
const MOST_LISTED: u32 = 1_000;
const SUMMARY_LENGTH: usize = 3_000;
const NOTE_LENGTH: usize = 1_500;

#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct Review {
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
    folder_path: Option<String>,
    query: Option<String>,
    person: Option<String>,
    meeting_ids: Option<Vec<String>>,
    limit: Option<usize>,
}

impl Toolbox {
    pub(super) async fn list_meetings(&self, input: ListMeetingsInput) -> Outcome {
        let page = anlg_agent_access::list_meetings(self.db.pool(), input).await;
        self.filtered(page.map_err(failed)?)
    }

    pub(super) async fn get_meeting(&self, input: GetMeetingInput) -> Outcome {
        if let Some(refusal) = self.reach.refusal(&input.meeting_id) {
            return Err(refusal.into());
        }
        let meeting = anlg_agent_access::get_meeting(self.db.pool(), input).await;
        serde_json::to_value(meeting.map_err(failed)?).map_err(failed)
    }

    /// A page of the transcript as lines with their times, for the model to
    /// cite. The plain page when its words have no place in the transcript.
    pub(super) async fn get_transcript(&self, input: GetMeetingTranscriptInput) -> Outcome {
        if let Some(refusal) = self.reach.refusal(&input.meeting_id) {
            return Err(refusal.into());
        }
        let page = anlg_agent_access::get_meeting_transcript(self.db.pool(), input).await;
        let page = page.map_err(failed)?;
        let words = page.words.iter();
        let words = words.filter_map(|word| Some(word["id"].as_str()?.to_owned()));
        let lines = store::read_lines(&self.db, &page.meeting_id, &words.collect()).await;
        let lines: Vec<_> = lines
            .map_err(failed)?
            .into_iter()
            .map(|(ms, speaker, text)| format!("[{}] {speaker}: {text}", format_time(ms)))
            .collect();
        if lines.is_empty() {
            return serde_json::to_value(page).map_err(failed);
        }
        Ok(json!({
            "meeting_id": page.meeting_id, "lines": lines, "pagination": page.pagination,
        }))
    }

    pub(super) async fn get_history(&self, input: GetRecurringMeetingHistoryInput) -> Outcome {
        if let Some(refusal) = self.reach.refusal(&input.meeting_id) {
            return Err(refusal.into());
        }
        let page = anlg_agent_access::get_recurring_meeting_history(self.db.pool(), input).await;
        self.filtered(page.map_err(failed)?)
    }

    /// Reads many meetings at once, for a report across them. It lists by date
    /// first and opens only the ones in range.
    pub(super) async fn review(&self, input: Review) -> Outcome {
        let limit = input.limit.unwrap_or(REVIEWED).clamp(1, MOST_REVIEWED);
        let (from, to) = (input.from.map(day), input.to.map(day));
        let mut meetings = Vec::new();
        let mut listed = 0;
        let mut more = false;
        'pages: for offset in (0..MOST_LISTED).step_by(PAGE as usize) {
            let page = ListMeetingsInput {
                query: input.query.clone(),
                series_id: None,
                folder_path: input.folder_path.clone(),
                limit: Some(PAGE),
                offset: Some(offset),
            };
            let page = anlg_agent_access::list_meetings(self.db.pool(), page).await;
            let page = page.map_err(failed)?.meetings;
            for item in &page {
                listed += 1;
                let date = date(&item.started_at, &item.created_at);
                let chosen = input.meeting_ids.as_ref();
                if chosen.is_some_and(|chosen| !chosen.contains(&item.id))
                    || !self.reach.has(&item.id)
                    || from.as_ref().is_some_and(|from| date < &**from)
                    || to.as_ref().is_some_and(|to| date > &**to)
                {
                    continue;
                }
                if meetings.len() == limit {
                    more = true;
                    break 'pages;
                }
                let one = GetMeetingInput {
                    meeting_id: item.id.clone(),
                };
                let meeting = anlg_agent_access::get_meeting(self.db.pool(), one).await;
                let meeting = meeting.map_err(failed)?;
                if input
                    .person
                    .as_ref()
                    .is_none_or(|it| took_part(&meeting, it))
                {
                    meetings.push(reviewed(&meeting));
                }
            }
            // The newest come first, so nothing later can be in the range.
            let last = page.last().map(|it| date(&it.started_at, &it.created_at));
            if page.len() < PAGE as usize
                || last.is_some_and(|last| from.as_ref().is_some_and(|from| last < &**from))
            {
                break;
            }
        }
        let mut output = json!({"meetings": meetings, "listed": listed, "more": more});
        if more {
            output["message"] =
                "More meetings match. Narrow the dates or raise limit to read them.".into();
        }
        Ok(output)
    }
}

fn day(date: NaiveDate) -> String {
    date.to_string()
}

fn date<'a>(started_at: &'a str, created_at: &'a str) -> &'a str {
    let time = if started_at.is_empty() {
        created_at
    } else {
        started_at
    };
    time.get(..10).unwrap_or(time)
}

fn took_part(meeting: &Meeting, person: &str) -> bool {
    let wanted = person.trim().to_lowercase();
    meeting.participants.iter().any(|it| {
        it.display_name.to_lowercase().contains(&wanted)
            || it.email.to_lowercase().contains(&wanted)
    })
}

fn cut(text: &str, most: usize) -> String {
    let text = text.trim();
    match text.char_indices().nth(most) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

fn reviewed(meeting: &Meeting) -> Value {
    let name = |id: &str| {
        let person = meeting.participants.iter().find(|it| it.human_id == id)?;
        [&person.display_name, &person.email]
            .into_iter()
            .find(|name| !name.is_empty())
            .cloned()
    };
    let people = meeting.participants.iter();
    let summaries: Vec<_> = meeting
        .summaries
        .iter()
        .map(|summary| summary.markdown.trim())
        .filter(|text| !text.is_empty())
        .collect();
    let summary = if summaries.is_empty() {
        let note = meeting.note.as_ref().map(|note| &*note.markdown);
        cut(note.unwrap_or_default(), NOTE_LENGTH)
    } else {
        cut(&summaries.join("\n\n"), SUMMARY_LENGTH)
    };
    let tasks = meeting.action_items.iter().map(|task| {
        json!({
            "text": task.text,
            "assignee": name(&task.assignee_human_id),
            "status": task.status,
            "due_at": Some(&task.due_at).filter(|due| !due.is_empty()),
        })
    });
    let highlights = meeting.highlights.iter().map(|it| {
        if it.comment.is_empty() {
            it.text.clone()
        } else {
            format!("{} — {}", it.text, it.comment)
        }
    });
    json!({
        "meeting_id": meeting.id,
        "title": meeting.title,
        "date": date(&meeting.started_at, &meeting.created_at),
        "folder_path": meeting.folder_path,
        "participants": people.filter_map(|it| name(&it.human_id)).collect::<Vec<_>>(),
        "summary": summary,
        "action_items": tasks.collect::<Vec<_>>(),
        "highlights": highlights.collect::<Vec<_>>(),
    })
}
