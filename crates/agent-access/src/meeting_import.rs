//! Meetings from other apps and from files, written as notes of their own.
//!
//! Each remembers where it came from in its metadata, so importing the same
//! one again finds it instead of adding a copy.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{SqliteConnection, SqlitePool};

use anlg_transcript::{
    StoredSpeakerHint, StoredTranscriptWord, clean_call_name, serialize_batch_transcript_hints,
    serialize_batch_transcript_words,
};

use crate::notes::{MAX_TITLE_CHARS, database, document, ensure_folders, in_transaction, now};
use crate::{Error, Result, normalize_folder_path};

/// What an import writes, for the app to refresh.
pub const MEETING_IMPORT_TABLES: [&str; 7] = [
    "sessions",
    "session_documents",
    "session_participants",
    "session_extra_folders",
    "transcripts",
    "humans",
    "folders",
];

/// The channel of a recording that holds everyone.
const MIXED: f64 = 2.0;
/// How long a word takes when only its turn's start is known.
const WORD_MS: i64 = 400;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ImportedMeeting {
    /// The app it comes from, such as `granola`, or `file`.
    pub source: String,
    /// What names it there, the same each time it is read.
    pub source_id: String,
    /// The [`key`](Self::key) an earlier version gave it.
    #[serde(default)]
    pub former_key: Option<String>,
    pub title: String,
    /// Unix milliseconds.
    pub started_at: Option<i64>,
    pub ended_at: Option<i64>,
    /// Folder paths, the main one first.
    pub folders: Vec<String>,
    pub participants: Vec<ImportedPerson>,
    /// What the person wrote, in Markdown.
    pub note: String,
    /// What the other app's AI wrote, in Markdown.
    pub summary: String,
    pub speakers: Vec<ImportedSpeaker>,
    pub turns: Vec<ImportedTurn>,
    /// Language code, or empty when unknown.
    pub language: String,
}

impl ImportedMeeting {
    /// What the note remembers.
    pub fn key(&self) -> String {
        format!("{}:{}", self.source, self.source_id)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportedPerson {
    pub name: String,
    pub email: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportedSpeaker {
    /// Empty for a voice the source could not name.
    pub name: String,
    /// The person whose notes these are.
    pub me: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportedTurn {
    /// Into `speakers`.
    pub speaker: Option<usize>,
    /// Milliseconds from the start of the meeting.
    pub start_ms: i64,
    pub end_ms: Option<i64>,
    pub text: String,
}

/// Where a meeting imported before is now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum EarlierImport {
    Here,
    InTrash,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MeetingImport {
    /// The id of the new note.
    Added(String),
    Earlier(EarlierImport),
}

/// Which of `keys` were imported before.
pub async fn earlier_imports(
    pool: &SqlitePool,
    keys: &[String],
) -> Result<HashMap<String, EarlierImport>> {
    let rows: Vec<(String, bool)> = sqlx::query_as(
        "SELECT json_extract(session.metadata_json, '$.imported_from') AS key,
                MIN(session.deleted_at IS NOT NULL)
         FROM sessions AS session
         JOIN json_each(?) AS wanted
           ON wanted.value = json_extract(session.metadata_json, '$.imported_from')
         WHERE json_valid(session.metadata_json)
           AND (session.deleted_at IS NULL OR session.trashed_at = session.deleted_at)
         GROUP BY key",
    )
    .bind(json!(keys).to_string())
    .fetch_all(pool)
    .await
    .map_err(database("look up earlier imports"))?;
    Ok(rows
        .into_iter()
        .map(|(key, deleted)| {
            let place = if deleted {
                EarlierImport::InTrash
            } else {
                EarlierImport::Here
            };
            (key, place)
        })
        .collect())
}

/// Adds the meeting whole, or not at all when it was imported before.
pub async fn import_meeting(pool: &SqlitePool, meeting: &ImportedMeeting) -> Result<MeetingImport> {
    let key = meeting.key();
    let note = document(&meeting.note)?.to_string();
    let title: String = meeting
        .title
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_TITLE_CHARS)
        .collect();
    let mut seen = HashSet::new();
    let wanted: Vec<String> = meeting
        .folders
        .iter()
        .filter_map(|path| normalize_folder_path(path))
        .filter(|path| !path.is_empty() && seen.insert(path.clone()))
        .collect();

    in_transaction(pool, async |conn| {
        let earlier: Option<bool> = sqlx::query_scalar(
            "SELECT deleted_at IS NOT NULL FROM sessions
             WHERE json_valid(metadata_json)
               AND json_extract(metadata_json, '$.imported_from') IN (?, ?)
               AND (deleted_at IS NULL OR trashed_at = deleted_at)
             ORDER BY deleted_at IS NOT NULL LIMIT 1",
        )
        .bind(&key)
        .bind(&meeting.former_key)
        .fetch_optional(&mut *conn)
        .await
        .map_err(database("look up earlier imports"))?;
        match earlier {
            Some(true) => return Ok(MeetingImport::Earlier(EarlierImport::InTrash)),
            Some(false) => return Ok(MeetingImport::Earlier(EarlierImport::Here)),
            None => {}
        }

        let now = now(conn).await?;
        let started_at = match meeting.started_at {
            Some(ms) => time(conn, ms).await?,
            None => None,
        };
        let created_at = started_at.clone().unwrap_or_else(|| now.clone());
        let ended_at = match meeting.ended_at {
            Some(ms) => time(conn, ms).await?,
            None => None,
        };
        let id = uuid::Uuid::new_v4().to_string();
        let failed = database("add the note");
        let mut folders = Vec::new();
        for path in &wanted {
            let path = anlg_db_app::folder_as_written(conn, path)
                .await
                .map_err(&failed)?;
            ensure_folders(conn, &path).await?;
            if !folders.contains(&path) {
                folders.push(path);
            }
        }
        let folder = folders.first().map_or("", String::as_str);
        anlg_db_app::insert_session(conn, &id, &title, "", "", folder, &created_at)
            .await
            .map_err(&failed)?;
        sqlx::query(
            "UPDATE sessions SET started_at = ?, ended_at = ?, language = ?, metadata_json = ?,
                    updated_at = ?
             WHERE id = ?",
        )
        .bind(started_at.unwrap_or_default())
        .bind(ended_at.unwrap_or_default())
        .bind(&meeting.language)
        .bind(json!({ "imported_from": key }).to_string())
        .bind(&now)
        .bind(&id)
        .execute(&mut *conn)
        .await
        .map_err(&failed)?;
        for path in folders.iter().skip(1) {
            anlg_db_app::add_session_extra_folder(conn, &id, path)
                .await
                .map_err(&failed)?;
        }
        anlg_db_app::insert_empty_session_note(conn, &id, &note, &created_at)
            .await
            .map_err(&failed)?;
        anlg_db_app::upsert_session_owner_human(conn, &id, &now)
            .await
            .map_err(&failed)?;
        anlg_db_app::insert_owner_session_participant(
            conn,
            &uuid::Uuid::new_v4().to_string(),
            &id,
            &created_at,
        )
        .await
        .map_err(&failed)?;
        if !meeting.summary.trim().is_empty() {
            insert_summary(conn, &id, &meeting.summary, &created_at).await?;
        }

        for person in &meeting.participants {
            if let Some(human) = contact(conn, &id, &person.name, &person.email, &now).await? {
                add_participant(conn, &id, &human, &created_at).await?;
            }
        }
        insert_transcript(conn, &id, meeting, &created_at, &now).await?;
        Ok(MeetingImport::Added(id))
    })
    .await
}

/// `ms` as the database writes times, or nothing for one it can't.
async fn time(conn: &mut SqliteConnection, ms: i64) -> Result<Option<String>> {
    sqlx::query_scalar("SELECT strftime('%Y-%m-%dT%H:%M:%fZ', ? / 1000.0, 'unixepoch')")
        .bind(ms)
        .fetch_one(conn)
        .await
        .map_err(database("read the date"))
}

async fn insert_summary(
    conn: &mut SqliteConnection,
    session: &str,
    summary: &str,
    at: &str,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO session_documents (
           id, workspace_id, session_id, kind, title, body_format, body, created_by, updated_by,
           created_at, updated_at
         )
         SELECT ?, workspace_id, id, 'summary', 'Summary', 'markdown', ?, owner_user_id,
                owner_user_id, ?, ?
         FROM sessions WHERE id = ?",
    )
    .bind(uuid::Uuid::new_v4().to_string())
    .bind(summary.trim())
    .bind(at)
    .bind(at)
    .bind(session)
    .execute(conn)
    .await
    .map_err(database("add the summary"))?;
    Ok(())
}

/// The contact with this email, or this name, or a new one. `None` for
/// someone with neither.
async fn contact(
    conn: &mut SqliteConnection,
    session: &str,
    name: &str,
    email: &str,
    now: &str,
) -> Result<Option<String>> {
    let email = email.trim();
    let email = if email.contains('@') && email.chars().count() <= 254 {
        email
    } else {
        ""
    };
    let name = clean_call_name(name).unwrap_or_default();
    if email.is_empty() && name.is_empty() {
        return Ok(None);
    }
    let failed = database("look up the contact");
    if !email.is_empty() {
        let known: Option<String> = sqlx::query_scalar(
            "SELECT id FROM humans WHERE deleted_at IS NULL AND lower(trim(email)) = lower(?)
             ORDER BY created_at, id LIMIT 1",
        )
        .bind(email)
        .fetch_optional(&mut *conn)
        .await
        .map_err(&failed)?;
        if known.is_some() {
            return Ok(known);
        }
    }
    if !name.is_empty() {
        // Two emails are two people, even with one name.
        let wanted = name.to_lowercase();
        let named: Vec<(String, String)> = sqlx::query_as(
            "SELECT id, name FROM humans
             WHERE deleted_at IS NULL AND name <> '' AND (? = '' OR email = '')
             ORDER BY created_at, id",
        )
        .bind(email)
        .fetch_all(&mut *conn)
        .await
        .map_err(&failed)?;
        // SQLite's lower() knows only ASCII.
        if let Some((id, _)) = named
            .into_iter()
            .find(|(_, known)| known.trim().to_lowercase() == wanted)
        {
            return Ok(Some(id));
        }
    }
    let id = uuid::Uuid::new_v4().to_string();
    sqlx::query(
        "INSERT INTO humans (id, workspace_id, owner_user_id, name, email, created_at, updated_at)
         SELECT ?, workspace_id, owner_user_id, ?, ?, ?, ? FROM sessions WHERE id = ?",
    )
    .bind(&id)
    .bind(&name)
    .bind(email)
    .bind(now)
    .bind(now)
    .bind(session)
    .execute(conn)
    .await
    .map_err(database("add the contact"))?;
    Ok(Some(id))
}

async fn add_participant(
    conn: &mut SqliteConnection,
    session: &str,
    human: &str,
    at: &str,
) -> Result<()> {
    anlg_db_app::insert_manual_session_participant(
        conn,
        &uuid::Uuid::new_v4().to_string(),
        session,
        human,
        "manual",
        at,
    )
    .await
    .map_err(database("add the participant"))?;
    Ok(())
}

async fn insert_transcript(
    conn: &mut SqliteConnection,
    session: &str,
    meeting: &ImportedMeeting,
    created_at: &str,
    now: &str,
) -> Result<()> {
    let id = uuid::Uuid::new_v4().to_string();
    let words = words(&id, &meeting.turns);
    if words.is_empty() {
        return Ok(());
    }
    let owner: String = sqlx::query_scalar("SELECT owner_user_id FROM sessions WHERE id = ?")
        .bind(session)
        .fetch_one(&mut *conn)
        .await
        .map_err(database("add the transcript"))?;

    let mut hints = Vec::new();
    let mut named = HashSet::new();
    for (speaker, word) in &words {
        let Some(index) = speaker.filter(|index| *index < meeting.speakers.len()) else {
            continue;
        };
        hints.push(StoredSpeakerHint {
            id: format!("{}:provider_speaker_index", word.id),
            word_id: Some(word.id.clone()),
            hint_type: "provider_speaker_index".into(),
            value: json!({ "channel": MIXED, "speaker_index": index }),
        });
        if !named.insert(index) {
            continue;
        }
        let speaker = &meeting.speakers[index];
        let human = if speaker.me {
            Some(owner.clone()).filter(|owner| !owner.is_empty())
        } else {
            contact(conn, session, &speaker.name, "", now).await?
        };
        if let Some(human) = human {
            add_participant(conn, session, &human, created_at).await?;
            hints.push(StoredSpeakerHint {
                id: format!("{}:user_speaker_assignment", word.id),
                word_id: Some(word.id.clone()),
                hint_type: "user_speaker_assignment".into(),
                value: json!({
                    "human_id": human,
                    "scope": "speaker",
                    "channel": MIXED,
                    "speaker_index": index,
                }),
            });
        }
    }
    let started_at = match meeting.started_at {
        Some(ms) => ms,
        None => sqlx::query_scalar("SELECT CAST(unixepoch(?) * 1000 AS INTEGER)")
            .bind(created_at)
            .fetch_one(&mut *conn)
            .await
            .map_err(database("read the date"))?,
    };
    let last = words
        .iter()
        .filter_map(|(_, word)| word.end_ms)
        .fold(0.0, f64::max);
    let words: Vec<StoredTranscriptWord> = words.into_iter().map(|(_, word)| word).collect();
    let failed = |error: serde_json::Error| Error::Invalid(error.to_string());
    sqlx::query(
        "INSERT INTO transcripts (
           id, workspace_id, owner_user_id, session_id, source, language, started_at_ms,
           ended_at_ms, words_json, speaker_hints_json, created_at, updated_at
         )
         SELECT ?, workspace_id, owner_user_id, id, ?, ?, ?, ?, ?, ?, ?, ?
         FROM sessions WHERE id = ?",
    )
    .bind(&id)
    .bind(format!("{}_import", meeting.source))
    .bind(&meeting.language)
    .bind(started_at)
    .bind(started_at.saturating_add(last as i64))
    .bind(serialize_batch_transcript_words(&words).map_err(failed)?)
    .bind(serialize_batch_transcript_hints(&hints).map_err(failed)?)
    .bind(created_at)
    .bind(now)
    .bind(session)
    .execute(conn)
    .await
    .map_err(database("add the transcript"))?;
    Ok(())
}

/// The turns word by word, each word given its share of the turn's time.
fn words(transcript: &str, turns: &[ImportedTurn]) -> Vec<(Option<usize>, StoredTranscriptWord)> {
    let mut words = Vec::new();
    for (index, turn) in turns.iter().enumerate() {
        let spoken: Vec<&str> = turn.text.split_whitespace().collect();
        if spoken.is_empty() {
            continue;
        }
        let start = turn.start_ms.max(0);
        let natural = start.saturating_add(WORD_MS.saturating_mul(spoken.len() as i64));
        let next = turns[index + 1..]
            .iter()
            .map(|next| next.start_ms)
            .find(|next| *next > start);
        let end = turn
            .end_ms
            .filter(|end| *end > start)
            .unwrap_or_else(|| next.map_or(natural, |next| next.min(natural)));
        let letters: usize = spoken.iter().map(|word| word.chars().count()).sum();
        let mut before = 0;
        let at = |before: usize| {
            start as f64 + ((end - start) as f64 * before as f64 / letters as f64).round()
        };
        for word in spoken {
            let from = at(before);
            before += word.chars().count();
            words.push((
                turn.speaker,
                StoredTranscriptWord {
                    id: format!("{transcript}:w{}", words.len()),
                    text: Some(format!(" {word}")),
                    start_ms: Some(from),
                    end_ms: Some(at(before)),
                    channel: Some(MIXED),
                    speaker: None,
                    metadata: None,
                },
            ));
        }
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{GetMeetingInput, get_meeting};

    fn meeting() -> ImportedMeeting {
        ImportedMeeting {
            source: "granola".into(),
            source_id: "not_1".into(),
            former_key: None,
            title: "Reunião de lançamento".into(),
            started_at: Some(1_767_225_600_000),
            ended_at: Some(1_767_229_200_000),
            folders: vec!["Clients/ACME".into(), "Weekly".into()],
            participants: vec![ImportedPerson {
                name: "João Souza".into(),
                email: "joao@acme.test".into(),
            }],
            note: "- follow up".into(),
            summary: "## Decisions\n\n- Launch in May".into(),
            speakers: vec![
                ImportedSpeaker {
                    name: String::new(),
                    me: true,
                },
                ImportedSpeaker {
                    name: "JOÃO SOUZA".into(),
                    me: false,
                },
                ImportedSpeaker::default(),
            ],
            turns: vec![
                ImportedTurn {
                    speaker: Some(0),
                    start_ms: 0,
                    end_ms: Some(1_000),
                    text: "Olá, tudo bem?".into(),
                },
                ImportedTurn {
                    speaker: Some(1),
                    start_ms: 65_000,
                    end_ms: None,
                    text: "Vamos lançar em maio.".into(),
                },
                ImportedTurn {
                    speaker: Some(2),
                    start_ms: 70_000,
                    end_ms: None,
                    text: "Ok.".into(),
                },
            ],
            language: "pt".into(),
        }
    }

    #[tokio::test]
    async fn an_imported_meeting_keeps_its_date_folders_people_and_transcript_once() {
        let db = anlg_db_core::Db::connect_memory_plain().await.unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        let pool = db.pool();

        let MeetingImport::Added(id) = import_meeting(pool, &meeting()).await.unwrap() else {
            panic!("it was not added");
        };
        assert_eq!(
            import_meeting(pool, &meeting()).await.unwrap(),
            MeetingImport::Earlier(EarlierImport::Here)
        );
        let named_anew = ImportedMeeting {
            source: "notion".into(),
            former_key: Some(meeting().key()),
            ..meeting()
        };
        assert_eq!(
            import_meeting(pool, &named_anew).await.unwrap(),
            MeetingImport::Earlier(EarlierImport::Here)
        );

        let found = get_meeting(
            pool,
            GetMeetingInput {
                meeting_id: id.clone(),
            },
        )
        .await
        .unwrap();
        let found = serde_json::to_value(found).unwrap();
        assert!(
            found.to_string().contains("2026-01-01T00:00:00.000Z"),
            "{found}"
        );
        assert!(found.to_string().contains("Clients/ACME"));
        let extra: Vec<String> = sqlx::query_scalar(
            "SELECT folder_path FROM session_extra_folders WHERE session_id = ?",
        )
        .bind(&id)
        .fetch_all(pool)
        .await
        .unwrap();
        assert_eq!(extra, ["Weekly"]);
        // The speaker is the participant, not a second João.
        let joao: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM humans WHERE name LIKE '%Souza'")
            .fetch_one(pool)
            .await
            .unwrap();
        assert_eq!(joao, 1);

        let (words, hints): (String, String) = sqlx::query_as(
            "SELECT words_json, speaker_hints_json FROM transcripts WHERE session_id = ?",
        )
        .bind(&id)
        .fetch_one(pool)
        .await
        .unwrap();
        let words: Vec<serde_json::Value> = serde_json::from_str(&words).unwrap();
        assert_eq!(words[3]["start_ms"], 65_000);
        assert_eq!(words.len(), 8);
        assert!(hints.contains("user_speaker_assignment"));
        let heard = crate::list_meeting_speakers(
            pool,
            crate::ListMeetingSpeakersInput {
                meeting_id: id.clone(),
            },
        )
        .await
        .unwrap()
        .speakers;
        assert_eq!(heard.len(), 3);
        assert_eq!(heard.iter().filter(|speaker| speaker.is_self).count(), 1);
        assert!(heard.iter().any(|speaker| speaker.label == "João Souza"));

        sqlx::query("UPDATE sessions SET deleted_at = 'x', trashed_at = 'x' WHERE id = ?")
            .bind(&id)
            .execute(pool)
            .await
            .unwrap();
        let key = meeting().key();
        assert_eq!(
            earlier_imports(pool, std::slice::from_ref(&key))
                .await
                .unwrap()[&key],
            EarlierImport::InTrash
        );
    }
}
