use std::{
    collections::{BTreeMap, HashSet},
    ops::Range,
};

use anlg_db_app::SessionTranscriptRow;
use anlg_db_core::Db;
use anlg_dictation_core::is_hesitation;
use anlg_transcript::{
    ChannelProfile, RenderTranscriptHuman, RenderTranscriptInput, RenderTranscriptRequest,
    RenderedTranscriptSegment, SegmentKey, SpeakerContext, materialize_live_transcript,
    normalize_legacy_batch_channels, normalize_stored_transcript, parse_stored_speaker_hints,
    render_input_from_stored, render_transcript_segments,
};
use serde_json::Value;

use super::setting;
use crate::i18n::language;

const HIDE_HESITATIONS: &str = "transcript_hide_fillers";

/// What was said in a meeting, with times that count from its start.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Transcript {
    pub turns: Vec<Turn>,
}

/// What one person said without another one between.
#[derive(Clone, Debug, PartialEq)]
pub struct Turn {
    /// Absent for a text that came without times.
    pub speaker: Option<Speaker>,
    pub text: String,
    pub words: Vec<Spoken>,
    pub sentences: Vec<Spoken>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Speaker {
    /// As the transcript calls it: a name, "You" or "Speaker 2".
    pub label: String,
    /// What tells this voice from the others, in degrees of a color wheel.
    pub hue: f32,
}

/// A part of a turn's text and when it was said, in milliseconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Spoken {
    pub range: Range<usize>,
    pub start: i64,
    pub end: i64,
}

impl Turn {
    pub fn sentence_at(&self, time: i64) -> Option<&Spoken> {
        self.sentences
            .iter()
            .find(|sentence| (sentence.start..=sentence.end).contains(&time))
    }
}

/// The transcript of a note. A locked one has it only when it was `revealed`.
/// Hesitations of a transcript that doesn't say its language are looked for in
/// `language`.
pub async fn load_transcript(
    db: &Db,
    note: &str,
    revealed: bool,
    language: &str,
) -> anyhow::Result<Transcript> {
    let found: Option<(i64, String)> = sqlx::query_as(
        "SELECT locked, metadata_json FROM sessions WHERE id = ? AND deleted_at IS NULL",
    )
    .bind(note)
    .fetch_optional(db.pool())
    .await?;
    let Some((_, metadata)) = found.filter(|(locked, _)| *locked == 0 || revealed) else {
        return Ok(Transcript::default());
    };
    let rows = anlg_db_app::list_session_transcripts(db.pool(), note).await?;
    if rows.is_empty() {
        return Ok(Transcript::default());
    }
    let hide_hesitations = setting(db, HIDE_HESITATIONS)
        .await?
        .and_then(|value| value.as_bool())
        .unwrap_or(true);
    let rendered = render(db, note, &metadata, &rows, language).await?;
    let hidden = hide_hesitations.then_some(rendered.languages.as_slice());
    Ok(Transcript {
        turns: rendered
            .segments
            .iter()
            .map(|segment| turn(segment, hidden))
            .chain(rendered.plain)
            .collect(),
    })
}

/// The notes with a transcript changed since `since` where the person said who
/// speaks, and nobody is left without a name.
pub async fn just_named(db: &Db, since: &str) -> anyhow::Result<Vec<String>> {
    let notes: Vec<(String, String)> = sqlx::query_as(
        "SELECT DISTINCT sessions.id, sessions.metadata_json
         FROM transcripts JOIN sessions ON sessions.id = transcripts.session_id
         WHERE transcripts.deleted_at IS NULL AND sessions.deleted_at IS NULL
           AND transcripts.updated_at >= ?
           AND transcripts.speaker_hints_json LIKE '%user_speaker_assignment%'",
    )
    .bind(since)
    .fetch_all(db.pool())
    .await?;
    let mut named = Vec::new();
    for (note, metadata) in notes {
        let rows = anlg_db_app::list_session_transcripts(db.pool(), &note).await?;
        let mut owner = rows.iter().map(|row| row.owner_user_id.as_str());
        let owner = owner.find(|id| !id.trim().is_empty());
        let rendered = render(db, &note, &metadata, &rows, language()).await?;
        let has_name = |segment: &RenderedTranscriptSegment| {
            let guess = segment.provisional_speaker.as_ref();
            segment.key.speaker_human_id.is_some()
                || segment.key.channel == ChannelProfile::DirectMic
                    && guess.is_some_and(|it| owner.is_some() && it.human_id.as_deref() == owner)
        };
        if !rendered.segments.is_empty() && rendered.segments.iter().all(has_name) {
            named.push(note);
        }
    }
    Ok(named)
}

/// The transcripts of a note put together.
pub(super) struct Rendered {
    pub segments: Vec<RenderedTranscriptSegment>,
    /// The ones that came without times.
    pub plain: Vec<Turn>,
    languages: Vec<String>,
}

pub(super) async fn render(
    db: &Db,
    note: &str,
    metadata: &str,
    rows: &[SessionTranscriptRow],
    language: &str,
) -> anyhow::Result<Rendered> {
    let owner = rows
        .iter()
        .map(|row| row.owner_user_id.clone())
        .find(|owner| !owner.trim().is_empty());

    let mut inputs = Vec::new();
    let mut plain = Vec::new();
    let mut languages = HashSet::new();
    for row in rows {
        match timed(db, row).await? {
            Some(input) => {
                languages.insert(match row.language.trim() {
                    "" => language.to_owned(),
                    language => language.to_owned(),
                });
                inputs.push(input);
            }
            None => plain.extend(untimed(&row.words_json)),
        }
    }
    // Leftovers without a start would push everything else away from the audio.
    let first = inputs
        .iter()
        .filter_map(|input| input.started_at)
        .filter(|start| *start > 0)
        .min();
    for input in &mut inputs {
        input.started_at = input.started_at.filter(|start| *start > 0).or(first);
    }

    let participants: Vec<String> = anlg_db_app::list_session_participants(db.pool(), note)
        .await?
        .into_iter()
        .map(|person| person.human_id)
        .filter(|id| !id.is_empty() && Some(id) != owner.as_ref())
        .collect();
    let segments = render_transcript_segments(RenderTranscriptRequest {
        speaker_context: speaker_context(metadata),
        preview: None,
        humans: names(db, &inputs, &participants).await?,
        transcripts: inputs,
        participant_human_ids: participants,
        self_human_id: owner,
    });
    Ok(Rendered {
        segments,
        plain,
        languages: languages.into_iter().collect(),
    })
}

/// A stored transcript with what a meeting that ended badly left to add to it.
async fn timed(
    db: &Db,
    row: &SessionTranscriptRow,
) -> anyhow::Result<Option<RenderTranscriptInput>> {
    let stored: Vec<Value> = serde_json::from_str(&row.words_json).unwrap_or_default();
    let count = stored.len();
    let (words, hints) = normalize_stored_transcript(
        &row.id,
        stored,
        parse_stored_speaker_hints(&row.speaker_hints_json),
    );
    let complete = words.len() == count
        && words
            .iter()
            .all(|word| word.text.is_some() && word.start_ms.is_some() && word.end_ms.is_some());
    if !complete {
        return Ok(None);
    }
    let pending: Vec<String> = sqlx::query_scalar(
        "SELECT delta_json FROM transcript_live_deltas WHERE transcript_id = ? ORDER BY sequence",
    )
    .bind(&row.id)
    .fetch_all(db.pool())
    .await?;
    let pending: Vec<_> = pending
        .iter()
        .filter_map(|delta| serde_json::from_str(delta).ok())
        .collect();
    let (mut words, mut hints) = materialize_live_transcript(words, hints, &pending);
    normalize_legacy_batch_channels(&row.source, &row.provider, &mut words, &mut hints);
    Ok(render_input_from_stored(
        Some(row.started_at_ms),
        &words,
        &hints,
    ))
}

fn untimed(words: &str) -> Option<Turn> {
    let words: Vec<Value> = serde_json::from_str(words).ok()?;
    let text = words
        .iter()
        .filter_map(|word| word.get("text")?.as_str())
        .map(str::trim)
        .collect::<Vec<_>>()
        .join(" ");
    (!text.trim().is_empty()).then(|| Turn {
        speaker: None,
        text,
        words: Vec::new(),
        sentences: Vec::new(),
    })
}

fn speaker_context(metadata: &str) -> Option<SpeakerContext> {
    let metadata: Value = serde_json::from_str(metadata).ok()?;
    let context = metadata.get("speaker_context")?;
    let intervals: Vec<_> = context
        .get("intervals")?
        .as_array()?
        .iter()
        .filter_map(|interval| {
            serde_json::from_value::<anlg_transcript::SpeakerContextInterval>(interval.clone()).ok()
        })
        .filter(|interval| interval.start_ms < interval.end_ms)
        .collect();
    (!intervals.is_empty()).then(|| SpeakerContext {
        intervals,
        call_speakers: context
            .get("call_speakers")
            .and_then(|seen| serde_json::from_value(seen.clone()).ok())
            .unwrap_or_default(),
    })
}

async fn names(
    db: &Db,
    transcripts: &[RenderTranscriptInput],
    participants: &[String],
) -> anyhow::Result<Vec<RenderTranscriptHuman>> {
    let assigned = transcripts
        .iter()
        .flat_map(|transcript| &transcript.assignments)
        .map(|assignment| &assignment.human_id);
    let ids: HashSet<&String> = participants.iter().chain(assigned).collect();
    let ids = serde_json::to_string(&ids)?;
    let people: BTreeMap<String, String> = sqlx::query_as(
        "SELECT id, name FROM humans
         WHERE id IN (SELECT value FROM json_each(?)) AND name <> '' AND id <> owner_user_id",
    )
    .bind(ids)
    .fetch_all(db.pool())
    .await?
    .into_iter()
    .collect();
    Ok(people
        .into_iter()
        .map(|(human_id, name)| RenderTranscriptHuman { human_id, name })
        .collect())
}

fn turn(segment: &RenderedTranscriptSegment, hide_hesitations: Option<&[String]>) -> Turn {
    let mut kept: Vec<_> = segment
        .words
        .iter()
        .filter(|word| !hide_hesitations.is_some_and(|tags| is_hesitation(&word.text, tags)))
        .collect();
    // A turn that is only hesitations keeps them, so that it doesn't vanish.
    if kept.is_empty() {
        kept = segment.words.iter().collect();
    }
    let mut text = String::new();
    let mut words = Vec::new();
    let mut sentences: Vec<Spoken> = Vec::new();
    let mut ended = true;
    for word in kept {
        let said = word.text.trim();
        if said.is_empty() {
            continue;
        }
        if !text.is_empty() {
            text.push(' ');
        }
        let start = text.len();
        text.push_str(said);
        let word = Spoken {
            range: start..text.len(),
            start: word.start_ms,
            end: word.end_ms,
        };
        match sentences.last_mut() {
            Some(sentence) if !ended => {
                sentence.range.end = word.range.end;
                sentence.end = word.end;
            }
            _ => sentences.push(word.clone()),
        }
        ended = said.ends_with(['.', '?', '!']);
        words.push(word);
    }
    Turn {
        speaker: Some(Speaker {
            label: segment.speaker_label.clone(),
            hue: hue(&segment.key),
        }),
        text,
        words,
        sentences,
    }
}

/// The same color for a voice as in the current app.
fn hue(key: &SegmentKey) -> f32 {
    let index = match &key.speaker_human_id {
        Some(id) => id.encode_utf16().fold(0_u32, |hash, unit| {
            hash.wrapping_mul(31).wrapping_add(unit.into())
        }),
        None => key.speaker_index.unwrap_or(0).max(0) as u32,
    };
    let opposite = key.speaker_human_id.is_none() && key.channel == ChannelProfile::RemoteParty;
    // Golden-angle steps keep the voices of a meeting far apart.
    let hue = 10. + f64::from(index) * 137.508 + if opposite { 180. } else { 0. };
    (hue % 360.) as f32
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::store::{Store, create_note, set_note_locked, set_setting};

    const OWNER: &str = "me";

    fn word(id: &str, text: &str, start: i64, channel: i32) -> Value {
        json!({ "id": id, "text": text, "start_ms": start, "end_ms": start + 400, "channel": channel })
    }

    async fn add(db: &Db, id: &str, note: &str, language: &str, start: i64, words: &[Value]) {
        sqlx::query(
            "INSERT INTO transcripts
               (id, owner_user_id, session_id, language, started_at_ms, words_json)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(id)
        .bind(OWNER)
        .bind(note)
        .bind(language)
        .bind(start)
        .bind(json!(words).to_string())
        .execute(db.pool())
        .await
        .unwrap();
    }

    fn read(transcript: &Transcript) -> Vec<(Option<&str>, &str)> {
        transcript
            .turns
            .iter()
            .map(|turn| {
                let speaker = turn.speaker.as_ref();
                (speaker.map(|one| one.label.as_str()), turn.text.as_str())
            })
            .collect()
    }

    fn with_note(test: impl AsyncFnOnce(&Db, &str)) {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        store.block_on(|db| async move {
            let note = create_note(&db, "").await.unwrap();
            test(&db, &note).await;
        });
    }

    #[test]
    fn two_recordings_of_a_meeting_are_one_transcript() {
        with_note(async |db, note| {
            let first = [
                word("a", "Bom dia.", 0, 0),
                word("b", "Vamos", 500, 0),
                word("c", "lá.", 1_000, 0),
            ];
            add(db, "t1", note, "pt", 1_000_000, &first).await;
            add(db, "t2", note, "pt", 1_060_000, &[word("d", "Oi!", 0, 1)]).await;
            let transcript = load_transcript(db, note, false, "pt").await.unwrap();
            assert_eq!(transcript.turns.len(), 2);
            let (me, other) = (&transcript.turns[0], &transcript.turns[1]);
            assert_eq!(me.text, "Bom dia. Vamos lá.");
            assert_eq!(me.sentences.len(), 2);
            assert_eq!(&me.text[me.sentences[1].range.clone()], "Vamos lá.");
            assert_eq!(me.sentence_at(1_200), Some(&me.sentences[1]));
            assert_eq!(me.sentence_at(5_000), None);
            assert_eq!(&me.text[me.words[2].range.clone()], "lá.");
            assert_eq!(other.words[0].start, 60_000);
            assert_ne!(
                me.speaker.as_ref().unwrap().hue,
                other.speaker.as_ref().unwrap().hue
            );
        });
    }

    #[test]
    fn hesitations_hide_by_the_language_and_ordinary_words_stay() {
        with_note(async |db, note| {
            let words = [
                word("a", "Hã,", 0, 0),
                word("b", "um", 500, 0),
                word("c", "dia", 1_000, 0),
                word("d", "em", 1_500, 0),
                word("e", "casa.", 2_000, 0),
            ];
            // It doesn't say its language, as those of a live meeting.
            add(db, "t1", note, "", 1_000, &words).await;
            let shown = async || load_transcript(db, note, false, "pt").await.unwrap();
            assert_eq!(shown().await.turns[0].text, "um dia em casa.");
            set_setting(db, HIDE_HESITATIONS, json!(false))
                .await
                .unwrap();
            assert_eq!(shown().await.turns[0].text, "Hã, um dia em casa.");
        });
    }

    #[test]
    fn what_a_broken_meeting_left_pending_is_there() {
        with_note(async |db, note| {
            add(db, "t1", note, "pt", 1_000, &[word("a", "Oi.", 0, 0)]).await;
            sqlx::query("INSERT INTO transcript_live_state (transcript_id) VALUES ('t1')")
                .execute(db.pool())
                .await
                .unwrap();
            let delta = json!({ "new_words": [{
                "id": "b", "text": "Tchau.", "start_ms": 600, "end_ms": 900,
                "channel": 0, "state": "final"
            }], "replaced_ids": [] });
            sqlx::query(
                "INSERT INTO transcript_live_deltas (id, transcript_id, sequence, delta_json)
                 VALUES ('d1', 't1', 0, ?)",
            )
            .bind(delta.to_string())
            .execute(db.pool())
            .await
            .unwrap();
            let transcript = load_transcript(db, note, false, "pt").await.unwrap();
            assert_eq!(transcript.turns[0].text, "Oi. Tchau.");
        });
    }

    #[test]
    fn a_text_without_times_and_a_named_voice_show_too() {
        with_note(async |db, note| {
            sqlx::query("INSERT INTO humans (id, name, owner_user_id) VALUES ('h1', 'Lia', 'me')")
                .execute(db.pool())
                .await
                .unwrap();
            add(db, "t1", note, "pt", 1_000, &[word("a", "Oi.", 0, 1)]).await;
            let hints = json!([{
                "id": "a:user_speaker_assignment", "word_id": "a",
                "type": "user_speaker_assignment", "value": { "human_id": "h1" }
            }]);
            sqlx::query("UPDATE transcripts SET speaker_hints_json = ? WHERE id = 't1'")
                .bind(hints.to_string())
                .execute(db.pool())
                .await
                .unwrap();
            add(
                db,
                "t2",
                note,
                "pt",
                2_000,
                &[json!({ "text": "Ata colada" })],
            )
            .await;
            let transcript = load_transcript(db, note, false, "pt").await.unwrap();
            assert_eq!(
                read(&transcript),
                [(Some("Lia"), "Oi."), (None, "Ata colada")]
            );
        });
    }

    #[test]
    fn a_locked_note_keeps_its_transcript_to_itself() {
        with_note(async |db, note| {
            add(db, "t1", note, "pt", 1_000, &[word("a", "Segredo.", 0, 0)]).await;
            set_note_locked(db, note, true).await.unwrap();
            let hidden = load_transcript(db, note, false, "pt").await.unwrap();
            assert_eq!(hidden, Transcript::default());
            let revealed = load_transcript(db, note, true, "pt").await.unwrap();
            assert_eq!(revealed.turns.len(), 1);
        });
    }
}
