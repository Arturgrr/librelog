//! Who spoke in a meeting, and naming them from the CLI and MCP. Speakers are
//! grouped the way the desktop's speaker list groups them, and a name is
//! saved as the same speaker hint the desktop writes when you pick a person
//! for a speaker. An agent's guess is saved as an automatic assignment, which
//! a person's own choice always overrides, until someone confirms or
//! discards it.

use std::collections::{BTreeMap, HashSet};

use anlg_transcript::{ChannelProfile, RenderedTranscriptSegment, render_transcript_segments};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use specta::Type;
use sqlx::{SqliteConnection, SqlitePool};

use crate::notes::{in_transaction, now};
use crate::transcript_render::{build_render_request, normalize_transcript, parse_hint_value};
use crate::{Error, MeetingExport, Result, get_meeting_export};

/// The tables a speaker write changes; the running app refreshes them.
pub const SPEAKER_TABLES: [&str; 2] = ["transcripts", "humans"];

const USER_ASSIGNMENT: &str = "user_speaker_assignment";
const AUTOMATIC_ASSIGNMENT: &str = "automatic_speaker_assignment";
const SAMPLE_MAX_CHARS: usize = 120;
const MAX_NAME_CHARS: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct MeetingSpeaker {
    #[schemars(description = "Stable id of this speaker in this meeting")]
    pub speaker_id: String,
    #[schemars(description = "Position in the list, most words first; also accepted as speaker")]
    pub number: u32,
    #[schemars(description = "The name the transcript shows")]
    pub label: String,
    pub human_id: Option<String>,
    #[schemars(description = "The recording user")]
    pub is_self: bool,
    #[schemars(
        description = "confirmed (a person chose the name), proposed (an automatic or agent guess), suggested (the call app's guess, not yet a contact) or unnamed"
    )]
    pub status: String,
    #[schemars(description = "The name a proposal or suggestion would give")]
    pub suggested_name: Option<String>,
    #[schemars(description = "mic, call or mixed")]
    pub channel: String,
    pub word_count: u32,
    #[schemars(description = "The first words this speaker said")]
    pub sample: String,
    #[schemars(description = "Milliseconds into the meeting of their first word")]
    pub first_word_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct MeetingSpeakers {
    pub meeting_id: String,
    pub speakers: Vec<MeetingSpeaker>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct ListMeetingSpeakersInput {
    #[schemars(description = "Librelog meeting id")]
    pub meeting_id: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct NameMeetingSpeakerInput {
    #[schemars(description = "Librelog meeting id")]
    pub meeting_id: String,
    #[schemars(description = "speaker_id or number from list_meeting_speakers")]
    pub speaker: String,
    #[schemars(
        description = "The person's name; an existing contact with this exact name is reused, otherwise one is created"
    )]
    pub name: Option<String>,
    #[schemars(description = "An existing contact's id, instead of name")]
    pub human_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct MeetingSpeakerInput {
    #[schemars(description = "Librelog meeting id")]
    pub meeting_id: String,
    #[schemars(description = "speaker_id or number from list_meeting_speakers")]
    pub speaker: String,
}

/// How a name is saved: as the person's own choice, or as a guess.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpeakerNaming {
    Confirmed,
    Proposed,
}

/// A listed speaker and what a write needs to find its words again.
struct Resolved {
    speaker: MeetingSpeaker,
    transcript_id: String,
    channel: i32,
    speaker_index: Option<i32>,
    word_ids: Vec<String>,
    proposed_human_id: Option<String>,
}

pub async fn list_meeting_speakers(
    pool: &SqlitePool,
    input: ListMeetingSpeakersInput,
) -> Result<MeetingSpeakers> {
    let export = get_meeting_export(pool, input.meeting_id.clone()).await?;
    Ok(MeetingSpeakers {
        meeting_id: input.meeting_id,
        speakers: resolve(&export)
            .into_iter()
            .map(|resolved| resolved.speaker)
            .collect(),
    })
}

/// Names a speaker, as a confirmed choice or as a proposal, and lists the
/// meeting's speakers again.
pub async fn name_meeting_speaker(
    pool: &SqlitePool,
    input: NameMeetingSpeakerInput,
    naming: SpeakerNaming,
) -> Result<MeetingSpeakers> {
    let target = match (input.human_id, input.name) {
        (Some(human_id), None) if !human_id.trim().is_empty() => {
            Target::Human(human_id.trim().to_string())
        }
        (None, Some(name)) => Target::Name(clean_name(&name)?),
        _ => {
            return Err(Error::Invalid(
                "give either a name or a human_id".to_string(),
            ));
        }
    };
    let speaker = find(pool, &input.meeting_id, &input.speaker).await?;
    in_transaction(pool, async |conn| {
        let human_id = target.human_id(conn).await?;
        let kind = match naming {
            SpeakerNaming::Confirmed => USER_ASSIGNMENT,
            SpeakerNaming::Proposed => AUTOMATIC_ASSIGNMENT,
        };
        rewrite_hints(conn, &input.meeting_id, &speaker, |hints| {
            assign(hints, &speaker, kind, &human_id)
        })
        .await
    })
    .await?;
    list_meeting_speakers(
        pool,
        ListMeetingSpeakersInput {
            meeting_id: input.meeting_id,
        },
    )
    .await
}

/// Keeps a proposed or suggested name as the person's own choice.
pub async fn confirm_meeting_speaker(
    pool: &SqlitePool,
    input: MeetingSpeakerInput,
) -> Result<MeetingSpeakers> {
    let speaker = find(pool, &input.meeting_id, &input.speaker).await?;
    let target = match speaker.speaker.status.as_str() {
        "proposed" => speaker.proposed_human_id.clone().map(Target::Human),
        "suggested" => speaker
            .proposed_human_id
            .clone()
            .map(Target::Human)
            .or_else(|| speaker.speaker.suggested_name.clone().map(Target::Name)),
        _ => None,
    };
    let Some(target) = target else {
        return Err(Error::Invalid(format!(
            "speaker {} has no proposed name to confirm; name them instead",
            speaker.speaker.number
        )));
    };
    in_transaction(pool, async |conn| {
        let human_id = target.human_id(conn).await?;
        rewrite_hints(conn, &input.meeting_id, &speaker, |hints| {
            assign(hints, &speaker, USER_ASSIGNMENT, &human_id)
        })
        .await
    })
    .await?;
    list_meeting_speakers(
        pool,
        ListMeetingSpeakersInput {
            meeting_id: input.meeting_id,
        },
    )
    .await
}

/// Drops the automatic or agent guesses for a speaker; a name a person chose
/// stays.
pub async fn discard_meeting_speaker_proposal(
    pool: &SqlitePool,
    input: MeetingSpeakerInput,
) -> Result<MeetingSpeakers> {
    let speaker = find(pool, &input.meeting_id, &input.speaker).await?;
    if speaker.speaker.status != "proposed" {
        return Err(Error::Invalid(format!(
            "speaker {} has no proposed name to discard",
            speaker.speaker.number
        )));
    }
    in_transaction(pool, async |conn| {
        rewrite_hints(conn, &input.meeting_id, &speaker, |hints| {
            release(hints, &speaker, &[AUTOMATIC_ASSIGNMENT])
        })
        .await
    })
    .await?;
    list_meeting_speakers(
        pool,
        ListMeetingSpeakersInput {
            meeting_id: input.meeting_id,
        },
    )
    .await
}

enum Target {
    Human(String),
    Name(String),
}

impl Target {
    async fn human_id(&self, conn: &mut SqliteConnection) -> Result<String> {
        match self {
            Target::Human(id) => {
                let found: Option<String> =
                    sqlx::query_scalar("SELECT id FROM humans WHERE id = ? AND deleted_at IS NULL")
                        .bind(id)
                        .fetch_optional(&mut *conn)
                        .await
                        .map_err(database("find the contact"))?;
                found.ok_or_else(|| Error::NotFound(format!("contact '{id}'")))
            }
            Target::Name(name) => {
                let existing: Option<String> = sqlx::query_scalar(
                    "SELECT id FROM humans
                     WHERE deleted_at IS NULL AND lower(trim(name)) = lower(?)
                     ORDER BY created_at, id LIMIT 1",
                )
                .bind(name)
                .fetch_optional(&mut *conn)
                .await
                .map_err(database("find the contact"))?;
                if let Some(id) = existing {
                    return Ok(id);
                }
                let id = uuid::Uuid::new_v4().to_string();
                let now = now(conn).await?;
                anlg_db_app::create_human(conn, &id, "", name, "", &now)
                    .await
                    .map_err(database("create the contact"))?;
                Ok(id)
            }
        }
    }
}

fn database(action: &'static str) -> impl Fn(sqlx::Error) -> Error {
    move |source| Error::Database { action, source }
}

fn clean_name(name: &str) -> Result<String> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return Err(Error::Invalid("the name is empty".to_string()));
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(Error::Invalid(format!(
            "a name has at most {MAX_NAME_CHARS} characters"
        )));
    }
    Ok(name)
}

async fn find(pool: &SqlitePool, meeting_id: &str, speaker: &str) -> Result<Resolved> {
    let export = get_meeting_export(pool, meeting_id.to_string()).await?;
    let wanted = speaker.trim();
    resolve(&export)
        .into_iter()
        .find(|resolved| {
            resolved.speaker.speaker_id == wanted
                || wanted.parse::<u32>().ok() == Some(resolved.speaker.number)
        })
        .ok_or_else(|| Error::NotFound(format!("speaker '{wanted}' in meeting '{meeting_id}'")))
}

async fn rewrite_hints(
    conn: &mut SqliteConnection,
    meeting_id: &str,
    speaker: &Resolved,
    change: impl FnOnce(Vec<Value>) -> Vec<Value>,
) -> Result<()> {
    let current: Option<String> = sqlx::query_scalar(
        "SELECT speaker_hints_json FROM transcripts
         WHERE id = ? AND session_id = ? AND deleted_at IS NULL",
    )
    .bind(&speaker.transcript_id)
    .bind(meeting_id)
    .fetch_optional(&mut *conn)
    .await
    .map_err(database("load the transcript"))?;
    let current = current.ok_or_else(|| {
        Error::Conflict("the transcript changed; list the speakers again".to_string())
    })?;
    let hints = serde_json::from_str::<Vec<Value>>(&current).unwrap_or_default();
    let next =
        serde_json::to_string(&change(hints)).map_err(|error| Error::Invalid(error.to_string()))?;
    let now = now(conn).await?;
    sqlx::query("UPDATE transcripts SET speaker_hints_json = ?, updated_at = ? WHERE id = ?")
        .bind(next)
        .bind(now)
        .bind(&speaker.transcript_id)
        .execute(&mut *conn)
        .await
        .map_err(database("save the speaker"))?;
    Ok(())
}

/// The scope a new assignment covers: the provider's speaker on its channel
/// when there is one, as the desktop's "everywhere" choice, otherwise the
/// speaker's words.
fn scope_value(speaker: &Resolved, human_id: &str) -> Value {
    match speaker.speaker_index {
        Some(index) => json!({
            "human_id": human_id,
            "scope": "speaker",
            "channel": speaker.channel,
            "speaker_index": index,
        }),
        None => json!({
            "human_id": human_id,
            "scope": "segment",
            "word_ids": speaker.word_ids,
            "extend_to_adjacent": false,
        }),
    }
}

fn assign(hints: Vec<Value>, speaker: &Resolved, kind: &str, human_id: &str) -> Vec<Value> {
    // A person's choice replaces every earlier one for these words; a guess
    // only replaces other guesses, so it never hides a choice.
    let released = if kind == USER_ASSIGNMENT {
        &[USER_ASSIGNMENT, AUTOMATIC_ASSIGNMENT][..]
    } else {
        &[AUTOMATIC_ASSIGNMENT][..]
    };
    let Some(anchor) = speaker.word_ids.first() else {
        return hints;
    };
    let mut value = scope_value(speaker, human_id);
    let id = if kind == USER_ASSIGNMENT {
        match speaker.speaker_index {
            Some(_) => format!("{anchor}:{USER_ASSIGNMENT}"),
            None => format!("{anchor}:{USER_ASSIGNMENT}:segment"),
        }
    } else {
        value["source"] = Value::String("agent".to_string());
        format!("{anchor}:{AUTOMATIC_ASSIGNMENT}:agent")
    };
    let mut next = release(hints, speaker, released);
    next.retain(|hint| hint.get("id").and_then(Value::as_str) != Some(id.as_str()));
    next.push(json!({
        "id": id,
        "word_id": anchor,
        "type": kind,
        "value": value.to_string(),
    }));
    next
}

/// Takes the speaker's words out of earlier assignments of these kinds:
/// whole-speaker ones for the same speaker go, word ones keep only their
/// other words.
fn release(hints: Vec<Value>, speaker: &Resolved, kinds: &[&str]) -> Vec<Value> {
    let words: HashSet<&str> = speaker.word_ids.iter().map(String::as_str).collect();
    hints
        .into_iter()
        .filter_map(|mut hint| {
            let kind = hint.get("type").and_then(Value::as_str).unwrap_or_default();
            if !kinds.contains(&kind) {
                return Some(hint);
            }
            let kind = kind.to_string();
            let Some(value) = parse_hint_value(hint.get("value")) else {
                return Some(hint);
            };
            match value.get("scope").and_then(Value::as_str) {
                Some("speaker") => {
                    let same_channel = value.get("channel").and_then(Value::as_i64)
                        == Some(i64::from(speaker.channel));
                    let index = value.get("speaker_index").and_then(Value::as_i64);
                    let same_speaker = match speaker.speaker_index {
                        Some(own) => index == Some(i64::from(own)),
                        None => index.is_none(),
                    };
                    (!(same_channel && same_speaker)).then_some(hint)
                }
                Some("segment") => {
                    let word_ids = value
                        .get("word_ids")
                        .and_then(Value::as_array)
                        .map(|ids| ids.iter().filter_map(Value::as_str).collect::<Vec<_>>())
                        .unwrap_or_default();
                    let remaining = word_ids
                        .iter()
                        .copied()
                        .filter(|id| !words.contains(id))
                        .collect::<Vec<_>>();
                    if remaining.len() == word_ids.len() {
                        return Some(hint);
                    }
                    let anchor = remaining.first()?.to_string();
                    let mut value = value.clone();
                    value["word_ids"] = json!(remaining);
                    hint["id"] = Value::String(format!("{anchor}:{kind}:segment"));
                    hint["word_id"] = Value::String(anchor);
                    hint["value"] = Value::String(value.to_string());
                    Some(hint)
                }
                // An older hint without a scope names the speaker of its word.
                _ => {
                    let anchored = hint
                        .get("word_id")
                        .and_then(Value::as_str)
                        .is_some_and(|id| words.contains(id));
                    (!anchored).then_some(hint)
                }
            }
        })
        .collect()
}

fn channel_name(channel: ChannelProfile) -> &'static str {
    match channel {
        ChannelProfile::DirectMic => "mic",
        ChannelProfile::RemoteParty => "call",
        ChannelProfile::MixedCapture => "mixed",
    }
}

#[derive(Default)]
struct Group {
    transcript_id: String,
    channel: Option<ChannelProfile>,
    speaker_index: Option<i32>,
    human_id: Option<String>,
    provisional: Option<(String, Option<String>)>,
    label: String,
    word_ids: Vec<String>,
    word_count: u32,
    text: String,
    first_word_ms: Option<i64>,
}

/// The meeting's speakers, most words first, grouped as the desktop's
/// speaker list groups them: by transcript, channel, the provider's speaker,
/// and the person assigned or guessed.
fn resolve(export: &MeetingExport) -> Vec<Resolved> {
    let self_human_id = export
        .speakers
        .iter()
        .find(|speaker| speaker.is_self)
        .map(|speaker| speaker.human_id.clone());
    let base_started_at = export
        .transcripts
        .iter()
        .map(|transcript| transcript.started_at_ms)
        .min()
        .unwrap_or(0);

    let mut groups: BTreeMap<String, Group> = BTreeMap::new();
    for transcript in &export.transcripts {
        let Some(input) = normalize_transcript(transcript) else {
            continue;
        };
        let offset = input.started_at.unwrap_or(transcript.started_at_ms) - base_started_at;
        for segment in render_transcript_segments(build_render_request(export, vec![input])) {
            add_segment(&mut groups, &transcript.id, offset, segment);
        }
    }

    let mut groups = groups.into_iter().collect::<Vec<_>>();
    groups.sort_by(|(_, a), (_, b)| {
        b.word_count
            .cmp(&a.word_count)
            .then(a.first_word_ms.cmp(&b.first_word_ms))
    });
    groups
        .into_iter()
        .enumerate()
        .map(|(position, (key, group))| {
            let transcript = export
                .transcripts
                .iter()
                .find(|transcript| transcript.id == group.transcript_id);
            let channel = group.channel.unwrap_or(ChannelProfile::MixedCapture);
            let confirmed = group.human_id.as_deref().is_some_and(|human_id| {
                transcript.is_some_and(|transcript| {
                    has_user_assignment(&transcript.speaker_hints, human_id, &group)
                })
            });
            let identity = group.human_id.clone().or_else(|| {
                (channel == ChannelProfile::DirectMic)
                    .then(|| group.provisional.as_ref().and_then(|(_, id)| id.clone()))
                    .flatten()
            });
            let is_self = self_human_id.is_some() && identity == self_human_id;
            let name_of = |human_id: &str| {
                export
                    .speakers
                    .iter()
                    .find(|speaker| speaker.human_id == human_id)
                    .map(|speaker| speaker.name.trim().to_string())
                    .filter(|name| !name.is_empty())
            };
            let (status, suggested_name, proposed_human_id) = match (&group.human_id, confirmed) {
                (Some(_), true) => ("confirmed", None, None),
                (Some(human_id), false) => (
                    "proposed",
                    name_of(human_id).or_else(|| Some(group.label.clone())),
                    Some(human_id.clone()),
                ),
                (None, _) => match &group.provisional {
                    Some((name, human_id)) => ("suggested", Some(name.clone()), human_id.clone()),
                    None => ("unnamed", None, None),
                },
            };
            Resolved {
                speaker: MeetingSpeaker {
                    speaker_id: speaker_id(&key),
                    number: position as u32 + 1,
                    label: group.label.clone(),
                    human_id: group.human_id.clone(),
                    is_self,
                    status: status.to_string(),
                    suggested_name,
                    channel: channel_name(channel).to_string(),
                    word_count: group.word_count,
                    sample: sample(&group.text),
                    first_word_ms: group.first_word_ms.unwrap_or(0),
                },
                transcript_id: group.transcript_id,
                channel: channel as i32,
                speaker_index: group.speaker_index,
                word_ids: group.word_ids,
                proposed_human_id,
            }
        })
        .collect()
}

fn add_segment(
    groups: &mut BTreeMap<String, Group>,
    transcript_id: &str,
    offset: i64,
    segment: RenderedTranscriptSegment,
) {
    let human_id = segment
        .key
        .speaker_human_id
        .clone()
        .filter(|id| !id.is_empty());
    // A provisional name is a guess, not an assignment, but it is what the
    // transcript shows, so it separates rows without naming them.
    let provisional = if human_id.is_some() {
        None
    } else {
        segment
            .provisional_speaker
            .as_ref()
            .map(|label| (label.name.clone(), label.human_id.clone()))
    };
    let key = json!([
        transcript_id,
        segment.key.channel as i32,
        segment.key.speaker_index,
        human_id,
        provisional
            .as_ref()
            .map(|(name, id)| id.clone().unwrap_or_else(|| name.clone())),
    ])
    .to_string();
    let group = groups.entry(key).or_insert_with(|| Group {
        transcript_id: transcript_id.to_string(),
        channel: Some(segment.key.channel),
        speaker_index: segment.key.speaker_index,
        human_id,
        provisional,
        label: segment.speaker_label.clone(),
        ..Group::default()
    });
    for word in &segment.words {
        if let Some(id) = &word.id {
            group.word_ids.push(id.clone());
        }
        group.word_count += 1;
        group.first_word_ms.get_or_insert(offset + word.start_ms);
        if group.text.chars().count() <= SAMPLE_MAX_CHARS {
            group.text.push_str(&word.text);
        }
    }
    group.text.push(' ');
}

/// Whether a person chose `human_id` for this group's words, rather than an
/// automatic or agent guess.
fn has_user_assignment(hints: &[Value], human_id: &str, group: &Group) -> bool {
    let words: HashSet<&str> = group.word_ids.iter().map(String::as_str).collect();
    hints.iter().any(|hint| {
        if hint.get("type").and_then(Value::as_str) != Some(USER_ASSIGNMENT) {
            return false;
        }
        let Some(value) = parse_hint_value(hint.get("value")) else {
            return false;
        };
        if value.get("human_id").and_then(Value::as_str) != Some(human_id) {
            return false;
        }
        match value.get("scope").and_then(Value::as_str) {
            Some("speaker") => {
                value.get("channel").and_then(Value::as_i64)
                    == group.channel.map(|channel| channel as i64)
                    && match value.get("speaker_index").and_then(Value::as_i64) {
                        Some(index) => group.speaker_index.map(i64::from) == Some(index),
                        None => true,
                    }
            }
            Some("segment") => value
                .get("word_ids")
                .and_then(Value::as_array)
                .is_some_and(|ids| {
                    ids.iter()
                        .filter_map(Value::as_str)
                        .any(|id| words.contains(id))
                }),
            _ => hint
                .get("word_id")
                .and_then(Value::as_str)
                .is_some_and(|id| words.contains(id)),
        }
    })
}

fn speaker_id(key: &str) -> String {
    let digest = Sha256::digest(key.as_bytes());
    digest[..6]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn sample(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= SAMPLE_MAX_CHARS {
        return text;
    }
    let cut: String = text.chars().take(SAMPLE_MAX_CHARS).collect();
    match cut.rfind(' ') {
        Some(space) if space > 0 => cut[..space].to_string(),
        _ => cut,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn test_db() -> anlg_db_core::Db {
        let db = anlg_db_core::Db::connect_memory_plain().await.unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        db
    }

    fn word(id: &str, text: &str, start_ms: i64, channel: i32) -> Value {
        json!({ "id": id, "text": text, "start_ms": start_ms, "end_ms": start_ms + 400, "channel": channel })
    }

    fn provider(word_id: &str, speaker_index: i32) -> Value {
        json!({
            "id": format!("{word_id}:provider_speaker_index"),
            "word_id": word_id,
            "type": "provider_speaker_index",
            "value": json!({ "channel": 1, "speaker_index": speaker_index }).to_string(),
        })
    }

    /// A call with two remote speakers: the first says three words, the
    /// second two.
    async fn seed(db: &anlg_db_core::Db) {
        sqlx::query("INSERT INTO sessions (id, title, started_at) VALUES ('meeting-1', 'Sync', '2026-12-21')")
            .execute(db.pool())
            .await
            .unwrap();
        let words = json!([
            word("w1", " Hello", 0, 1),
            word("w2", " team", 500, 1),
            word("w3", " today", 1000, 1),
            word("w4", " Thanks", 5000, 1),
            word("w5", " all", 5500, 1),
        ]);
        let hints = json!([
            provider("w1", 0),
            provider("w2", 0),
            provider("w3", 0),
            provider("w4", 1),
            provider("w5", 1),
        ]);
        sqlx::query(
            "INSERT INTO transcripts (id, session_id, started_at_ms, words_json, speaker_hints_json)
             VALUES ('t1', 'meeting-1', 1000, ?, ?)",
        )
        .bind(words.to_string())
        .bind(hints.to_string())
        .execute(db.pool())
        .await
        .unwrap();
    }

    async fn list(db: &anlg_db_core::Db) -> Vec<MeetingSpeaker> {
        list_meeting_speakers(
            db.pool(),
            ListMeetingSpeakersInput {
                meeting_id: "meeting-1".into(),
            },
        )
        .await
        .unwrap()
        .speakers
    }

    fn input(speaker: &str, name: &str) -> NameMeetingSpeakerInput {
        NameMeetingSpeakerInput {
            meeting_id: "meeting-1".into(),
            speaker: speaker.into(),
            name: Some(name.into()),
            human_id: None,
        }
    }

    fn target(speaker: &str) -> MeetingSpeakerInput {
        MeetingSpeakerInput {
            meeting_id: "meeting-1".into(),
            speaker: speaker.into(),
        }
    }

    #[tokio::test]
    async fn speakers_are_listed_proposed_confirmed_and_named() {
        let db = test_db().await;
        seed(&db).await;

        let speakers = list(&db).await;
        assert_eq!(speakers.len(), 2);
        assert_eq!(speakers[0].number, 1);
        assert_eq!(speakers[0].word_count, 3);
        assert_eq!(speakers[0].sample, "Hello team today");
        assert_eq!(speakers[0].status, "unnamed");
        assert_eq!(speakers[0].channel, "call");
        assert_eq!(speakers[1].first_word_ms, 5000);

        // An agent's guess shows as proposed until someone confirms it.
        let after = name_meeting_speaker(
            db.pool(),
            input(&speakers[0].speaker_id, "Ana Lima"),
            SpeakerNaming::Proposed,
        )
        .await
        .unwrap()
        .speakers;
        assert_eq!(after[0].status, "proposed");
        assert_eq!(after[0].suggested_name.as_deref(), Some("Ana Lima"));
        let ana = after[0].human_id.clone().unwrap();

        let after = confirm_meeting_speaker(db.pool(), target("1"))
            .await
            .unwrap()
            .speakers;
        assert_eq!(after[0].status, "confirmed");
        assert_eq!(after[0].label, "Ana Lima");
        assert_eq!(after[0].human_id.as_deref(), Some(ana.as_str()));

        // The same name reuses the contact, and both rows become one person.
        let after =
            name_meeting_speaker(db.pool(), input("2", "ana lima"), SpeakerNaming::Confirmed)
                .await
                .unwrap()
                .speakers;
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].word_count, 5);
        assert_eq!(after[0].human_id.as_deref(), Some(ana.as_str()));

        // A guess never hides a choice.
        let after = name_meeting_speaker(db.pool(), input("1", "Carla"), SpeakerNaming::Proposed)
            .await
            .unwrap()
            .speakers;
        assert_eq!(after[0].status, "confirmed");
        assert_eq!(after[0].label, "Ana Lima");
        let humans: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM humans WHERE name = 'Ana Lima'")
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(humans, 1);
    }

    #[tokio::test]
    async fn a_discarded_proposal_leaves_the_speaker_unnamed() {
        let db = test_db().await;
        seed(&db).await;

        name_meeting_speaker(db.pool(), input("2", "Bruno"), SpeakerNaming::Proposed)
            .await
            .unwrap();
        let speakers = list(&db).await;
        let bruno = speakers
            .iter()
            .find(|speaker| speaker.status == "proposed")
            .unwrap();
        assert_eq!(bruno.word_count, 2);

        let after = discard_meeting_speaker_proposal(db.pool(), target(&bruno.speaker_id))
            .await
            .unwrap()
            .speakers;
        assert!(after.iter().all(|speaker| speaker.status == "unnamed"));
        assert!(matches!(
            discard_meeting_speaker_proposal(db.pool(), target("1")).await,
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            name_meeting_speaker(db.pool(), input("9", "Nobody"), SpeakerNaming::Confirmed).await,
            Err(Error::NotFound(_))
        ));
    }
}
