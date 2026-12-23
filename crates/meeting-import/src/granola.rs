//! Granola's public API: https://docs.granola.ai/introduction
//!
//! It reads notes that have a generated summary, with a key made in
//! Granola's settings on a paid plan.

use std::collections::{HashMap, HashSet};

use anlg_agent_access::{ImportedPerson, ImportedTurn};
use chrono::DateTime;
use serde::{Deserialize, de::DeserializeOwned};

use crate::api::Api;
use crate::{
    Error, ImportedMeeting, Listed, Result, folder_path, language_of, speaker_index, spoken,
};

pub(crate) const NAME: &str = "Granola";
pub(crate) const BASE: &str = "https://public-api.granola.ai/v1";
const SOURCE: &str = "granola";
/// More pages than any library has, in case the cursor never ends.
const MAX_PAGES: usize = 10_000;

#[derive(Deserialize)]
struct NotePage {
    notes: Vec<Summary>,
    #[serde(rename = "hasMore")]
    has_more: bool,
    cursor: Option<String>,
}

#[derive(Deserialize)]
struct Summary {
    id: String,
    title: Option<String>,
    created_at: String,
    #[serde(default)]
    deleted_at: Option<String>,
}

#[derive(Deserialize)]
struct FolderPage {
    folders: Vec<Folder>,
    #[serde(rename = "hasMore")]
    has_more: bool,
    cursor: Option<String>,
}

#[derive(Clone, Deserialize)]
pub(crate) struct Folder {
    id: String,
    name: String,
    #[serde(default)]
    parent_folder_id: Option<String>,
}

#[derive(Deserialize)]
struct TranscriptPage {
    transcript: Vec<Said>,
    #[serde(rename = "hasMore")]
    has_more: bool,
    cursor: Option<String>,
}

#[derive(Deserialize)]
struct Note {
    id: String,
    title: Option<String>,
    created_at: String,
    #[serde(default)]
    attendees: Vec<User>,
    #[serde(default)]
    calendar_event: Option<CalendarEvent>,
    #[serde(default)]
    folder_membership: Vec<Folder>,
    #[serde(default)]
    summary_text: Option<String>,
    #[serde(default)]
    summary_markdown: Option<String>,
    #[serde(default)]
    private_notes_text: Option<String>,
    #[serde(default)]
    private_notes_markdown: Option<String>,
    #[serde(default)]
    transcript: Option<Vec<Said>>,
}

#[derive(Deserialize)]
struct User {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    email: Option<String>,
}

#[derive(Deserialize)]
struct CalendarEvent {
    #[serde(default)]
    invitees: Vec<User>,
    #[serde(default)]
    scheduled_start_time: Option<String>,
    #[serde(default)]
    scheduled_end_time: Option<String>,
}

#[derive(Deserialize)]
struct Said {
    speaker: Speaker,
    text: String,
    start_time: String,
    end_time: String,
}

#[derive(Deserialize)]
struct Speaker {
    source: String,
    #[serde(default)]
    attribution: Option<String>,
    #[serde(default)]
    diarization_label: Option<String>,
    #[serde(default)]
    name: Option<String>,
}

pub(crate) async fn list(api: &Api, mut found: impl FnMut(usize)) -> Result<Vec<Listed>> {
    let mut notes = Vec::new();
    pages(api, "/notes", "30", |page: NotePage| {
        for note in page.notes {
            if note.deleted_at.is_none() {
                notes.push(Listed {
                    source: SOURCE,
                    id: note.id,
                    title: note.title.unwrap_or_default(),
                    started_at: ms(&note.created_at),
                });
            }
        }
        found(notes.len());
        (page.has_more, page.cursor)
    })
    .await?;
    notes.sort_by_key(|note| std::cmp::Reverse(note.started_at));
    Ok(notes)
}

pub(crate) async fn folders(api: &Api) -> Result<HashMap<String, Folder>> {
    let mut folders = HashMap::new();
    pages(api, "/folders", "30", |page: FolderPage| {
        folders.extend(
            page.folders
                .into_iter()
                .map(|folder| (folder.id.clone(), folder)),
        );
        (page.has_more, page.cursor)
    })
    .await?;
    Ok(folders)
}

async fn pages<T: DeserializeOwned>(
    api: &Api,
    path: &str,
    size: &str,
    mut take: impl FnMut(T) -> (bool, Option<String>),
) -> Result<()> {
    let mut cursor: Option<String> = None;
    for _ in 0..MAX_PAGES {
        let mut query = vec![("page_size", size)];
        if let Some(cursor) = &cursor {
            query.push(("cursor", cursor));
        }
        let (more, next) = take(api.get(path, &query).await?);
        if !more || next.is_none() || next == cursor {
            break;
        }
        cursor = next;
    }
    Ok(())
}

pub(crate) async fn read(
    api: &Api,
    folders: &HashMap<String, Folder>,
    id: &str,
) -> Result<ImportedMeeting> {
    // The id becomes part of the address.
    if !id.starts_with("not_") || !id[4..].chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(api.answered("unexpected note id"));
    }
    let path = format!("/notes/{id}");
    let mut note: Note = match api.get(&path, &[("include", "transcript")]).await {
        // A long transcript comes in pages of its own.
        Err(Error::TooLarge) => {
            let mut note: Note = api.get(&path, &[]).await?;
            let mut said = Vec::new();
            pages(
                api,
                &format!("{path}/transcript"),
                "100",
                |page: TranscriptPage| {
                    said.extend(page.transcript);
                    (page.has_more, page.cursor)
                },
            )
            .await?;
            note.transcript = Some(said);
            note
        }
        note => note?,
    };

    let said = note.transcript.take().unwrap_or_default();
    let event = note.calendar_event.as_ref();
    let started_at = said
        .iter()
        .filter_map(|said| ms(&said.start_time))
        .min()
        .or_else(|| event.and_then(|event| ms(event.scheduled_start_time.as_deref()?)))
        .or_else(|| ms(&note.created_at));
    let ended_at = said
        .iter()
        .filter_map(|said| ms(&said.end_time))
        .max()
        .or_else(|| event.and_then(|event| ms(event.scheduled_end_time.as_deref()?)))
        .filter(|end| started_at.is_some_and(|start| *end > start));

    let mut meeting = ImportedMeeting {
        source: SOURCE.into(),
        source_id: note.id,
        title: note.title.unwrap_or_default(),
        started_at,
        ended_at,
        folders: note
            .folder_membership
            .iter()
            .map(|folder| path_of(folder, folders))
            .collect(),
        participants: people(
            note.attendees.into_iter().chain(
                note.calendar_event
                    .into_iter()
                    .flat_map(|event| event.invitees),
            ),
        ),
        note: written(note.private_notes_markdown, note.private_notes_text),
        summary: written(note.summary_markdown, note.summary_text),
        ..Default::default()
    };
    let mut labels = Vec::new();
    for said in said {
        let me = match said.speaker.attribution.as_deref() {
            Some(attribution) => attribution == "me",
            None => said.speaker.source == "microphone" && said.speaker.name.is_none(),
        };
        // A voice without a name is told apart by its label, or else only as
        // the other side of the call.
        let label = if me {
            "me".to_owned()
        } else {
            said.speaker
                .name
                .or(said.speaker.diarization_label)
                .unwrap_or_default()
        };
        let index = speaker_index(&mut meeting.speakers, &mut labels, &label, me);
        let from_start = |time: &str| ms(time).zip(started_at).map(|(time, start)| time - start);
        meeting.turns.push(ImportedTurn {
            speaker: Some(index),
            start_ms: from_start(&said.start_time).unwrap_or_default(),
            end_ms: from_start(&said.end_time),
            text: said.text,
        });
    }
    meeting.language = language_of(&if meeting.turns.is_empty() {
        meeting.summary.clone()
    } else {
        spoken(&meeting)
    });
    Ok(meeting)
}

fn written(markdown: Option<String>, text: Option<String>) -> String {
    markdown
        .filter(|markdown| !markdown.trim().is_empty())
        .or_else(|| text.map(|text| crate::text::to_markdown(&text)))
        .unwrap_or_default()
}

fn path_of(folder: &Folder, folders: &HashMap<String, Folder>) -> String {
    let mut names = vec![folder.name.as_str()];
    let mut seen = HashSet::from([folder.id.as_str()]);
    let mut parent = folder.parent_folder_id.as_deref();
    while let Some(folder) = parent.and_then(|id| folders.get(id)) {
        if !seen.insert(&folder.id) {
            break;
        }
        names.push(&folder.name);
        parent = folder.parent_folder_id.as_deref();
    }
    names.reverse();
    folder_path(names)
}

fn people(users: impl Iterator<Item = User>) -> Vec<ImportedPerson> {
    let mut seen = HashSet::new();
    users
        .map(|user| ImportedPerson {
            name: user.name.unwrap_or_default(),
            email: user.email.unwrap_or_default(),
        })
        .filter(|person| {
            let key = if person.email.is_empty() {
                &person.name
            } else {
                &person.email
            };
            !key.is_empty() && seen.insert(key.to_lowercase())
        })
        .collect()
}

fn ms(time: &str) -> Option<i64> {
    DateTime::parse_from_rfc3339(time)
        .ok()
        .map(|time| time.timestamp_millis())
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use wiremock::matchers::{header, method, path, query_param, query_param_is_missing};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::{Client, Service, Stop};

    #[tokio::test]
    async fn notes_come_with_folders_people_and_a_paged_transcript() {
        let server = MockServer::start().await;
        let get = |at: &str| {
            Mock::given(method("GET"))
                .and(path(at))
                .and(header("authorization", "Bearer grn_key"))
        };
        let answer = |body| ResponseTemplate::new(200).set_body_json(body);
        get("/notes")
            .and(query_param_is_missing("cursor"))
            .respond_with(answer(json!({
                "notes": [{"id": "not_1", "object": "note", "title": "Old", "created_at": "2026-01-01T10:00:00Z"}],
                "hasMore": true, "cursor": "next",
            })))
            .mount(&server)
            .await;
        get("/notes")
            .and(query_param("cursor", "next"))
            .respond_with(answer(json!({
                "notes": [{"id": "not_2", "object": "note", "title": null, "created_at": "2026-02-01T10:00:00Z"}],
                "hasMore": false, "cursor": null,
            })))
            .mount(&server)
            .await;
        get("/folders")
            .respond_with(answer(json!({
                "folders": [{"id": "fol_a", "object": "folder", "name": "Clients", "parent_folder_id": null}],
                "hasMore": false, "cursor": null,
            })))
            .mount(&server)
            .await;
        get("/notes/not_1")
            .and(query_param("include", "transcript"))
            .respond_with(ResponseTemplate::new(413))
            .mount(&server)
            .await;
        get("/notes/not_1")
            .and(query_param_is_missing("include"))
            .respond_with(answer(json!({
                "id": "not_1", "title": "Old", "created_at": "2026-01-01T11:00:00Z",
                "attendees": [{"name": "Ana", "email": "ana@acme.test"}],
                "calendar_event": {"invitees": [{"email": "ANA@acme.test"}, {"email": "bob@acme.test"}]},
                "folder_membership": [{"id": "fol_b", "name": "ACME/BR", "parent_folder_id": "fol_a"}],
                "summary_text": "x", "summary_markdown": "## Decisions",
            })))
            .mount(&server)
            .await;
        get("/notes/not_1/transcript")
            .respond_with(answer(json!({
                "transcript": [
                    {"speaker": {"source": "microphone", "attribution": "me"}, "text": "Oi",
                     "start_time": "2026-01-01T10:00:00Z", "end_time": "2026-01-01T10:00:01Z"},
                    {"speaker": {"source": "speaker", "attribution": "them", "name": "Ana"}, "text": "Olá",
                     "start_time": "2026-01-01T10:00:02.500Z", "end_time": "2026-01-01T10:00:03Z"},
                ],
                "hasMore": false, "cursor": null,
            })))
            .mount(&server)
            .await;

        let client = Client::at(
            Service::Granola,
            NAME,
            &server.uri(),
            "grn_key",
            Stop::default(),
        )
        .unwrap();
        let listed = client.list(|_| {}).await.unwrap();
        let ids: Vec<&str> = listed.iter().map(|note| note.id.as_str()).collect();
        assert_eq!(ids, ["not_2", "not_1"]);

        let meeting = client.read("not_1").await.unwrap();
        assert_eq!(meeting.key(), listed[1].key());
        assert_eq!(meeting.folders, ["Clients/ACME-BR"]);
        assert_eq!(meeting.participants.len(), 2);
        assert_eq!(meeting.summary, "## Decisions");
        assert_eq!(meeting.started_at, ms("2026-01-01T10:00:00Z"));
        assert!(meeting.speakers[0].me);
        assert_eq!(meeting.speakers[1].name, "Ana");
        assert_eq!(meeting.turns[1].start_ms, 2_500);

        assert!(client.read("not_1/../x").await.is_err());
        // Nothing answers another key.
        let other = Client::at(
            Service::Granola,
            NAME,
            &server.uri(),
            "bad key",
            Stop::default(),
        );
        assert!(matches!(other, Err(Error::Key(_))));
    }
}
