//! The parts of a meeting's transcript its model was unsure of, with where they are in the
//! recording, so an agent can listen to them again.

use std::collections::HashMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use specta::Type;
use sqlx::SqlitePool;

use anlg_transcript::{SegmentWord, render_transcript_segments};

use crate::transcript_render::{build_render_request, normalize_transcript, parse_hint_value};
use crate::{MeetingExport, Pagination, Result, get_meeting_export, pagination};

pub const DEFAULT_DOUBTFUL_LIMIT: u32 = 5;
pub const MAX_DOUBTFUL_LIMIT: u32 = 20;
/// The longest a segment runs, and so its audio.
pub const MAX_DOUBTFUL_MS: i64 = 20_000;

// The bands the app marks words with, in `apps/desktop/src/stt/confidence.ts`.
const LOW_CONFIDENCE: f64 = 0.5;
const UNSURE_CONFIDENCE: f64 = 0.75;
/// Doubtful words with at most this many sure words between them are one segment.
const MAX_GAP_WORDS: usize = 3;
/// The words kept on each side, to make sense of the doubtful ones.
const CONTEXT_WORDS: usize = 4;
const CONTEXT_MS: i64 = 200;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct DoubtfulSegmentsInput {
    #[schemars(description = "Librelog meeting id")]
    pub meeting_id: String,
    #[schemars(description = "Number of segments to skip; defaults to 0")]
    pub offset: Option<u32>,
    #[schemars(description = "Maximum segments; defaults to 5 and is capped at 20")]
    #[schemars(range(min = 1, max = 20))]
    pub limit: Option<u32>,
}

/// How unsure the model was, as the app marks it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub enum Doubt {
    /// Below 0.5: likely wrong.
    Low,
    /// Below 0.75: worth a second look.
    Unsure,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct DoubtfulWord {
    pub text: String,
    /// The model's own confidence, between 0 and 1.
    pub confidence: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct DoubtfulSegment {
    pub speaker: String,
    /// Milliseconds into the recording.
    pub start_ms: i64,
    pub end_ms: i64,
    /// The doubtful words with a few around them.
    pub text: String,
    /// The lowest of its words.
    pub doubt: Doubt,
    pub words: Vec<DoubtfulWord>,
    /// A value the caller hid is said during it, by anyone, so its audio would tell it.
    #[serde(skip)]
    pub private: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, Type)]
#[serde(rename_all = "snake_case")]
pub struct DoubtfulSegments {
    pub meeting_id: String,
    /// Whether the transcript says how sure its model was. Many models don't, and then no
    /// segment here means nothing about the transcript.
    pub confidence_available: bool,
    pub segments: Vec<DoubtfulSegment>,
    pub pagination: Pagination,
}

pub async fn doubtful_segments(
    pool: &SqlitePool,
    input: DoubtfulSegmentsInput,
) -> Result<DoubtfulSegments> {
    doubtful_segments_hiding(pool, input, |_| {}).await
}

/// As [`doubtful_segments`], with private values taken out by `hide`. It reads each transcript
/// whole, as `{"words": [...]}`, because a value is often said over more words than a segment
/// has. It may change the words' texts, not how many there are.
pub async fn doubtful_segments_hiding(
    pool: &SqlitePool,
    input: DoubtfulSegmentsInput,
    mut hide: impl FnMut(&mut Value),
) -> Result<DoubtfulSegments> {
    let limit = input
        .limit
        .unwrap_or(DEFAULT_DOUBTFUL_LIMIT)
        .clamp(1, MAX_DOUBTFUL_LIMIT);
    let offset = input.offset.unwrap_or(0);
    let mut export = get_meeting_export(pool, input.meeting_id.clone()).await?;
    let mut hidden = Vec::new();
    for transcript in &mut export.transcripts {
        let before = std::mem::take(&mut transcript.words);
        let mut whole = json!({ "words": before });
        hide(&mut whole);
        if let Some(Value::Array(after)) = whole.get_mut("words").map(Value::take) {
            for (before, after) in before.iter().zip(&after) {
                if before.get("text") != after.get("text") {
                    let at = |key: &str| {
                        before.get(key).and_then(Value::as_f64).unwrap_or_default() as i64
                            + transcript.started_at_ms
                    };
                    hidden.push((at("start_ms"), at("end_ms")));
                }
            }
            transcript.words = after;
        }
    }
    let confidences = word_confidences(&export);
    let all = find(&export, &confidences, &hidden);
    let total = all.len();
    let segments: Vec<_> = all
        .into_iter()
        .skip(offset as usize)
        .take(limit as usize)
        .collect();
    Ok(DoubtfulSegments {
        meeting_id: input.meeting_id,
        confidence_available: !confidences.is_empty(),
        pagination: pagination(
            offset,
            limit,
            segments.len(),
            Some(total),
            offset as usize + segments.len() < total,
        ),
        segments,
    })
}

/// The confidence of each word by its id. Only values strictly between 0 and 1 count, since
/// many providers send always 0 or always 1.
fn word_confidences(export: &MeetingExport) -> HashMap<String, f64> {
    let mut confidences = HashMap::new();
    for transcript in &export.transcripts {
        for (index, word) in transcript.words.iter().enumerate() {
            let Some(confidence) = parse_hint_value(word.get("metadata"))
                .and_then(|metadata| metadata.get("confidence")?.as_f64())
                .filter(|confidence| *confidence > 0.0 && *confidence < 1.0)
            else {
                continue;
            };
            // As `normalize_stored_transcript` names words without an id.
            let id = word
                .get("id")
                .and_then(Value::as_str)
                .filter(|id| !id.is_empty())
                .map_or_else(|| format!("{}:{index}", transcript.id), str::to_string);
            confidences.insert(id, confidence);
        }
    }
    confidences
}

fn find(
    export: &MeetingExport,
    confidences: &HashMap<String, f64>,
    hidden: &[(i64, i64)],
) -> Vec<DoubtfulSegment> {
    if confidences.is_empty() {
        return Vec::new();
    }
    let transcripts: Vec<_> = export
        .transcripts
        .iter()
        .filter_map(normalize_transcript)
        .collect();
    if transcripts.is_empty() {
        return Vec::new();
    }
    let base = transcripts
        .iter()
        .filter_map(|transcript| transcript.started_at)
        .min()
        .unwrap_or(0);
    // Segments are timed from the first transcript, where the recording starts.
    let mut found = Vec::new();
    for turn in render_transcript_segments(build_render_request(export, transcripts)) {
        let doubtful: Vec<(usize, f64)> = turn
            .words
            .iter()
            .enumerate()
            .filter_map(|(index, word)| {
                let confidence = *confidences.get(word.id.as_deref()?)?;
                // The rest of a hidden value is left without text.
                (confidence < UNSURE_CONFIDENCE && !word.text.trim().is_empty())
                    .then_some((index, confidence))
            })
            .collect();
        let mut group: Vec<(usize, f64)> = Vec::new();
        for (index, confidence) in doubtful {
            if let (Some((first, _)), Some((last, _))) = (group.first(), group.last())
                && (index - last > MAX_GAP_WORDS + 1
                    || turn.words[index].end_ms - turn.words[*first].start_ms > MAX_DOUBTFUL_MS)
            {
                found.push(segment(&turn.speaker_label, &turn.words, &group));
                group.clear();
            }
            group.push((index, confidence));
        }
        if !group.is_empty() {
            found.push(segment(&turn.speaker_label, &turn.words, &group));
        }
    }
    for segment in &mut found {
        segment.private = hidden
            .iter()
            .any(|(start, end)| start - base <= segment.end_ms && end - base >= segment.start_ms);
    }
    found.sort_by_key(|segment| segment.start_ms);
    found
}

fn segment(speaker: &str, words: &[SegmentWord], doubtful: &[(usize, f64)]) -> DoubtfulSegment {
    let (first, last) = (doubtful[0].0, doubtful[doubtful.len() - 1].0);
    let fits =
        |from: usize, to: usize| words[to].end_ms - words[from].start_ms <= MAX_DOUBTFUL_MS / 2;
    let (mut from, mut to) = (first, last);
    for _ in 0..CONTEXT_WORDS {
        if from > 0 && fits(from - 1, to) {
            from -= 1;
        }
        if to + 1 < words.len() && fits(from, to + 1) {
            to += 1;
        }
    }
    let start_ms = (words[from].start_ms - CONTEXT_MS).max(0);
    let lowest = doubtful
        .iter()
        .map(|(_, confidence)| *confidence)
        .fold(1.0, f64::min);
    DoubtfulSegment {
        speaker: speaker.to_string(),
        start_ms,
        end_ms: (words[to].end_ms + CONTEXT_MS).clamp(start_ms + 1, start_ms + MAX_DOUBTFUL_MS),
        text: words[from..=to]
            .iter()
            .map(|word| word.text.as_str())
            .collect::<String>()
            .trim()
            .to_string(),
        doubt: if lowest < LOW_CONFIDENCE {
            Doubt::Low
        } else {
            Doubt::Unsure
        },
        words: doubtful
            .iter()
            .map(|(index, confidence)| DoubtfulWord {
                text: words[*index].text.trim().to_string(),
                confidence: (confidence * 100.0).round() / 100.0,
            })
            .collect(),
        private: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn pool(words: Value, second: Option<Value>) -> sqlx::SqlitePool {
        let db = anlg_db_core::Db::connect_memory_plain().await.unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        sqlx::query("INSERT INTO sessions (id, title) VALUES ('m', 'Planning')")
            .execute(db.pool())
            .await
            .unwrap();
        for (id, started, words) in [("t1", 1_000_000, Some(words)), ("t2", 1_060_000, second)] {
            let Some(words) = words else { continue };
            sqlx::query(
                "INSERT INTO transcripts (id, session_id, started_at_ms, words_json) VALUES (?, 'm', ?, ?)",
            )
            .bind(id)
            .bind(started)
            .bind(words.to_string())
            .execute(db.pool())
            .await
            .unwrap();
        }
        db.pool().clone()
    }

    fn word(index: i64, confidence: Value) -> Value {
        json!({
            "id": format!("w{index}"), "text": format!(" w{index}"), "channel": 0,
            "start_ms": 1_000 + index * 500, "end_ms": 1_400 + index * 500,
            "metadata": { "confidence": confidence },
        })
    }

    fn input(offset: u32, limit: u32) -> DoubtfulSegmentsInput {
        DoubtfulSegmentsInput {
            meeting_id: "m".into(),
            offset: Some(offset),
            limit: Some(limit),
        }
    }

    #[tokio::test]
    async fn close_doubtful_words_are_one_segment_timed_in_the_recording() {
        let words = (0..30)
            .map(|index| {
                word(
                    index,
                    match index {
                        5 => json!(0.7),
                        8 => json!(0.312),
                        25 => json!(0.6),
                        _ => json!(0.95),
                    },
                )
            })
            .collect();
        // A second take, a minute later in the recording; metadata kept as text.
        let mut later = word(0, json!(0.4));
        later["id"] = "later".into();
        later["metadata"] = json!(r#"{"confidence":0.4}"#);
        let pool = pool(words, Some(json!([later]))).await;

        let found = doubtful_segments(&pool, input(0, 20)).await.unwrap();
        assert!(found.confidence_available);
        assert_eq!(found.segments.len(), 3);
        let first = &found.segments[0];
        assert_eq!(first.text, "w1 w2 w3 w4 w5 w6 w7 w8 w9 w10 w11 w12");
        assert_eq!((first.start_ms, first.end_ms), (1_300, 7_600));
        assert_eq!(first.doubt, Doubt::Low);
        assert_eq!(first.words.len(), 2);
        assert_eq!(first.words[1].confidence, 0.31);
        assert_eq!(found.segments[1].doubt, Doubt::Unsure);
        assert_eq!(found.segments[2].start_ms, 60_800);

        let page = doubtful_segments(&pool, input(1, 1)).await.unwrap();
        assert_eq!(page.segments, found.segments[1..2]);
        assert_eq!(page.pagination.next_offset, Some(2));
    }

    #[tokio::test]
    async fn a_hidden_value_marks_what_is_said_at_the_same_time() {
        // Someone on the other channel says it over two words.
        let mut words: Vec<_> = (0..40)
            .map(|i| word(i, json!(if i % 20 == 5 { 0.3 } else { 0.9 })))
            .collect();
        for (id, start) in [("s1", 3_600), ("s2", 3_900)] {
            words.push(json!({
                "id": id, "text": " secret", "channel": 1,
                "start_ms": start, "end_ms": start + 200,
                "metadata": { "confidence": 0.2 },
            }));
        }
        let pool = pool(json!(words), None).await;
        let found = doubtful_segments_hiding(&pool, input(0, 20), |value| {
            let mut first = true;
            for word in value["words"].as_array_mut().unwrap() {
                if word["text"] == " secret" {
                    word["text"] = if first { "[X 1]" } else { "" }.into();
                    first = false;
                }
            }
        })
        .await
        .unwrap();
        assert!(!serde_json::to_string(&found).unwrap().contains("secret"));
        assert!(found.segments.len() >= 3);
        for segment in &found.segments {
            assert_eq!(segment.private, segment.start_ms < 5_000, "{segment:?}");
        }
    }

    #[tokio::test]
    async fn a_long_run_is_split_and_placeholders_are_not_confidence() {
        let run = pool((0..200).map(|i| word(i, json!(0.2))).collect(), None).await;
        let found = doubtful_segments(&run, input(0, 20)).await.unwrap();
        assert!(found.segments.len() > 1);
        assert!(
            found
                .segments
                .iter()
                .all(|s| s.end_ms > s.start_ms && s.end_ms - s.start_ms <= MAX_DOUBTFUL_MS)
        );

        let none = pool(json!([word(0, json!(0)), word(1, json!(1))]), None).await;
        let found = doubtful_segments(&none, input(0, 5)).await.unwrap();
        assert!(!found.confidence_available && found.segments.is_empty());

        sqlx::query("UPDATE sessions SET sensitive = 1")
            .execute(&run)
            .await
            .unwrap();
        assert!(doubtful_segments(&run, input(0, 5)).await.is_err());
    }
}
