//! Fireflies' GraphQL API: https://docs.fireflies.ai

use anlg_agent_access::{ImportedPerson, ImportedTurn};
use serde::{Deserialize, Deserializer, de::DeserializeOwned};
use serde_json::{Value, json};

use crate::api::Api;
use crate::{
    Error, ImportedMeeting, Listed, Result, folder_path, language_of, speaker_index, spoken,
};

pub(crate) const NAME: &str = "Fireflies";
pub(crate) const BASE: &str = "https://api.fireflies.ai/graphql";
const SOURCE: &str = "fireflies";
/// The most the API gives at once.
const PAGE: usize = 50;
const MAX_PAGES: usize = 10_000;

const LIST: &str = "query Transcripts($limit: Int, $skip: Int) {
  transcripts(limit: $limit, skip: $skip) { id title date }
}";
const READ: &str = "query Transcript($id: String!) {
  transcript(id: $id) {
    id title date duration participants
    speakers { id name }
    meeting_attendees { displayName email name }
    channels { id title }
    summary { overview action_items notes }
    sentences { index speaker_name speaker_id text raw_text start_time end_time }
  }
}";

#[derive(Deserialize)]
struct Answer<T> {
    data: Option<T>,
    #[serde(default)]
    errors: Vec<Problem>,
}

#[derive(Deserialize)]
struct Problem {
    #[serde(default)]
    message: String,
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    extensions: Value,
}

#[derive(Deserialize)]
struct Page {
    transcripts: Option<Vec<Row>>,
}

#[derive(Deserialize)]
struct Row {
    id: String,
    title: Option<String>,
    date: Option<f64>,
}

#[derive(Deserialize)]
struct Found {
    transcript: Option<Transcript>,
}

#[derive(Deserialize)]
struct Transcript {
    id: String,
    title: Option<String>,
    /// Milliseconds, in UTC.
    date: Option<f64>,
    /// Minutes.
    #[serde(default, deserialize_with = "number")]
    duration: Option<f64>,
    participants: Option<Vec<Option<String>>>,
    speakers: Option<Vec<Speaker>>,
    meeting_attendees: Option<Vec<Attendee>>,
    channels: Option<Vec<Channel>>,
    summary: Option<Summary>,
    sentences: Option<Vec<Sentence>>,
}

#[derive(Deserialize)]
struct Speaker {
    #[serde(default)]
    id: Value,
    name: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Attendee {
    display_name: Option<String>,
    email: Option<String>,
    name: Option<String>,
}

#[derive(Deserialize)]
struct Channel {
    title: Option<String>,
}

#[derive(Deserialize)]
struct Summary {
    overview: Option<String>,
    action_items: Option<String>,
    notes: Option<String>,
}

#[derive(Deserialize)]
struct Sentence {
    speaker_name: Option<String>,
    #[serde(default)]
    speaker_id: Value,
    text: Option<String>,
    raw_text: Option<String>,
    /// Seconds from the start.
    #[serde(default, deserialize_with = "number")]
    start_time: Option<f64>,
    #[serde(default, deserialize_with = "number")]
    end_time: Option<f64>,
}

/// The schema says text where the examples have numbers.
fn number<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<f64>, D::Error> {
    Ok(match Value::deserialize(deserializer)? {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
    .filter(|number| number.is_finite() && *number >= 0.0))
}

async fn ask<T: DeserializeOwned>(api: &Api, query: &str, variables: Value) -> Result<T> {
    let answer: Answer<T> = api
        .post(&json!({ "query": query, "variables": variables }))
        .await?;
    if let Some(problem) = answer.errors.first() {
        let code = problem
            .code
            .as_deref()
            .or_else(|| problem.extensions["code"].as_str())
            .unwrap_or_default();
        return Err(match code {
            "auth_failed" => Error::Key(NAME),
            "too_many_requests" => Error::Limit(NAME),
            _ => api.answered(&problem.message),
        });
    }
    answer
        .data
        .ok_or_else(|| api.answered("there was no data in the answer"))
}

pub(crate) async fn list(api: &Api, mut found: impl FnMut(usize)) -> Result<Vec<Listed>> {
    let mut rows: Vec<Listed> = Vec::new();
    for page in 0..MAX_PAGES {
        let answer: Page = ask(api, LIST, json!({ "limit": PAGE, "skip": page * PAGE })).await?;
        let answer = answer.transcripts.unwrap_or_default();
        let last = answer.len() < PAGE;
        for row in answer {
            // One recorded in between moves the pages by one.
            if rows.iter().all(|known| known.id != row.id) {
                rows.push(Listed {
                    source: SOURCE,
                    id: row.id,
                    title: row.title.unwrap_or_default(),
                    started_at: row.date.map(|date| date as i64),
                });
            }
        }
        found(rows.len());
        if last {
            break;
        }
    }
    rows.sort_by_key(|row| std::cmp::Reverse(row.started_at));
    Ok(rows)
}

pub(crate) async fn read(api: &Api, id: &str) -> Result<ImportedMeeting> {
    let found: Found = ask(api, READ, json!({ "id": id })).await?;
    let found = found
        .transcript
        .ok_or_else(|| api.answered("the meeting was not found"))?;
    let started_at = found.date.map(|date| date as i64);
    let mut meeting = ImportedMeeting {
        source: SOURCE.into(),
        source_id: found.id,
        title: found.title.unwrap_or_default(),
        started_at,
        ended_at: started_at
            .zip(found.duration.filter(|minutes| *minutes > 0.0))
            .map(|(start, minutes)| start + (minutes * 60_000.0) as i64),
        folders: found
            .channels
            .unwrap_or_default()
            .iter()
            .filter_map(|channel| channel.title.as_deref())
            .map(|title| folder_path([title]))
            .collect(),
        ..Default::default()
    };
    for attendee in found.meeting_attendees.unwrap_or_default() {
        meeting.participants.push(ImportedPerson {
            name: attendee
                .name
                .or(attendee.display_name)
                .filter(|name| !name.contains('@'))
                .unwrap_or_default(),
            email: attendee.email.unwrap_or_default(),
        });
    }
    for email in found.participants.unwrap_or_default().into_iter().flatten() {
        let known = meeting
            .participants
            .iter()
            .any(|person| person.email.eq_ignore_ascii_case(&email));
        if !known {
            meeting.participants.push(ImportedPerson {
                name: String::new(),
                email,
            });
        }
    }
    if let Some(summary) = found.summary {
        let part = |text: Option<String>| text.unwrap_or_default().trim().to_owned();
        let (overview, notes) = (part(summary.overview), part(summary.notes));
        let tasks = part(summary.action_items);
        let tasks = if tasks.is_empty() {
            tasks
        } else {
            format!("## Action items\n\n{tasks}")
        };
        meeting.summary = [overview, notes, tasks]
            .into_iter()
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n");
    }

    let speakers = found.speakers.unwrap_or_default();
    let mut labels = Vec::new();
    for sentence in found.sentences.unwrap_or_default() {
        let named = |name: Option<String>| name.filter(|name| !name.trim().is_empty());
        let label = named(sentence.speaker_name)
            .or_else(|| {
                let id = text_of(&sentence.speaker_id);
                let speaker = speakers
                    .iter()
                    .find(|speaker| !id.is_empty() && text_of(&speaker.id) == id)?;
                named(speaker.name.clone())
            })
            .unwrap_or_else(|| format!("Speaker {}", text_of(&sentence.speaker_id)));
        let speaker = speaker_index(&mut meeting.speakers, &mut labels, label.trim(), false);
        let ms = |seconds: f64| (seconds * 1_000.0).round() as i64;
        meeting.turns.push(ImportedTurn {
            speaker: Some(speaker),
            start_ms: sentence.start_time.map(ms).unwrap_or_default(),
            end_ms: sentence.end_time.map(ms),
            text: sentence.text.or(sentence.raw_text).unwrap_or_default(),
        });
    }
    meeting.language = language_of(&spoken(&meeting));
    Ok(meeting)
}

fn text_of(id: &Value) -> String {
    match id {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use wiremock::matchers::{body_partial_json, body_string_contains};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::{Client, Service, Stop};

    #[tokio::test]
    async fn transcripts_are_listed_in_pages_and_read_with_speakers() {
        let server = MockServer::start().await;
        let row = |n: usize| json!({ "id": format!("t{n}"), "title": "x", "date": n });
        for (skip, rows) in [(0, 0..50), (50, 49..52)] {
            Mock::given(body_partial_json(
                json!({ "variables": { "limit": 50, "skip": skip } }),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                json!({ "data": { "transcripts": rows.map(row).collect::<Vec<_>>() } }),
            ))
            .mount(&server)
            .await;
        }
        Mock::given(body_string_contains("\"id\":\"t1\""))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": { "transcript": {
                "id": "t1", "title": "Weekly", "date": 1_767_225_600_000_f64, "duration": 30,
                "participants": ["ana@acme.test", "bob@acme.test"],
                "speakers": [{ "id": 1, "name": "Bob" }],
                "meeting_attendees": [{ "displayName": "Ana", "email": "ana@acme.test", "name": null }],
                "channels": [{ "id": "c", "title": "Sales" }],
                "summary": { "overview": "Good.", "action_items": "- Send it", "notes": null },
                "sentences": [
                    { "index": 0, "speaker_name": "Ana", "speaker_id": 0, "text": "Hi", "raw_text": "hi", "start_time": 1.25, "end_time": "2.5" },
                    { "index": 1, "speaker_name": null, "speaker_id": 1, "text": "Hello", "raw_text": "hello", "start_time": 3, "end_time": 4 },
                    { "index": 2, "speaker_name": null, "speaker_id": null, "text": "Yes", "raw_text": "yes", "start_time": 5, "end_time": 6 },
                ],
            } } })))
            .mount(&server)
            .await;
        Mock::given(body_string_contains("\"id\":\"t2\""))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                json!({ "data": null, "errors": [{ "message": "no", "extensions": { "code": "auth_failed" } }] }),
            ))
            .mount(&server)
            .await;

        let client = Client::at(
            Service::Fireflies,
            NAME,
            &server.uri(),
            "key",
            Stop::default(),
        )
        .unwrap();
        assert_eq!(client.list(|_| {}).await.unwrap().len(), 52);

        let meeting = client.read("t1").await.unwrap();
        assert_eq!(meeting.ended_at, Some(1_767_227_400_000));
        assert_eq!(meeting.folders, ["Sales"]);
        assert_eq!(meeting.participants.len(), 2);
        assert_eq!(meeting.summary, "Good.\n\n## Action items\n\n- Send it");
        let names: Vec<&str> = meeting.speakers.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Ana", "Bob", ""]);
        assert_eq!(meeting.turns[0].start_ms, 1_250);
        assert_eq!(meeting.turns[0].end_ms, Some(2_500));

        assert!(matches!(client.read("t2").await, Err(Error::Key(_))));
    }
}
