//! When a meeting was and who was in it.

use std::collections::HashSet;

use anlg_db_core::Db;
use anlg_system_contacts::SystemContact;
use chrono::{DateTime, SecondsFormat, Utc};

use super::{
    Contact, ContactEdit, ContactKind, Contacts, Person, contacts::load_contacts, create_contact,
    edit_contact, now, transcript_edit,
};

/// How a person took part, as far as the note can tell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Origin {
    Spoke,
    Mentioned,
    /// On the list, and neither.
    Invited,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Participant {
    pub id: String,
    pub human: String,
    /// The name, or else the email. Empty for the person who uses the app.
    pub name: String,
    pub is_self: bool,
    /// Unknown before there is a transcript.
    pub origin: Option<Origin>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeetingInfo {
    pub at: Option<DateTime<Utc>>,
    pub people: Vec<Participant>,
    pub contacts: Contacts,
}

/// Who gets added to a meeting.
#[derive(Clone, Debug, PartialEq)]
pub enum Joining {
    Known(String),
    New(String),
    /// Someone of the system's address book, who becomes a contact.
    System(SystemContact),
}

/// The words of a name that are long enough to look for: "Al" would be found in
/// too much ordinary text.
fn is_mentioned(said: &HashSet<String>, name: &str) -> bool {
    let name = name.to_lowercase();
    let mut parts = name
        .split_whitespace()
        .filter(|part| part.chars().count() >= 3);
    // The full name, or its first word as people usually say it.
    parts.next().is_some_and(|first| said.contains(first))
}

fn words(text: &str) -> HashSet<String> {
    text.to_lowercase()
        .split(|it: char| !it.is_alphanumeric() && it != '-')
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

pub async fn load_meeting_info(db: &Db, note: &str) -> anyhow::Result<MeetingInfo> {
    let at: Option<String> = sqlx::query_scalar("SELECT created_at FROM sessions WHERE id = ?")
        .bind(note)
        .fetch_optional(db.pool())
        .await?;
    let rows: Vec<(String, String, String, String, bool)> = sqlx::query_as(
        "SELECT participant.id, participant.human_id,
           COALESCE(NULLIF(human.name, ''), participant.display_name) AS name,
           COALESCE(NULLIF(human.email, ''), participant.email) AS email,
           participant.human_id <> ''
             AND participant.human_id = COALESCE(session.owner_user_id, '')
         FROM session_participants AS participant
         LEFT JOIN sessions AS session ON session.id = participant.session_id
         LEFT JOIN humans AS human
           ON human.id = participant.human_id AND human.deleted_at IS NULL
         WHERE participant.session_id = ? AND participant.deleted_at IS NULL
           AND participant.source <> 'excluded'
         ORDER BY 5 DESC, name, email, participant.id",
    )
    .bind(note)
    .fetch_all(db.pool())
    .await?;
    let text: Option<String> = sqlx::query_scalar(
        "SELECT group_concat(json_extract(word.value, '$.text'), ' ')
         FROM transcripts AS transcript, json_each(transcript.words_json) AS word
         WHERE transcript.session_id = ? AND transcript.deleted_at IS NULL",
    )
    .bind(note)
    .fetch_one(db.pool())
    .await?;
    let said = text.filter(|text| !text.trim().is_empty());
    let said = said.map(|text| words(&text));
    let voices = transcript_edit::named_voices(db, note).await?;
    let people = rows
        .into_iter()
        .filter_map(|(id, human, name, email, is_self)| {
            let origin = said
                .as_ref()
                .filter(|_| !is_self && !human.is_empty())
                .map(|said| {
                    if voices.contains(&human) {
                        Origin::Spoke
                    } else if is_mentioned(said, &name) {
                        Origin::Mentioned
                    } else {
                        Origin::Invited
                    }
                });
            let name = [name.trim(), email.trim()]
                .into_iter()
                .find(|text| !text.is_empty() && !is_self)
                .unwrap_or_default()
                .to_owned();
            (is_self || !name.is_empty()).then_some(Participant {
                id,
                human,
                name,
                is_self,
                origin,
            })
        })
        .collect();
    let at = at.and_then(|at| DateTime::parse_from_rfc3339(&at).ok());
    Ok(MeetingInfo {
        at: at.map(|at| at.with_timezone(&Utc)),
        people,
        contacts: load_contacts(db).await?,
    })
}

pub async fn set_note_date(db: &Db, note: &str, at: DateTime<Utc>) -> anyhow::Result<()> {
    sqlx::query("UPDATE sessions SET created_at = ?, updated_at = ? WHERE id = ?")
        .bind(at.to_rfc3339_opts(SecondsFormat::Millis, true))
        .bind(now())
        .bind(note)
        .execute(db.pool())
        .await?;
    Ok(())
}

/// Takes someone out of a meeting, and their name from what was said in it.
pub async fn remove_participant(db: &Db, note: &str, person: &Participant) -> anyhow::Result<()> {
    if !person.human.is_empty() {
        transcript_edit::forget_voice(db, note, &person.human).await?;
    }
    let mut connection = db.pool().acquire().await?;
    anlg_db_app::remove_session_participant_mapping(&mut connection, &person.id, &now()).await?;
    Ok(())
}

pub async fn add_person(db: &Db, note: &str, who: Joining) -> anyhow::Result<()> {
    let human = match who {
        Joining::Known(id) => id,
        Joining::New(name) => create_contact(db, ContactKind::Human, &name).await?.id,
        Joining::System(person) => save_system_contact(db, person).await?,
    };
    transcript_edit::add_participant(db, note, &human).await
}

async fn save_system_contact(db: &Db, person: SystemContact) -> anyhow::Result<String> {
    let company = person.organization.trim();
    let organization_id = if company.is_empty() {
        None
    } else {
        let known = load_contacts(db).await?.organizations;
        let same = |name: &str| name.trim().to_lowercase() == company.to_lowercase();
        Some(match known.into_iter().find(|it| same(&it.name)) {
            Some(known) => known.id,
            None => {
                create_contact(db, ContactKind::Organization, company)
                    .await?
                    .id
            }
        })
    };
    let contact: Contact = create_contact(db, ContactKind::Human, &person.name).await?;
    let edit = ContactEdit {
        email: Some(person.email),
        job_title: (!person.job_title.is_empty()).then_some(person.job_title),
        organization_id,
        ..ContactEdit::default()
    };
    edit_contact(db, &contact, edit).await?;
    Ok(contact.id)
}

/// The people of the address book who aren't contacts yet: one with the email of
/// a contact, or the name when it has no email, is that contact.
pub fn only_new(found: Vec<SystemContact>, people: &[Person]) -> Vec<SystemContact> {
    let plain = |text: &str| text.trim().to_lowercase();
    let is_new = |one: &SystemContact| match plain(&one.email) {
        email if email.is_empty() => !people.iter().any(|it| plain(&it.name) == plain(&one.name)),
        email => !people.iter().any(|it| plain(&it.email) == email),
    };
    found.into_iter().filter(is_new).collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::store::{Store, create_note};

    fn person(name: &str, email: &str, organization: &str) -> SystemContact {
        SystemContact {
            name: name.into(),
            email: email.into(),
            organization: organization.into(),
            job_title: "Analyst".into(),
        }
    }

    #[test]
    fn people_join_and_leave_a_meeting_that_knows_who_spoke() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        store.block_on(|db| async move {
            let note = create_note(&db, "").await.unwrap();
            for who in [
                Joining::New("Lia Reis".into()),
                Joining::New("Rui Al".into()),
                Joining::System(person("Ada", "ada@example.com", "Engines")),
            ] {
                add_person(&db, &note, who).await.unwrap();
            }
            let info = load_meeting_info(&db, &note).await.unwrap();
            assert!(info.people.iter().all(|one| one.origin.is_none()));
            let id = |name: &str| {
                let found = info.people.iter().find(|one| one.name == name);
                found.unwrap().human.clone()
            };
            let ada = info.contacts.person(&id("Ada")).unwrap();
            assert_eq!(ada.job_title, "Analyst");
            let company = info.contacts.organization(&ada.organization_id).unwrap();
            assert_eq!(company.name, "Engines");
            let hint = |human: &str| {
                json!({ "id": "h", "word_id": "w", "type": "user_speaker_assignment",
                    "value": json!({ "human_id": human }).to_string() })
            };
            sqlx::query(
                "INSERT INTO transcripts (id, owner_user_id, session_id, language,
                   started_at_ms, words_json, speaker_hints_json)
                 VALUES ('t', 'me', ?, 'pt', 0, ?, ?)",
            )
            .bind(&note)
            .bind(json!([{ "id": "w", "text": "Oi, Rui!", "channel": 1, "start_ms": 0, "end_ms": 9 }]).to_string())
            .bind(json!([hint(&id("Lia Reis"))]).to_string())
            .execute(db.pool())
            .await
            .unwrap();
            let info = load_meeting_info(&db, &note).await.unwrap();
            let of = |name: &str| info.people.iter().find(|one| one.name == name).unwrap();
            assert_eq!(of("Lia Reis").origin, Some(Origin::Spoke));
            assert_eq!(of("Rui Al").origin, Some(Origin::Mentioned));
            assert_eq!(of("Ada").origin, Some(Origin::Invited));

            remove_participant(&db, &note, of("Lia Reis")).await.unwrap();
            let left = load_meeting_info(&db, &note).await.unwrap();
            assert!(left.people.iter().all(|one| one.name != "Lia Reis"));
            let hints: String = sqlx::query_scalar("SELECT speaker_hints_json FROM transcripts")
                .fetch_one(db.pool())
                .await
                .unwrap();
            assert_eq!(hints, "[]");

            let found = vec![
                person("Other Ada", "ADA@example.com", ""),
                person("rui al", "", ""),
                person("Rui Al", "rui@example.com", ""),
            ];
            let new = only_new(found, &left.contacts.people);
            assert_eq!(new.len(), 1);
            assert_eq!(new[0].email, "rui@example.com");

            let at = "2026-07-02T03:53:00Z".parse().unwrap();
            set_note_date(&db, &note, at).await.unwrap();
            let info = load_meeting_info(&db, &note).await.unwrap();
            assert_eq!(info.at, Some(at));
        });
    }
}
