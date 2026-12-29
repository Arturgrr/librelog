use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use anlg_db_core::Db;
use anlg_transcript::{
    IdentityScope, SegmentKey, StoredTranscriptWord, materialize_live_transcript,
    normalize_stored_transcript, parse_stored_speaker_hints, render_input_from_stored,
};
use anyhow::Context as _;
use gpui::Image;
use serde_json::{Value, json};
use sqlx::SqliteConnection;
use uuid::Uuid;

use super::{ContactKind, create_contact, load_contacts, now};

const USER: &str = "user_speaker_assignment";
const AUTOMATIC: &str = "automatic_speaker_assignment";
const PROVIDER: &str = "provider_speaker_index";

/// Words of one transcript that one voice said.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub transcript: String,
    pub key: SegmentKey,
    pub words: Vec<String>,
}

/// How far a name goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reach {
    /// Everything the voice says in the note.
    Voice,
    /// Only the words, also when what is around them changes.
    Words,
}

/// The words and the voices of a transcript, as they are stored.
struct Stored {
    words: Vec<Value>,
    hints: Vec<Value>,
}

/// Which words an assignment names.
enum Scope {
    Voice {
        channel: Option<i64>,
        speaker: Option<i64>,
    },
    Words(Vec<String>),
}

fn text_of<'a>(value: &'a Value, field: &str) -> &'a str {
    value[field].as_str().unwrap_or_default()
}

/// What a hint says, which is stored as text or as it is.
fn said(hint: &Value) -> Value {
    match &hint["value"] {
        Value::String(text) => serde_json::from_str(text).unwrap_or_default(),
        value => value.clone(),
    }
}

fn is_assignment(hint: &Value) -> bool {
    [USER, AUTOMATIC].contains(&text_of(hint, "type"))
}

fn unique(words: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = HashSet::new();
    words
        .into_iter()
        .filter(|word| !word.is_empty() && seen.insert(word.clone()))
        .collect()
}

impl Stored {
    fn speakers(&self) -> HashMap<String, i64> {
        self.hints
            .iter()
            .filter(|hint| text_of(hint, "type") == PROVIDER)
            .filter_map(|hint| {
                let speaker = said(hint)["speaker_index"].as_f64()? as i64;
                Some((hint["word_id"].as_str()?.to_owned(), speaker))
            })
            .collect()
    }

    fn channels(&self) -> HashMap<String, Option<i64>> {
        self.words
            .iter()
            .map(|word| {
                let channel = word["channel"].as_f64().map(|channel| channel as i64);
                (text_of(word, "id").to_owned(), channel)
            })
            .collect()
    }

    fn scope(
        hint: &Value,
        channels: &HashMap<String, Option<i64>>,
        speakers: &HashMap<String, i64>,
    ) -> Option<Scope> {
        let value = said(hint);
        let channel = value["channel"].as_f64().map(|channel| channel as i64);
        let speaker = &value["speaker_index"];
        if value["scope"] == "speaker"
            && matches!(channel, Some(0..=2))
            && (speaker.is_number() || speaker.is_null() && value.get("speaker_index").is_some())
        {
            return Some(Scope::Voice {
                channel,
                speaker: speaker.as_f64().map(|speaker| speaker as i64),
            });
        }
        if value["scope"] == "segment"
            && let Some(words) = value["word_ids"].as_array()
        {
            let words = words.iter().filter_map(|word| word.as_str());
            return Some(Scope::Words(unique(words.map(str::to_owned))));
        }
        let word = hint["word_id"].as_str()?;
        Some(Scope::Voice {
            channel: *channels.get(word)?,
            speaker: speakers.get(word).copied(),
        })
    }

    /// Names who said the words, over what was chosen before for them.
    fn assign(&mut self, part: &Part, human: &str, reach: Reach, extend: bool) {
        let Some(anchor) = part.words.first().cloned() else {
            return;
        };
        let whole = reach == Reach::Voice && part.key.speaker_index.is_some();
        let words = unique(part.words.iter().cloned());
        let channel = part.key.channel as i64;
        let speaker = part.key.speaker_index.map(i64::from);
        let (id, value) = if whole {
            let value = json!({
                "human_id": human,
                "scope": "speaker",
                "channel": channel,
                "speaker_index": speaker,
            });
            (format!("{anchor}:{USER}"), value)
        } else {
            let mut value = json!({
                "human_id": human,
                "scope": "segment",
                "word_ids": words,
            });
            if !extend || speaker.is_none() {
                value["extend_to_adjacent"] = false.into();
            }
            (format!("{anchor}:{USER}:segment"), value)
        };
        let speakers = self.speakers();
        let mut channels = self.channels();
        for hint in &self.hints {
            if text_of(hint, "type") == PROVIDER
                && let Some(channel) = said(hint)["channel"].as_f64()
                && let Some(known) = channels.get_mut(text_of(hint, "word_id"))
            {
                *known = Some(channel as i64);
            }
        }
        let named: HashSet<&String> = words.iter().collect();
        let is_named = |word: &String| {
            if whole {
                channels.get(word).copied().flatten() == Some(channel)
                    && speakers.get(word).copied() == speaker
            } else {
                named.contains(word)
            }
        };
        let mut hints = Vec::with_capacity(self.hints.len() + 1);
        for mut hint in std::mem::take(&mut self.hints) {
            if !is_assignment(&hint) {
                hints.push(hint);
                continue;
            }
            match Self::scope(&hint, &channels, &speakers) {
                Some(Scope::Words(before)) => {
                    let left: Vec<&String> = before.iter().filter(|word| !is_named(word)).collect();
                    if left.len() < before.len() {
                        let Some(first) = left.first() else {
                            continue;
                        };
                        let mut value = said(&hint);
                        value["word_ids"] = json!(left);
                        let kind = text_of(&hint, "type").to_owned();
                        hint["id"] = format!("{first}:{kind}:segment").into();
                        hint["word_id"] = json!(first);
                        hint["value"] = value.to_string().into();
                    }
                    hints.push(hint);
                }
                _ if hint["id"] == id.as_str() => {}
                Some(Scope::Voice {
                    channel: of,
                    speaker: who,
                }) if whole
                    && of == Some(channel)
                    && (who.is_none() || speaker.is_none() || who == speaker) => {}
                _ => hints.push(hint),
            }
        }
        hints.push(json!({
            "id": id,
            "word_id": anchor,
            "type": USER,
            "value": value.to_string(),
        }));
        self.hints = hints;
    }

    /// Makes the words of the voice they are joined to.
    fn join(&mut self, to: &SegmentKey, words: &[String]) {
        let words = unique(words.iter().cloned());
        if words.is_empty() {
            return;
        }
        if let Some(human) = to.speaker_human_id.clone().filter(|id| !id.is_empty()) {
            let part = Part {
                transcript: String::new(),
                key: to.clone(),
                words,
            };
            self.assign(&part, &human, Reach::Words, true);
            return;
        }
        let Some(speaker) = to.speaker_index else {
            return;
        };
        let (speakers, channels) = (self.speakers(), self.channels());
        let joined: HashSet<&str> = words.iter().map(String::as_str).collect();
        let mut done = HashSet::new();
        let mut hints = Vec::with_capacity(self.hints.len());
        for mut hint in std::mem::take(&mut self.hints) {
            let word = text_of(&hint, "word_id").to_owned();
            let here = joined.contains(word.as_str());
            if here && text_of(&hint, "type") == PROVIDER {
                let channel = said(&hint)["channel"]
                    .as_f64()
                    .map(|channel| channel as i64)
                    .or(channels.get(&word).copied().flatten())
                    .unwrap_or(0);
                hint["value"] = json!({ "channel": channel, "speaker_index": speaker })
                    .to_string()
                    .into();
                done.insert(word);
            } else if is_assignment(&hint) {
                match Self::scope(&hint, &channels, &speakers) {
                    Some(Scope::Voice { .. }) => {}
                    Some(Scope::Words(before))
                        if before.iter().any(|word| joined.contains(word.as_str())) =>
                    {
                        continue;
                    }
                    _ if here => continue,
                    _ => {}
                }
            }
            hints.push(hint);
        }
        for word in &words {
            if let Some(channel) = channels.get(word).filter(|_| !done.contains(word)) {
                hints.push(json!({
                    "id": format!("{word}:{PROVIDER}"),
                    "word_id": word,
                    "type": PROVIDER,
                    "value": json!({ "channel": channel, "speaker_index": speaker }).to_string(),
                }));
            }
        }
        self.hints = hints;
    }

    /// Puts another text in the place of the words. Each keeps its time, and the
    /// last one takes what is left.
    fn rewrite(&mut self, words: &[String], text: &str) {
        let chosen: HashSet<&str> = words.iter().map(String::as_str).collect();
        let tokens: Vec<&str> = text.split_whitespace().collect();
        let count = self
            .words
            .iter()
            .filter(|word| chosen.contains(text_of(word, "id")))
            .count();
        let mut index = 0;
        for word in &mut self.words {
            if !chosen.contains(text_of(word, "id")) {
                continue;
            }
            let next = if index + 1 == count {
                tokens.get(index..).unwrap_or_default().join(" ")
            } else {
                tokens.get(index).copied().unwrap_or_default().to_owned()
            };
            index += 1;
            if text_of(word, "text") != next {
                word["text"] = next.into();
            }
        }
    }

    /// Rewrites the words, and gives what comes after a place of the text to
    /// someone else.
    fn split(&mut self, part: &Part, text: &str, at: usize, human: &str) -> bool {
        if text[at..].trim().is_empty() {
            return false;
        }
        let chosen: HashSet<&str> = part.words.iter().map(String::as_str).collect();
        let tokens: Vec<(usize, &str)> = text
            .split_whitespace()
            .map(|token| (token.as_ptr() as usize - text.as_ptr() as usize, token))
            .collect();
        let end = tokens
            .last()
            .map_or(text.len(), |(at, token)| at + token.len());
        let count = self
            .words
            .iter()
            .filter(|word| chosen.contains(text_of(word, "id")))
            .count();
        let (mut index, mut after) = (0, Vec::new());
        let mut words = Vec::with_capacity(self.words.len() + 1);
        for mut word in std::mem::take(&mut self.words) {
            if !chosen.contains(text_of(&word, "id")) {
                words.push(word);
                continue;
            }
            let from = tokens.get(index).map_or(text.len(), |(at, _)| *at);
            let to = if index + 1 == count {
                end.max(from)
            } else {
                from + tokens.get(index).map_or(0, |(_, token)| token.len())
            };
            index += 1;
            let halves = (from < at && at < to)
                .then(|| (text[from..at].trim(), text[at..to].trim()))
                .filter(|(before, after)| !before.is_empty() && !after.is_empty());
            if let Some((before, rest)) = halves {
                let mut second = word.clone();
                let id = Uuid::new_v4().to_string();
                word["text"] = before.into();
                second["text"] = rest.into();
                second["id"] = id.clone().into();
                if let (Some(start), Some(end)) =
                    (word["start_ms"].as_f64(), word["end_ms"].as_f64())
                {
                    let share = (at - from) as f64 / (to - from) as f64;
                    let middle = (start + (end - start) * share).round();
                    word["end_ms"] = json!(middle as i64);
                    second["start_ms"] = json!(middle as i64);
                }
                after.push(id);
                words.extend([word, second]);
                continue;
            }
            let next = text[from..to].trim();
            if !next.is_empty() && from >= at {
                after.push(text_of(&word, "id").to_owned());
            }
            word["text"] = next.into();
            words.push(word);
        }
        self.words = words;
        if after.is_empty() {
            return false;
        }
        let part = Part {
            words: after,
            ..part.clone()
        };
        self.assign(&part, human, Reach::Words, false);
        true
    }
}

/// The words of a transcript that can be read.
pub(super) async fn words(
    connection: &mut SqliteConnection,
    transcript: &str,
) -> anyhow::Result<Vec<StoredTranscriptWord>> {
    let stored = read(connection, transcript).await?;
    let words = stored.words.into_iter();
    Ok(words
        .filter_map(|word| serde_json::from_value(word).ok())
        .collect())
}

async fn read(connection: &mut SqliteConnection, transcript: &str) -> anyhow::Result<Stored> {
    let (words, hints): (String, String) = sqlx::query_as(
        "SELECT words_json, speaker_hints_json FROM transcripts
         WHERE id = ? AND deleted_at IS NULL",
    )
    .bind(transcript)
    .fetch_one(&mut *connection)
    .await?;
    let pending: Vec<String> = sqlx::query_scalar(
        "SELECT delta_json FROM transcript_live_deltas WHERE transcript_id = ? ORDER BY sequence",
    )
    .bind(transcript)
    .fetch_all(&mut *connection)
    .await?;
    let stored: Vec<Value> = serde_json::from_str(&words).context("read the words")?;
    let nameless = |word: &Value| text_of(word, "id").is_empty();
    if pending.is_empty() && !stored.iter().any(nameless) {
        return Ok(Stored {
            words: stored,
            hints: serde_json::from_str(&hints).context("read the voices")?,
        });
    }
    let count = stored.len();
    let (words, hints) =
        normalize_stored_transcript(transcript, stored, parse_stored_speaker_hints(&hints));
    anyhow::ensure!(words.len() == count, "a word could not be read");
    let pending = pending
        .iter()
        .map(|delta| serde_json::from_str(delta))
        .collect::<Result<Vec<_>, _>>()
        .context("read what was just said")?;
    let (words, hints) = materialize_live_transcript(words, hints, &pending);
    let values = |list: Value| match list {
        Value::Array(list) => list,
        _ => Vec::new(),
    };
    Ok(Stored {
        words: values(serde_json::to_value(words)?),
        hints: values(serde_json::to_value(hints)?),
    })
}

/// Changes a transcript as it is now. What a meeting that ended badly left to
/// add to it goes in with the change.
async fn change(
    connection: &mut SqliteConnection,
    transcript: &str,
    change: impl FnOnce(&mut Stored) -> bool,
) -> anyhow::Result<()> {
    let mut stored = read(connection, transcript).await?;
    if !change(&mut stored) {
        return Ok(());
    }
    sqlx::query(
        "UPDATE transcripts SET words_json = ?, speaker_hints_json = ?,
           content_revision = content_revision + 1, updated_at = ?
         WHERE id = ?",
    )
    .bind(serde_json::to_string(&stored.words)?)
    .bind(serde_json::to_string(&stored.hints)?)
    .bind(now())
    .bind(transcript)
    .execute(&mut *connection)
    .await?;
    for delete in [
        "DELETE FROM transcript_live_deltas WHERE transcript_id = ?",
        "DELETE FROM transcript_live_state WHERE transcript_id = ?",
    ] {
        sqlx::query(delete)
            .bind(transcript)
            .execute(&mut *connection)
            .await?;
    }
    Ok(())
}

/// Names who said the parts. With `Reach::Voice`, a person takes the place of
/// another in all the transcripts of the note.
pub async fn name_voice(
    db: &Db,
    note: &str,
    parts: &[Part],
    human: &str,
    reach: Reach,
    extend: bool,
) -> anyhow::Result<()> {
    let mut transaction = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    let transcripts: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM transcripts WHERE session_id = ? AND deleted_at IS NULL
         ORDER BY started_at_ms, created_at, id",
    )
    .bind(note)
    .fetch_all(&mut *transaction)
    .await?;
    for part in parts {
        anyhow::ensure!(
            transcripts.contains(&part.transcript),
            "the transcript is no longer in the note"
        );
        change(&mut transaction, &part.transcript, |stored| {
            stored.assign(part, human, reach, extend);
            true
        })
        .await?;
        let before = part.key.speaker_human_id.as_deref().unwrap_or_default();
        if reach != Reach::Voice || before.is_empty() {
            continue;
        }
        for transcript in transcripts.iter().filter(|id| **id != part.transcript) {
            change(&mut transaction, transcript, |stored| {
                let words = stored.said_by(before);
                if words.is_empty() {
                    return false;
                }
                let part = Part {
                    words,
                    ..part.clone()
                };
                stored.assign(&part, human, Reach::Words, false);
                true
            })
            .await?;
        }
    }
    transaction.commit().await?;
    Ok(())
}

impl Stored {
    /// The words that the transcript shows as someone's.
    fn said_by(&self, human: &str) -> Vec<String> {
        let typed = |list: &[Value]| {
            let read = |value: &Value| serde_json::from_value(value.clone()).ok();
            list.iter().filter_map(read).collect::<Vec<_>>()
        };
        let words = typed(&self.words);
        let hints = parse_stored_speaker_hints(&Value::from(self.hints.clone()).to_string());
        let Some(shown) = render_input_from_stored(None, &words, &hints) else {
            return Vec::new();
        };
        let (mut by_word, mut by_voice) = (HashMap::new(), HashMap::new());
        for assignment in &shown.assignments {
            let who = assignment.human_id.as_str();
            match &assignment.scope {
                IdentityScope::Words { word_ids } => {
                    by_word.extend(word_ids.iter().map(|word| (word.as_str(), who)));
                }
                IdentityScope::ChannelSpeaker {
                    channel,
                    speaker_index,
                } => {
                    by_voice.insert((*channel as i32, Some(*speaker_index)), who);
                }
                _ => {}
            }
        }
        shown
            .words
            .iter()
            .filter(|word| {
                let voice = (word.channel.min(2), word.speaker_index);
                by_word.get(word.id.as_str()).or(by_voice.get(&voice)) == Some(&human)
            })
            .map(|word| word.id.clone())
            .collect()
    }
}

/// Makes the parts of the voice `to`, as when a model took one for two.
pub async fn join_voices(db: &Db, parts: &[Part], to: &SegmentKey) -> anyhow::Result<()> {
    let mut transaction = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    for part in parts {
        change(&mut transaction, &part.transcript, |stored| {
            stored.join(to, &part.words);
            true
        })
        .await?;
    }
    transaction.commit().await?;
    Ok(())
}

/// Corrects what the words say.
pub async fn rewrite_words(db: &Db, parts: &[Part], text: &str) -> anyhow::Result<()> {
    let mut transaction = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    for part in parts {
        change(&mut transaction, &part.transcript, |stored| {
            stored.rewrite(&part.words, text);
            true
        })
        .await?;
    }
    transaction.commit().await?;
    Ok(())
}

/// Corrects what the words say, and gives those from `at` on to someone else.
pub async fn split_turn(
    db: &Db,
    part: &Part,
    text: &str,
    at: usize,
    human: &str,
) -> anyhow::Result<()> {
    let mut transaction = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    change(&mut transaction, &part.transcript, |stored| {
        stored.split(part, text, at, human)
    })
    .await?;
    transaction.commit().await?;
    Ok(())
}

/// Someone who may have said something in a note.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    pub id: String,
    /// Empty for the person who uses the app.
    pub name: String,
    pub email: String,
    pub emails: Vec<String>,
    pub photo: Option<Arc<Image>>,
    pub is_self: bool,
    /// Whether they are among the people of the note.
    pub is_here: bool,
}

/// Who is named as the one that spoke.
#[derive(Clone, Debug, PartialEq)]
pub enum Person {
    Known(String),
    New(String),
}

/// The people of the note, and then everyone else.
pub async fn load_candidates(db: &Db, note: &str) -> anyhow::Result<Vec<Candidate>> {
    let here: Vec<(String, String, String, bool)> = sqlx::query_as(
        "SELECT participant.human_id,
           COALESCE(NULLIF(human.name, ''), participant.display_name),
           COALESCE(NULLIF(human.email, ''), participant.email),
           participant.human_id = session.owner_user_id
         FROM session_participants AS participant
         JOIN sessions AS session ON session.id = participant.session_id
         LEFT JOIN humans AS human
           ON human.id = participant.human_id AND human.deleted_at IS NULL
         WHERE participant.session_id = ? AND participant.deleted_at IS NULL
           AND participant.source <> 'excluded' AND participant.human_id <> ''
         ORDER BY 2, 3, participant.id",
    )
    .bind(note)
    .fetch_all(db.pool())
    .await?;
    let contacts = load_contacts(db).await?;
    let mut people: Vec<Candidate> = Vec::new();
    for (id, name, email, is_self) in here {
        let same = |one: &Candidate| {
            one.id == id || !email.is_empty() && one.email.eq_ignore_ascii_case(&email)
        };
        if people.iter().any(same) {
            continue;
        }
        let known = contacts.person(&id);
        people.push(Candidate {
            photo: known.and_then(|person| person.photo.clone()),
            emails: known.map_or_else(Vec::new, |person| person.more_emails.clone()),
            name: if is_self {
                String::new()
            } else {
                name.trim().to_owned()
            },
            email: if is_self { String::new() } else { email },
            is_self,
            is_here: true,
            id,
        });
    }
    let listed = people.len();
    for person in contacts.people {
        let mail = person.email.trim();
        let same = |one: &Candidate| {
            one.id == person.id || !mail.is_empty() && one.email.eq_ignore_ascii_case(mail)
        };
        if person.label().is_empty() || people[..listed].iter().any(same) {
            continue;
        }
        people.push(Candidate {
            name: person.label().to_owned(),
            email: mail.to_owned(),
            id: person.id,
            emails: person.more_emails,
            photo: person.photo,
            is_self: false,
            is_here: false,
        });
    }
    Ok(people)
}

/// The contact of who spoke, which is made when there is none, among the people
/// of the note.
pub async fn speaker_contact(db: &Db, note: &str, person: Person) -> anyhow::Result<String> {
    let human = match person {
        Person::Known(id) => id,
        Person::New(name) => {
            let name = name.trim();
            let contacts = load_contacts(db).await?;
            let same =
                |known: &&super::Person| known.name.trim().to_lowercase() == name.to_lowercase();
            match contacts.people.iter().find(same) {
                Some(known) => known.id.clone(),
                None => create_contact(db, ContactKind::Human, name).await?.id,
            }
        }
    };
    add_participant(db, note, &human).await?;
    Ok(human)
}

/// Those who are named as someone that spoke in the note.
pub(super) async fn named_voices(db: &Db, note: &str) -> anyhow::Result<HashSet<String>> {
    let hints: Vec<String> = sqlx::query_scalar(
        "SELECT speaker_hints_json FROM transcripts
         WHERE session_id = ? AND deleted_at IS NULL",
    )
    .bind(note)
    .fetch_all(db.pool())
    .await?;
    let hints = hints
        .iter()
        .filter_map(|hints| serde_json::from_str::<Vec<Value>>(hints).ok())
        .flatten();
    Ok(hints
        .filter(is_assignment)
        .map(|hint| text_of(&said(&hint), "human_id").to_owned())
        .collect())
}

/// Takes a person's name from all they said in the note.
pub(super) async fn forget_voice(db: &Db, note: &str, human: &str) -> anyhow::Result<()> {
    let mut transaction = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    let transcripts: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM transcripts WHERE session_id = ? AND deleted_at IS NULL",
    )
    .bind(note)
    .fetch_all(&mut *transaction)
    .await?;
    for transcript in transcripts {
        change(&mut transaction, &transcript, |stored| {
            let before = stored.hints.len();
            stored
                .hints
                .retain(|hint| !is_assignment(hint) || text_of(&said(hint), "human_id") != human);
            stored.hints.len() != before
        })
        .await?;
    }
    transaction.commit().await?;
    Ok(())
}

/// Adds who spoke to the people of the note, when they were not.
pub(super) async fn add_participant(db: &Db, note: &str, human: &str) -> anyhow::Result<()> {
    let now = now();
    let mut transaction = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    anlg_db_app::revive_excluded_session_participant(&mut transaction, note, human, "manual", &now)
        .await?;
    let id = Uuid::new_v4().to_string();
    anlg_db_app::insert_manual_session_participant(
        &mut transaction,
        &id,
        note,
        human,
        "manual",
        &now,
    )
    .await?;
    transaction.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use anlg_transcript::ChannelProfile;

    use super::*;
    use crate::store::{
        Mark, Store, Transcript, add_mark, clear_transcript, create_note, load_transcript,
        remove_mark, restore_version,
    };

    /// Two voices of a call, in two transcripts, that a model numbered.
    fn call(test: impl AsyncFnOnce(&Db, &str)) {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        store.block_on(|db| async move {
            let note = create_note(&db, "").await.unwrap();
            for (id, name) in [("lia", "Lia"), ("rui", "Rui")] {
                sqlx::query("INSERT INTO humans (id, name, owner_user_id) VALUES (?, ?, 'me')")
                    .bind(id)
                    .bind(name)
                    .execute(db.pool())
                    .await
                    .unwrap();
            }
            for (transcript, start) in [("t1", 1_000), ("t2", 61_000)] {
                let said = [
                    ("Oi", 0),
                    ("gente.", 0),
                    ("Bom", 1),
                    ("dia.", 1),
                    ("Certo.", 0),
                ];
                let mut words = Vec::new();
                let mut hints = Vec::new();
                for (index, (text, speaker)) in said.into_iter().enumerate() {
                    let id = format!("{transcript}-{index}");
                    words.push(json!({
                        "id": id, "text": text, "channel": 1, "kept": "as it is",
                        "start_ms": index * 1000, "end_ms": index * 1000 + 900,
                    }));
                    hints.push(json!({
                        "id": format!("{id}:p"), "word_id": id, "type": PROVIDER,
                        "value": json!({ "channel": 1, "speaker_index": speaker }).to_string(),
                    }));
                }
                sqlx::query(
                    "INSERT INTO transcripts (id, owner_user_id, session_id, language,
                       started_at_ms, words_json, speaker_hints_json)
                     VALUES (?, 'me', ?, 'pt', ?, ?, ?)",
                )
                .bind(transcript)
                .bind(&note)
                .bind(start)
                .bind(json!(words).to_string())
                .bind(json!(hints).to_string())
                .execute(db.pool())
                .await
                .unwrap();
            }
            test(&db, &note).await;
        });
    }

    async fn load(db: &Db, note: &str) -> Transcript {
        load_transcript(db, note, false, "pt").await.unwrap()
    }

    fn read(transcript: &Transcript) -> Vec<String> {
        let line = |turn: &crate::store::Turn| {
            format!("{}: {}", turn.speaker.as_ref().unwrap().label, turn.text)
        };
        transcript.turns.iter().map(line).collect()
    }

    #[test]
    fn a_name_goes_to_all_the_voice_says_and_a_person_to_every_transcript() {
        call(async |db, note| {
            let before = load(db, note).await;
            let part = before.turns[0].part.clone().unwrap();
            name_voice(db, note, &[part], "lia", Reach::Voice, true)
                .await
                .unwrap();
            let named = load(db, note).await;
            let lines = read(&named);
            assert_eq!(lines[0], "Lia: Oi gente.");
            assert_eq!(lines[2], "Lia: Certo.");
            assert!(!lines[1].starts_with("Lia"), "{lines:?}");
            assert!(!lines[3].starts_with("Lia"), "{lines:?}");

            let second = named.turns[3].part.clone().unwrap();
            name_voice(db, note, &[second], "lia", Reach::Voice, true)
                .await
                .unwrap();
            let both = load(db, note).await;
            let first = both.turns[0].part.clone().unwrap();
            assert_eq!(first.key.speaker_human_id.as_deref(), Some("lia"));
            name_voice(db, note, &[first], "rui", Reach::Voice, true)
                .await
                .unwrap();
            let lines = read(&load(db, note).await);
            assert!(
                !lines.iter().any(|line| line.starts_with("Lia")),
                "{lines:?}"
            );
            assert_eq!(
                lines.iter().filter(|line| line.starts_with("Rui")).count(),
                4
            );
        });
    }

    #[test]
    fn a_turn_is_named_alone_split_and_joined() {
        call(async |db, note| {
            let part = load(db, note).await.turns[2].part.clone().unwrap();
            name_voice(db, note, &[part], "rui", Reach::Words, true)
                .await
                .unwrap();
            let shown = load(db, note).await;
            assert_eq!(read(&shown)[2], "Rui: Certo.");
            assert!(!read(&shown)[0].starts_with("Rui"));

            let part = shown.turns[0].part.clone().unwrap();
            split_turn(db, &part, "Oi, gente boa", 5, "lia")
                .await
                .unwrap();
            let split = load(db, note).await;
            let lines = read(&split);
            assert!(lines[0].ends_with("Oi, g"), "{lines:?}");
            assert_eq!(lines[1], "Lia: ente boa");
            assert_eq!(split.turns[1].words[0].start, 1_100);

            let to = split.turns[1].part.clone().unwrap().key;
            let parts = [0, 1].map(|index| split.turns[index].part.clone().unwrap());
            join_voices(db, &parts, &to).await.unwrap();
            assert_eq!(read(&load(db, note).await)[0], "Lia: Oi, g ente boa");
        });
    }

    #[test]
    fn joining_to_a_voice_without_a_name_gives_its_number() {
        call(async |db, note| {
            let shown = load(db, note).await;
            let parts: Vec<Part> = shown.turns[..3]
                .iter()
                .map(|turn| turn.part.clone().unwrap())
                .collect();
            join_voices(db, &parts, &parts[0].key).await.unwrap();
            let joined = load(db, note).await;
            assert_eq!(joined.turns[0].text, "Oi gente. Bom dia. Certo.");
            assert_eq!(
                joined.turns[0].part.as_ref().unwrap().key.speaker_index,
                Some(0)
            );
            assert_eq!(parts[0].key.channel, ChannelProfile::RemoteParty);
        });
    }

    #[test]
    fn corrected_words_keep_their_times_and_what_else_they_have() {
        call(async |db, note| {
            let turn = load(db, note).await.turns[0].clone();
            assert_eq!(turn.whole, "Oi gente.");
            let part = turn.part.unwrap();
            rewrite_words(db, std::slice::from_ref(&part), "Olá, minha gente querida.")
                .await
                .unwrap();
            let shown = load(db, note).await;
            assert_eq!(shown.turns[0].text, "Olá, minha gente querida.");
            assert_eq!(shown.turns[0].words[1].start, 1_000);
            let stored: String =
                sqlx::query_scalar("SELECT words_json FROM transcripts WHERE id = 't1'")
                    .fetch_one(db.pool())
                    .await
                    .unwrap();
            assert_eq!(stored.matches("as it is").count(), 5);
            rewrite_words(db, &[part], "").await.unwrap();
            assert_eq!(load(db, note).await.turns[0].text, "Bom dia.");
        });
    }

    #[test]
    fn voices_marks_and_versions_of_a_note() {
        call(async |db, note| {
            let shown = load(db, note).await;
            let voices = shown.voices();
            assert_eq!(voices.len(), 4);
            assert_eq!(
                (voices[0].words, voices[0].sample.as_str()),
                (3, "Oi gente. Certo.")
            );
            let mark = Mark {
                id: String::new(),
                start: 0,
                end: 900,
                text: "Oi".into(),
                comment: " começo ".into(),
            };
            add_mark(db, note, mark).await.unwrap();
            let marks = load(db, note).await.marks;
            assert_eq!(marks[0].comment, "começo");
            remove_mark(db, &marks[0].id).await.unwrap();
            assert!(load(db, note).await.marks.is_empty());

            clear_transcript(db, note).await.unwrap();
            let cleared = load(db, note).await;
            assert!(cleared.turns.is_empty());
            assert_eq!(cleared.versions[0].reason, "cleared");
            restore_version(db, &cleared.versions[0].id).await.unwrap();
            let back = load(db, note).await;
            assert_eq!((back.turns.len(), back.versions.len()), (6, 0));
        });
    }
}
