use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ops::Range,
};

use anlg_db_app::SessionTranscriptRow;
use anlg_db_core::Db;
use anlg_dictation_core::is_hesitation;
use anlg_transcript::{
    ChannelProfile, RenderTranscriptHuman, RenderTranscriptInput, RenderTranscriptRequest,
    RenderedTranscriptSegment, SegmentKey, SegmentWord, SpeakerContext,
    materialize_live_transcript, normalize_legacy_batch_channels, normalize_stored_transcript,
    parse_stored_speaker_hints, render_input_from_stored, render_transcript_segments,
};
use gpui::SharedString;
use serde_json::{Value, json};

use super::{setting, transcript_edit::Part};
use crate::i18n::{fill, language, tr};

pub const HIDE_HESITATIONS: &str = "transcript_hide_fillers";
pub const SHOW_DOUBTS: &str = "transcript_show_confidence";

const LONGEST_SAMPLE: usize = 120;

/// What was said in a meeting, with times that count from its start.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Transcript {
    pub turns: Vec<Turn>,
    pub chapters: Vec<Chapter>,
    pub marks: Vec<Mark>,
    pub versions: Vec<TranscriptVersion>,
    /// The only transcript of the note, if it has one and with words. With more
    /// of them the clock of the recording is no longer the one of each.
    pub only: Option<String>,
    pub hides_hesitations: bool,
    pub shows_doubts: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Chapter {
    pub title: String,
    pub summary: String,
    pub start: i64,
}

/// The transcript of a meeting for its chapters: what each person said, and the
/// same cut at the ends of sentences, for a topic often changes inside a turn.
#[derive(Clone, Debug, Default)]
pub struct Said {
    pub turns: Vec<Line>,
    pub sentences: Vec<Line>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StoredChapters {
    /// Their boundaries were set right.
    pub refined: bool,
    pub chapters: Vec<Chapter>,
}

/// Something said, in milliseconds since the meeting began.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub start: i64,
    pub end: i64,
    pub speaker: String,
    pub text: String,
}

/// A part that the person marked, with what they said about it.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub id: String,
    pub start: i64,
    pub end: i64,
    pub text: String,
    pub comment: String,
}

/// A transcript the note had before.
#[derive(Clone, Debug, PartialEq)]
pub struct TranscriptVersion {
    pub id: String,
    pub reason: String,
    pub model: String,
    pub created_at: String,
}

/// What one person said without another one between.
#[derive(Clone, Debug, PartialEq)]
pub struct Turn {
    /// Absent for a text that came without times.
    pub speaker: Option<Speaker>,
    pub text: String,
    pub words: Vec<Spoken>,
    pub sentences: Vec<Spoken>,
    /// Where its words are stored, also the ones that are hidden. Absent for a
    /// text that came without times.
    pub part: Option<Part>,
    /// The text with the hidden words, which is the one that is corrected.
    pub whole: String,
    /// Where each of the part's words starts in that text.
    pub starts: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Speaker {
    /// As the transcript calls it: a name, "You" or "Speaker 2".
    pub label: String,
    /// What tells this voice from the others, in degrees of a color wheel.
    pub hue: f32,
    pub is_self: bool,
    /// Who it seems to be, which nobody confirmed.
    guess: Option<String>,
}

/// A part of a turn's text and when it was said, in milliseconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Spoken {
    pub id: String,
    pub range: Range<usize>,
    pub start: i64,
    pub end: i64,
    pub doubt: Option<Doubt>,
    /// Whether the time is of the word, and not made up for it.
    pub timed: bool,
}

/// How unsure the model was of a word.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Doubt {
    Some,
    Much,
}

/// Everything that one voice said in one of the note's transcripts.
#[derive(Clone, Debug, PartialEq)]
pub struct Voice {
    pub part: Part,
    pub label: String,
    pub is_self: bool,
    pub words: usize,
    pub sample: String,
    /// When the sample starts.
    pub start: Option<i64>,
}

impl Transcript {
    /// Who spoke, the ones who said the most first.
    pub fn voices(&self) -> Vec<Voice> {
        let mut voices: Vec<(Voice, Option<&str>)> = Vec::new();
        for turn in &self.turns {
            let (Some(speaker), Some(part)) = (&turn.speaker, &turn.part) else {
                continue;
            };
            let guess = speaker.guess.as_deref();
            let known = voices.iter().position(|(voice, of)| {
                voice.part.transcript == part.transcript
                    && voice.part.key == part.key
                    && *of == guess
            });
            let index = known.unwrap_or_else(|| {
                let voice = Voice {
                    part: Part {
                        words: Vec::new(),
                        ..part.clone()
                    },
                    label: speaker.label.clone(),
                    is_self: speaker.is_self,
                    words: 0,
                    sample: String::new(),
                    start: turn.words.first().map(|word| word.start),
                };
                voices.push((voice, guess));
                voices.len() - 1
            });
            let voice = &mut voices[index].0;
            voice.part.words.extend(part.words.iter().cloned());
            voice.words += part.words.len();
            if voice.sample.len() <= LONGEST_SAMPLE {
                voice.sample.push_str(&turn.whole);
                voice.sample.push(' ');
            }
        }
        let mut voices: Vec<Voice> = voices.into_iter().map(|(voice, _)| voice).collect();
        for voice in &mut voices {
            voice.sample = shortened(voice.sample.trim());
        }
        voices.sort_by_key(|voice| std::cmp::Reverse(voice.words));
        voices
    }
}

impl Speaker {
    /// The transcript calls the voices without a name in English.
    pub fn name(&self) -> SharedString {
        speaker_label(&self.label)
    }
}

pub fn speaker_label(label: &str) -> SharedString {
    if label == "You" {
        return tr("You");
    }
    match label.strip_prefix("Speaker ") {
        Some(number) if !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit()) => {
            fill(tr("Speaker {speakerNumber}"), "speakerNumber", number)
        }
        _ => label.to_owned().into(),
    }
}

fn shortened(text: &str) -> String {
    let mut chars = text.char_indices();
    let Some((end, _)) = chars.nth(LONGEST_SAMPLE) else {
        return text.to_owned();
    };
    let cut = text[..end].rfind(' ').filter(|cut| *cut > 0).unwrap_or(end);
    text[..cut].to_owned()
}

impl Turn {
    /// Its words from one that is shown to another, with the hidden ones between.
    pub fn part_of(&self, words: std::ops::RangeInclusive<usize>) -> Option<Part> {
        let part = self.part.as_ref()?;
        let place = |shown: usize| {
            let id = &self.words.get(shown)?.id;
            part.words.iter().position(|word| word == id)
        };
        let (from, to) = (place(*words.start())?, place(*words.end())?);
        Some(Part {
            words: part.words.get(from..=to)?.to_vec(),
            ..part.clone()
        })
    }

    /// Where a word that is shown starts in the whole text.
    pub fn whole_start(&self, shown: usize) -> Option<usize> {
        let id = &self.words.get(shown)?.id;
        let index = self
            .part
            .as_ref()?
            .words
            .iter()
            .position(|word| word == id)?;
        self.starts.get(index).copied()
    }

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
    let hides_hesitations = is_on(db, HIDE_HESITATIONS, true).await?;
    let shows_doubts = is_on(db, SHOW_DOUBTS, false).await?;
    let mut transcript = Transcript {
        versions: versions(db, note).await?,
        hides_hesitations,
        shows_doubts,
        ..Transcript::default()
    };
    let rows = anlg_db_app::list_session_transcripts(db.pool(), note).await?;
    if rows.is_empty() {
        return Ok(transcript);
    }
    let rendered = render(db, note, &metadata, &rows, language).await?;
    let looks = Looks {
        homes: rendered.homes,
        owner: rendered.owner,
        hesitations: hides_hesitations.then_some(rendered.languages),
        shows_doubts,
    };
    transcript.turns = rendered
        .segments
        .iter()
        .flat_map(|segment| turns(segment, &looks))
        .chain(rendered.plain)
        .collect();
    if let [row] = &*rows {
        transcript.only = (!transcript.turns.is_empty()).then(|| row.id.clone());
    }
    transcript.chapters = chapters(db, note).await?;
    transcript.marks = marks(db, note).await?;
    Ok(transcript)
}

async fn is_on(db: &Db, key: &str, default: bool) -> anyhow::Result<bool> {
    let value = setting(db, key).await?;
    Ok(value.and_then(|value| value.as_bool()).unwrap_or(default))
}

async fn chapters(db: &Db, note: &str) -> anyhow::Result<Vec<Chapter>> {
    let stored: Option<String> =
        sqlx::query_scalar("SELECT chapters_json FROM sessions WHERE id = ?")
            .bind(note)
            .fetch_optional(db.pool())
            .await?;
    let chapters = anlg_agent_access::parse_chapters(&stored.unwrap_or_default());
    Ok(chapters
        .into_iter()
        .map(|chapter| Chapter {
            title: chapter.title,
            summary: chapter.summary,
            start: chapter.start_ms as i64,
        })
        .collect())
}

/// The chapters as they are stored, with whether they were set right already.
pub async fn load_chapters(db: &Db, note: &str) -> anyhow::Result<StoredChapters> {
    let stored: Option<String> = sqlx::query_scalar(
        "SELECT chapters_json FROM sessions WHERE id = ? AND deleted_at IS NULL",
    )
    .bind(note)
    .fetch_optional(db.pool())
    .await?;
    let refined = stored
        .and_then(|json| serde_json::from_str::<Value>(&json).ok())
        .is_some_and(|stored| stored["refined"] == true);
    Ok(StoredChapters {
        refined,
        chapters: chapters(db, note).await?,
    })
}

pub async fn save_chapters(db: &Db, note: &str, stored: &StoredChapters) -> anyhow::Result<()> {
    let chapters: Vec<Value> = stored
        .chapters
        .iter()
        .map(|it| json!({ "title": it.title, "summary": it.summary, "start_ms": it.start }))
        .collect();
    let body = json!({ "refined": stored.refined, "chapters": chapters });
    sqlx::query("UPDATE sessions SET chapters_json = ? WHERE id = ? AND deleted_at IS NULL")
        .bind(body.to_string())
        .bind(note)
        .execute(db.pool())
        .await?;
    Ok(())
}

/// What was said until now, for the model that names the chapters.
pub async fn load_said(db: &Db, note: &str) -> anyhow::Result<Said> {
    let metadata: Option<String> =
        sqlx::query_scalar("SELECT metadata_json FROM sessions WHERE id = ?")
            .bind(note)
            .fetch_optional(db.pool())
            .await?;
    let rows = anlg_db_app::list_session_transcripts(db.pool(), note).await?;
    let rendered = render(db, note, &metadata.unwrap_or_default(), &rows, language()).await?;
    let mut said = Said::default();
    for segment in rendered.segments {
        if segment.words.is_empty() || segment.text.trim().is_empty() {
            continue;
        }
        let line = |start, end, text: &str| Line {
            start,
            end,
            speaker: segment.speaker_label.clone(),
            text: text.trim().to_owned(),
        };
        said.turns
            .push(line(segment.start_ms, segment.end_ms, &segment.text));
        let words = segment.words.split_inclusive(|word| ends(&word.text));
        said.sentences.extend(words.filter_map(|words| {
            let text: String = words.iter().map(|word| &*word.text).collect();
            let (first, last) = (words.first()?, words.last()?);
            (!text.trim().is_empty()).then(|| line(first.start_ms, last.end_ms, &text))
        }));
    }
    Ok(said)
}

/// Whether a sentence ends with this word.
fn ends(word: &str) -> bool {
    word.trim()
        .trim_end_matches(['"', '\'', '”', '’', ')', ']'])
        .ends_with(['.', '!', '?', '。', '！', '？'])
}

async fn marks(db: &Db, note: &str) -> anyhow::Result<Vec<Mark>> {
    let rows: Vec<(String, i64, i64, String, String)> = sqlx::query_as(
        "SELECT id, start_ms, end_ms, text, comment FROM transcript_highlights
         WHERE session_id = ? ORDER BY start_ms, created_at, id",
    )
    .bind(note)
    .fetch_all(db.pool())
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, start, end, text, comment)| Mark {
            id,
            start,
            end,
            text,
            comment,
        })
        .collect())
}

/// Marks a part of a transcript.
pub async fn add_mark(db: &Db, note: &str, mark: Mark) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO transcript_highlights (id, session_id, start_ms, end_ms, text, comment)
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(uuid::Uuid::new_v4().to_string())
    .bind(note)
    .bind(mark.start)
    .bind(mark.end.max(mark.start))
    .bind(mark.text)
    .bind(mark.comment.trim())
    .execute(db.pool())
    .await?;
    Ok(())
}

pub async fn remove_mark(db: &Db, id: &str) -> anyhow::Result<()> {
    sqlx::query("DELETE FROM transcript_highlights WHERE id = ?")
        .bind(id)
        .execute(db.pool())
        .await?;
    Ok(())
}

async fn versions(db: &Db, note: &str) -> anyhow::Result<Vec<TranscriptVersion>> {
    let rows: Vec<(String, String, String, String)> = sqlx::query_as(
        "SELECT id, reason, CASE model WHEN '' THEN provider ELSE model END, created_at
         FROM transcript_versions WHERE session_id = ? ORDER BY created_at DESC, rowid DESC",
    )
    .bind(note)
    .fetch_all(db.pool())
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, reason, model, created_at)| TranscriptVersion {
            id,
            reason,
            model,
            created_at,
        })
        .collect())
}

/// Makes an earlier transcript the one of the note. The one it takes the place
/// of becomes a version.
pub async fn restore_version(db: &Db, id: &str) -> anyhow::Result<()> {
    anlg_meeting_transcripts::restore_transcript_version(db.pool(), id)
        .await
        .map_err(anyhow::Error::msg)
}

pub async fn delete_version(db: &Db, id: &str) -> anyhow::Result<()> {
    sqlx::query("DELETE FROM transcript_versions WHERE id = ?")
        .bind(id)
        .execute(db.pool())
        .await?;
    Ok(())
}

/// Takes the transcript out of a note, which keeps it as a version.
pub async fn clear_transcript(db: &Db, note: &str) -> anyhow::Result<()> {
    anlg_meeting_transcripts::clear_session_transcript(db.pool(), note)
        .await
        .map_err(anyhow::Error::msg)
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
    homes: HashMap<String, Home>,
    owner: Option<String>,
}

/// Where a word comes from.
struct Home {
    transcript: String,
    doubt: Option<Doubt>,
    timed: bool,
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
    let mut homes = HashMap::new();
    for row in rows {
        match timed(db, row, &mut homes).await? {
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
        self_human_id: owner.clone(),
    });
    Ok(Rendered {
        segments,
        plain,
        homes,
        owner,
        languages: languages.into_iter().collect(),
    })
}

/// A stored transcript with what a meeting that ended badly left to add to it.
async fn timed(
    db: &Db,
    row: &SessionTranscriptRow,
    homes: &mut HashMap<String, Home>,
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
    homes.extend(words.iter().map(|word| {
        let metadata = metadata(word.metadata.as_ref());
        let home = Home {
            transcript: row.id.clone(),
            doubt: doubt(&metadata),
            timed: is_timed(&metadata),
        };
        (word.id.clone(), home)
    }));
    Ok(render_input_from_stored(
        Some(row.started_at_ms),
        &words,
        &hints,
    ))
}

pub(super) fn metadata(stored: Option<&Value>) -> Value {
    match stored {
        Some(Value::String(text)) => serde_json::from_str(text).unwrap_or_default(),
        Some(value) => value.clone(),
        None => Value::Null,
    }
}

/// Many providers always say 0 or 1, which tells nothing.
fn doubt(metadata: &Value) -> Option<Doubt> {
    let sure = metadata["confidence"].as_f64()?;
    match sure {
        _ if sure <= 0. || sure >= 1. => None,
        _ if sure < 0.5 => Some(Doubt::Much),
        _ if sure < 0.75 => Some(Doubt::Some),
        _ => None,
    }
}

fn is_timed(metadata: &Value) -> bool {
    let known = |source: &Value| {
        let source = source.as_str()?;
        [
            "provider_word",
            "provider_segment_interpolated",
            "synthetic_text",
        ]
        .contains(&source)
        .then(|| source != "synthetic_text")
    };
    known(&metadata["timing"]["source"])
        .or_else(|| known(&metadata["timing_source"]))
        .unwrap_or(true)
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
        whole: text.clone(),
        text,
        words: Vec::new(),
        sentences: Vec::new(),
        part: None,
        starts: Vec::new(),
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

/// How the turns of a note are shown.
struct Looks {
    homes: HashMap<String, Home>,
    owner: Option<String>,
    /// The languages whose hesitations are hidden.
    hesitations: Option<Vec<String>>,
    shows_doubts: bool,
}

/// One turn, or one for each transcript that its words are of.
fn turns(segment: &RenderedTranscriptSegment, looks: &Looks) -> Vec<Turn> {
    let home = |word: &SegmentWord| {
        let home = looks.homes.get(word.id.as_deref()?)?;
        Some(home.transcript.as_str())
    };
    segment
        .words
        .chunk_by(|one, next| home(one) == home(next))
        .map(|words| turn(segment, words, home(&words[0]), looks))
        .collect()
}

fn turn(
    segment: &RenderedTranscriptSegment,
    all: &[SegmentWord],
    transcript: Option<&str>,
    looks: &Looks,
) -> Turn {
    let hidden = looks.hesitations.as_deref();
    let mut kept: Vec<_> = all
        .iter()
        .filter(|word| !hidden.is_some_and(|tags| is_hesitation(&word.text, tags)))
        .collect();
    // A turn that is only hesitations keeps them, so that it doesn't vanish.
    if kept.is_empty() {
        kept = all.iter().collect();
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
        let id = word.id.clone().unwrap_or_default();
        let home = looks.homes.get(&id);
        let word = Spoken {
            range: start..text.len(),
            start: word.start_ms,
            end: word.end_ms,
            doubt: home
                .filter(|_| looks.shows_doubts)
                .and_then(|home| home.doubt),
            timed: home.is_none_or(|home| home.timed),
            id,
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
    let human = segment.key.speaker_human_id.as_deref();
    let guess = segment
        .provisional_speaker
        .as_ref()
        .filter(|_| human.is_none_or(str::is_empty));
    let on_microphone = segment.key.channel == ChannelProfile::DirectMic;
    let who = human.filter(|id| !id.is_empty()).or_else(|| {
        guess
            .filter(|_| on_microphone)
            .and_then(|guess| guess.human_id.as_deref())
    });
    let (mut whole, mut starts) = (String::new(), Vec::new());
    for word in all {
        let said = word.text.split_whitespace().collect::<Vec<_>>().join(" ");
        if !whole.is_empty() && !said.is_empty() {
            whole.push(' ');
        }
        starts.extend(word.id.as_ref().map(|_| whole.len()));
        whole.push_str(&said);
    }
    Turn {
        speaker: Some(Speaker {
            label: segment.speaker_label.clone(),
            hue: hue(&segment.key),
            is_self: who.is_some() && who == looks.owner.as_deref(),
            guess: guess.map(|guess| {
                let id = guess.human_id.clone();
                id.unwrap_or_else(|| guess.name.clone())
            }),
        }),
        text,
        words,
        sentences,
        part: transcript.map(|transcript| Part {
            transcript: transcript.to_owned(),
            key: segment.key.clone(),
            words: all.iter().filter_map(|word| word.id.clone()).collect(),
        }),
        whole,
        starts,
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
    fn what_was_said_is_cut_at_the_ends_of_sentences_for_the_chapters() {
        with_note(async |db, note| {
            let words = [
                word("a", "Bom", 0, 0),
                word("b", " dia.", 500, 0),
                word("c", " Vamos", 1_000, 0),
            ];
            add(db, "t1", note, "pt", 1_000_000, &words).await;
            let said = load_said(db, note).await.unwrap();
            assert_eq!(said.turns.len(), 1);
            assert_eq!((said.turns[0].start, said.turns[0].end), (0, 1_400));
            let sentences = said.sentences.iter().map(|it| (it.start, &*it.text));
            assert_eq!(
                sentences.collect::<Vec<_>>(),
                [(0, "Bom dia."), (1_000, "Vamos")]
            );

            let chapters = StoredChapters {
                refined: true,
                chapters: vec![Chapter {
                    title: "Orçamento".into(),
                    summary: "Os números.".into(),
                    start: 3_000,
                }],
            };
            save_chapters(db, note, &chapters).await.unwrap();
            assert_eq!(load_chapters(db, note).await.unwrap(), chapters);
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

    #[test]
    fn only_numbered_voices_are_translated() {
        assert_eq!(speaker_label("Speaker 2"), "Speaker 2");
        assert_eq!(speaker_label("Speaker Box"), "Speaker Box");
    }
}
