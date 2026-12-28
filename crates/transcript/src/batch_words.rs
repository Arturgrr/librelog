//! The words of a batch transcription as a transcript keeps them: spaced as the transcript has
//! them, in whole milliseconds, each saying where its timing comes from.

use owhisper_interface::{batch, stream};
use serde_json::Value;

const SHARED_MIC_CHANNEL: i32 = 2;
const SYNTHETIC_WORD_SECONDS: f64 = 0.4;
const MIN_WORD_SECONDS: f64 = 0.05;

/// Where the timing of a word comes from.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type,
)]
#[serde(rename_all = "snake_case")]
pub enum WordTimingSource {
    ProviderWord,
    /// Spread over the segment it was said in.
    ProviderSegmentInterpolated,
    /// Made up: the provider gave only text.
    SyntheticText,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct BatchWordTiming {
    pub source: WordTimingSource,
    /// Where the piece of audio a made-up timing belongs to starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chunk_start_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct BatchWordMetadata {
    pub timing: BatchWordTiming,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<f64>,
    /// Said into the microphone of an in-person meeting, so a save keeps it on the shared
    /// channel instead of giving it back to the owner's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_mic: Option<bool>,
    /// The language the model heard, where it says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct BatchTranscriptWord {
    pub text: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub channel: i32,
    /// The provider's number for who said it, within its channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker_index: Option<i32>,
    pub metadata: BatchWordMetadata,
}

/// The words of one stretch of a transcription still under way.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct BatchTranscriptSegment {
    pub channel: i32,
    /// These are all the words of the channel, not only of their stretch of it.
    pub whole_channel: bool,
    pub words: Vec<BatchTranscriptWord>,
}

/// A word before its text is spaced.
struct Entry {
    text: String,
    start: f64,
    end: f64,
    channel: i32,
    speaker: Option<i32>,
    confidence: Option<f64>,
    timing: BatchWordTiming,
}

/// Every word of a finished transcription, one channel after the other.
pub fn batch_response_words(response: &batch::Response) -> Vec<BatchTranscriptWord> {
    let metadata = &response.metadata;
    let shared_mic = metadata["shared_mic"] == Value::Bool(true)
        || metadata["diarization"]["shared_mic"] == Value::Bool(true);
    let duration = metadata["duration"].as_f64().filter(|value| *value > 0.0);
    let mut all = Vec::new();

    for (index, channel) in response.results.channels.iter().enumerate() {
        let Some(alternative) = channel.alternatives.first() else {
            continue;
        };
        let channel_source = timing_source(&metadata["timing_sources_by_channel"][index]);
        let source = channel_source.unwrap_or_else(|| {
            if alternative.words.is_empty() {
                WordTimingSource::SyntheticText
            } else {
                response_timing_source(metadata).unwrap_or(WordTimingSource::ProviderWord)
            }
        });
        let channel = i32::try_from(index).unwrap_or(i32::MAX);
        let mut entries: Vec<Entry> = if alternative.words.is_empty() {
            spread_words(&alternative.transcript, channel, 0.0, duration, source)
        } else {
            alternative
                .words
                .iter()
                .map(|word| Entry {
                    text: word
                        .punctuated_word
                        .as_ref()
                        .unwrap_or(&word.word)
                        .to_owned(),
                    start: word.start,
                    end: word.end,
                    channel: word.channel,
                    speaker: word.speaker.and_then(|speaker| i32::try_from(speaker).ok()),
                    confidence: None,
                    timing: timing(source),
                })
                .collect()
        };
        // Soniqo says per channel where its timing comes from, and leaves the speaker out of the
        // words it could not align. Other providers' segment times stay useful without one.
        if channel_source == Some(WordTimingSource::ProviderSegmentInterpolated) {
            for entry in entries.iter_mut().filter(|entry| entry.speaker.is_none()) {
                entry.timing = timing(WordTimingSource::SyntheticText);
            }
        }
        attach_chunk_starts(&mut entries, &metadata["synthetic_chunks"], channel);

        let mut words = into_words(entries, &alternative.transcript);
        if shared_mic {
            for word in words
                .iter_mut()
                .filter(|word| word.channel == SHARED_MIC_CHANNEL)
            {
                word.metadata.shared_mic = Some(true);
            }
        }
        all.append(&mut words);
    }
    all
}

/// What one update of a transcription under way adds; nothing when it holds no words.
pub fn batch_segment(response: &stream::StreamResponse) -> Option<BatchTranscriptSegment> {
    let stream::StreamResponse::TranscriptResponse {
        start,
        duration,
        from_finalize,
        channel,
        channel_index,
        ..
    } = response
    else {
        return None;
    };
    let channel_index = *channel_index.first()?;
    let alternative = channel.alternatives.first()?;
    let entries = if alternative.words.is_empty() {
        spread_words(
            &alternative.transcript,
            channel_index,
            *start,
            Some(*duration),
            WordTimingSource::ProviderSegmentInterpolated,
        )
    } else {
        alternative
            .words
            .iter()
            .map(|word| Entry {
                text: word
                    .punctuated_word
                    .as_ref()
                    .unwrap_or(&word.word)
                    .to_owned(),
                start: word.start,
                end: word.end,
                channel: channel_index,
                speaker: word.speaker,
                confidence: known_confidence(word.confidence),
                timing: timing(WordTimingSource::ProviderWord),
            })
            .collect()
    };
    let mut words = into_words(entries, &alternative.transcript);
    if words.is_empty() {
        return None;
    }
    // Dictation offers to switch to it.
    let language = alternative.languages.first().or_else(|| {
        alternative
            .words
            .iter()
            .find_map(|word| word.language.as_ref().filter(|language| !language.is_empty()))
    });
    if let Some(language) = language.filter(|language| !language.is_empty()) {
        for word in &mut words {
            word.metadata.language = Some(language.clone());
        }
    }
    Some(BatchTranscriptSegment {
        channel: channel_index,
        whole_channel: *from_finalize,
        words,
    })
}

fn timing(source: WordTimingSource) -> BatchWordTiming {
    BatchWordTiming {
        source,
        chunk_start_ms: None,
    }
}

fn timing_source(value: &Value) -> Option<WordTimingSource> {
    serde_json::from_value(value.clone()).ok()
}

fn response_timing_source(metadata: &Value) -> Option<WordTimingSource> {
    let timing = &metadata["timing"];
    if timing.is_object() {
        timing_source(&timing["source"])
    } else {
        timing_source(&metadata["timing_source"])
    }
}

/// Text without word times, given even ones over the time it was said in.
fn spread_words(
    transcript: &str,
    channel: i32,
    start: f64,
    duration: Option<f64>,
    source: WordTimingSource,
) -> Vec<Entry> {
    let tokens: Vec<&str> = transcript
        .split(is_space)
        .filter(|token| !token.is_empty())
        .collect();
    let count = tokens.len() as f64;
    let duration = if source == WordTimingSource::SyntheticText {
        count * SYNTHETIC_WORD_SECONDS
    } else {
        duration
            .filter(|duration| duration.is_finite() && *duration != 0.0)
            .unwrap_or(count * SYNTHETIC_WORD_SECONDS)
            .max(count * MIN_WORD_SECONDS)
    };
    tokens
        .into_iter()
        .enumerate()
        .map(|(index, token)| Entry {
            text: token.to_owned(),
            start: start + (index as f64 / count) * duration,
            end: start + ((index + 1) as f64 / count) * duration,
            channel,
            speaker: None,
            confidence: None,
            timing: timing(source),
        })
        .collect()
}

/// Tells the words with a made-up time which piece of audio they come from.
fn attach_chunk_starts(entries: &mut [Entry], chunks: &Value, channel: i32) {
    let chunks: Vec<(f64, f64)> = chunks
        .as_array()
        .into_iter()
        .flatten()
        .filter(|chunk| chunk["channel"].as_f64() == Some(f64::from(channel)))
        .filter_map(|chunk| Some((chunk["start_seconds"].as_f64()?, chunk["end_seconds"].as_f64()?)))
        .filter(|(start, end)| end > start)
        .collect();
    let mut ordered = chunks.clone();
    ordered.sort_by(|left, right| left.0.total_cmp(&right.0));
    let overlapping = ordered.windows(2).any(|pair| pair[1].0 < pair[0].1);
    for entry in entries
        .iter_mut()
        .filter(|entry| entry.timing.source == WordTimingSource::SyntheticText)
    {
        let holds = |chunk: &&(f64, f64)| entry.start >= chunk.0 && entry.start < chunk.1;
        let chunk = if overlapping {
            chunks.iter().find(holds)
        } else {
            let after = ordered.partition_point(|chunk| chunk.0 <= entry.start);
            after
                .checked_sub(1)
                .and_then(|index| ordered.get(index))
                .filter(holds)
        };
        if let Some((start, _)) = chunk {
            entry.timing.chunk_start_ms = Some(millis(*start));
        }
    }
}

fn into_words(entries: Vec<Entry>, transcript: &str) -> Vec<BatchTranscriptWord> {
    let mut position = 0;
    entries
        .into_iter()
        .enumerate()
        .map(|(index, entry)| {
            let trimmed = entry.text.trim_matches(is_space);
            let found = (!trimmed.is_empty())
                .then(|| transcript[position..].find(trimmed))
                .flatten();
            let text = match found {
                Some(offset) => {
                    let before = position;
                    position += offset + trimmed.len();
                    let space = if index == 0 {
                        " "
                    } else {
                        &transcript[before..before + offset]
                    };
                    format!("{space}{trimmed}")
                }
                None => entry.text,
            };
            BatchTranscriptWord {
                text,
                start_ms: millis(entry.start),
                end_ms: millis(entry.end),
                channel: entry.channel,
                speaker_index: entry.speaker,
                metadata: BatchWordMetadata {
                    timing: entry.timing,
                    confidence: entry.confidence,
                    shared_mic: None,
                    language: None,
                },
            }
        })
        .collect()
}

/// Many providers send a placeholder (always 1, or always 0), so only what lies between them
/// tells words apart.
fn known_confidence(confidence: f64) -> Option<f64> {
    (confidence > 0.0 && confidence < 1.0).then(|| (confidence * 100.0).round() / 100.0)
}

/// Halves round up, also below zero.
fn millis(seconds: f64) -> i64 {
    let millis = seconds * 1000.0;
    let rounded = if millis.fract().abs() == 0.5 {
        millis.ceil()
    } else {
        millis.round()
    };
    rounded as i64
}

/// White space as JavaScript has it, whose rules the stored transcripts were written with.
fn is_space(character: char) -> bool {
    character == '\u{feff}' || (character.is_whitespace() && character != '\u{85}')
}

#[cfg(test)]
mod tests;
