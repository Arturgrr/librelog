use anlg_agent_access::{cue_text, escape_vtt};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use serde_json::json;

use super::request::{Params, ResponseFormat};
use super::{TranscriptionApiProcessing, TranscriptionApiWord};

/// A subtitle line ends after this much speech, at a pause this long, or
/// after a sentence once it is this long.
const MAX_SEGMENT_MS: f64 = 12_000.0;
const PAUSE_MS: f64 = 1_000.0;
const SENTENCE_MS: f64 = 2_000.0;
const MAX_SEGMENT_CHARS: usize = 120;

pub(crate) struct Transcript {
    pub text: String,
    pub raw_text: String,
    pub words: Vec<TranscriptionApiWord>,
    pub language: Option<String>,
    pub model: String,
    pub duration_ms: f64,
    pub processing: TranscriptionApiProcessing,
    pub processing_outcome: Option<String>,
    pub processing_reason: Option<String>,
}

#[derive(Debug, PartialEq)]
pub(crate) struct Segment {
    pub start_ms: f64,
    pub end_ms: f64,
    pub text: String,
}

/// Word texts carry their own spacing (" hello", ","), as the models return
/// them; they are joined as given and the spacing tidied.
fn join_words<'a>(words: impl IntoIterator<Item = &'a TranscriptionApiWord>) -> String {
    words
        .into_iter()
        .map(|word| word.text.as_str())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn segments(words: &[TranscriptionApiWord]) -> Vec<Segment> {
    let mut segments = Vec::new();
    let mut start = 0;
    for index in 0..words.len() {
        let line = &words[start..=index];
        let first = &line[0];
        let word = &words[index];
        let length = word.end_ms - first.start_ms;
        let next = words.get(index + 1);
        let ends_sentence = word
            .text
            .trim_end()
            .ends_with(['.', '?', '!', '…', '。', '？', '！']);
        let pause = next.is_some_and(|next| next.start_ms - word.end_ms >= PAUSE_MS);
        let full = next.is_some_and(|next| {
            next.end_ms - first.start_ms > MAX_SEGMENT_MS
                || join_words(&words[start..=index + 1]).chars().count() > MAX_SEGMENT_CHARS
        });
        if next.is_none() || pause || full || (ends_sentence && length >= SENTENCE_MS) {
            let text = join_words(line);
            if !text.is_empty() {
                segments.push(Segment {
                    start_ms: first.start_ms,
                    end_ms: word.end_ms.max(first.start_ms),
                    text,
                });
            }
            start = index + 1;
        }
    }
    segments
}

fn seconds(ms: f64) -> f64 {
    (ms.max(0.0)).round() / 1_000.0
}

fn timestamp(ms: f64, separator: char) -> String {
    let total = ms.max(0.0).round() as u64;
    let (hours, rest) = (total / 3_600_000, total % 3_600_000);
    let (minutes, rest) = (rest / 60_000, rest % 60_000);
    let (secs, millis) = (rest / 1_000, rest % 1_000);
    format!("{hours:02}:{minutes:02}:{secs:02}{separator}{millis:03}")
}

pub(crate) fn srt(segments: &[Segment]) -> String {
    segments
        .iter()
        .enumerate()
        .map(|(index, segment)| {
            format!(
                "{}\n{} --> {}\n{}\n\n",
                index + 1,
                timestamp(segment.start_ms, ','),
                timestamp(segment.end_ms, ','),
                cue_text(&segment.text)
            )
        })
        .collect()
}

pub(crate) fn vtt(segments: &[Segment]) -> String {
    let mut out = String::from("WEBVTT\n\n");
    for segment in segments {
        out.push_str(&format!(
            "{} --> {}\n{}\n\n",
            timestamp(segment.start_ms, '.'),
            timestamp(segment.end_ms, '.'),
            escape_vtt(&cue_text(&segment.text))
        ));
    }
    out
}

/// What Librelog adds to the JSON formats when processing was asked for: the
/// words as heard and how processing went.
fn librelog_extension(transcript: &Transcript) -> Option<serde_json::Value> {
    (transcript.processing != TranscriptionApiProcessing::None).then(|| {
        json!({
            "processing": transcript.processing,
            "raw_text": transcript.raw_text,
            "processing_outcome": transcript.processing_outcome,
            "processing_reason": transcript.processing_reason,
            "model": transcript.model,
        })
    })
}

pub(crate) fn render(params: &Params, transcript: &Transcript) -> Response {
    let text_response = |content_type: &'static str, body: String| {
        ([(header::CONTENT_TYPE, content_type)], body).into_response()
    };
    match params.format {
        ResponseFormat::Text => text_response("text/plain; charset=utf-8", transcript.text.clone()),
        ResponseFormat::Srt => text_response(
            "application/x-subrip; charset=utf-8",
            srt(&segments(&transcript.words)),
        ),
        ResponseFormat::Vtt => {
            text_response("text/vtt; charset=utf-8", vtt(&segments(&transcript.words)))
        }
        ResponseFormat::Json => {
            let mut body = json!({ "text": transcript.text });
            if let Some(extension) = librelog_extension(transcript) {
                body["librelog"] = extension;
            }
            axum::Json(body).into_response()
        }
        ResponseFormat::VerboseJson => {
            let mut body = json!({
                "task": "transcribe",
                "language": transcript.language.clone().unwrap_or_default(),
                "duration": seconds(transcript.duration_ms),
                "text": transcript.text,
            });
            if params.segments {
                body["segments"] = segments(&transcript.words)
                    .iter()
                    .enumerate()
                    .map(|(id, segment)| {
                        json!({
                            "id": id,
                            "seek": 0,
                            "start": seconds(segment.start_ms),
                            "end": seconds(segment.end_ms),
                            "text": segment.text,
                            "tokens": [],
                            "temperature": 0.0,
                            "avg_logprob": 0.0,
                            "compression_ratio": 0.0,
                            "no_speech_prob": 0.0,
                        })
                    })
                    .collect();
            }
            if params.words {
                body["words"] = transcript
                    .words
                    .iter()
                    .filter(|word| !word.text.trim().is_empty())
                    .map(|word| {
                        json!({
                            "word": word.text.trim(),
                            "start": seconds(word.start_ms),
                            "end": seconds(word.end_ms),
                        })
                    })
                    .collect();
            }
            if let Some(extension) = librelog_extension(transcript) {
                body["librelog"] = extension;
            }
            axum::Json(body).into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str, start_ms: f64, end_ms: f64) -> TranscriptionApiWord {
        TranscriptionApiWord {
            text: text.into(),
            start_ms,
            end_ms,
        }
    }

    #[test]
    fn subtitles_break_at_pauses_and_long_sentences_with_their_own_timestamps() {
        let words = [
            word(" Hello", 0.0, 400.0),
            word(" there.", 450.0, 2_100.0),
            word(" How", 2_200.0, 2_500.0),
            word(" are", 2_550.0, 2_800.0),
            word(" you", 4_000.0, 4_300.0),
            word("?", 4_300.0, 4_350.0),
        ];
        let lines = segments(&words);
        assert_eq!(
            lines
                .iter()
                .map(|line| line.text.as_str())
                .collect::<Vec<_>>(),
            ["Hello there.", "How are", "you?"]
        );
        assert_eq!(
            srt(&lines[..1]),
            "1\n00:00:00,000 --> 00:00:02,100\nHello there.\n\n"
        );
        assert!(
            vtt(&lines).starts_with("WEBVTT\n\n00:00:00.000 --> 00:00:02.100\nHello there.\n\n")
        );
        assert_eq!(timestamp(3_723_004.0, ','), "01:02:03,004");
    }

    #[test]
    fn cue_text_cannot_end_its_cue_or_read_as_vtt_markup() {
        let lines = segments(&[
            word(" <b>Tom", 0.0, 400.0),
            word(" &", 400.0, 500.0),
            word(" Jerry-->", 500.0, 900.0),
        ]);
        assert_eq!(
            srt(&lines),
            "1\n00:00:00,000 --> 00:00:00,900\n<b>Tom & Jerry->\n\n"
        );
        assert_eq!(
            vtt(&lines),
            "WEBVTT\n\n00:00:00.000 --> 00:00:00.900\n&lt;b&gt;Tom &amp; Jerry-&gt;\n\n"
        );
    }
}
