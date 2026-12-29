//! Cue text, timestamps, and the WebVTT voice tag follow Hex's subtitle
//! export (`src/control/transcript_cli.rs`, MIT, Copyright (c) 2026
//! Christopher Langton). The desktop export in
//! `apps/desktop/src/session/components/outer-header/overflow/subtitles.ts`
//! writes the same cues.

use crate::MeetingExport;
use crate::transcript_render::{Turn, transcript_turns};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SubtitleFormat {
    Srt,
    Vtt,
}

const MAX_CUE_MS: i64 = 7_000;
const MAX_LINE_CHARS: usize = 42;
const MAX_CUE_CHARS: usize = MAX_LINE_CHARS * 2;

type Word = (String, i64, i64);

struct Cue {
    speaker: Option<String>,
    text: String,
    start: i64,
    end: i64,
}

/// `HH:MM:SS,mmm` (SRT) or `HH:MM:SS.mmm` (VTT); hours grow past 99.
fn subtitle_time(ms: i64, separator: char) -> String {
    let ms = ms.max(0);
    let hours = ms / 3_600_000;
    let minutes = ms / 60_000 % 60;
    let seconds = ms / 1_000 % 60;
    let millis = ms % 1_000;
    format!("{hours:02}:{minutes:02}:{seconds:02}{separator}{millis:03}")
}

/// The text with `-->` and line breaks removed, so it can't end or break its cue.
pub fn cue_text(text: &str) -> String {
    text.replace("-->", "->")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// At most two lines, broken at the space nearest the middle.
fn wrap_lines(text: &str) -> String {
    let length = text.chars().count();
    if length <= MAX_LINE_CHARS {
        return text.to_string();
    }
    let middle = length as f64 / 2.0;
    let best = text
        .char_indices()
        .enumerate()
        .filter(|(_, (_, c))| *c == ' ')
        .min_by(|(a, _), (b, _)| {
            (*a as f64 - middle)
                .abs()
                .total_cmp(&(*b as f64 - middle).abs())
        })
        .map(|(_, (byte, _))| byte);
    match best {
        Some(byte) => format!("{}\n{}", &text[..byte], &text[byte + 1..]),
        None => text.to_string(),
    }
}

fn joined(words: &[Word]) -> String {
    cue_text(
        &words
            .iter()
            .map(|(text, _, _)| text.as_str())
            .collect::<String>(),
    )
}

fn fits(words: &[Word]) -> bool {
    match (words.first(), words.last()) {
        (Some(first), Some(last)) => {
            last.2 - first.1 <= MAX_CUE_MS && joined(words).chars().count() <= MAX_CUE_CHARS
        }
        _ => true,
    }
}

fn ends_sentence(text: &str) -> bool {
    text.trim_end_matches(['"', '\'', ')', ']'])
        .ends_with(['.', '!', '?', '…'])
}

fn pack(units: Vec<Vec<Word>>) -> Vec<Vec<Word>> {
    let mut runs = Vec::new();
    let mut current: Vec<Word> = Vec::new();
    for unit in units {
        let mut next = current.clone();
        next.extend(unit.iter().cloned());
        if !current.is_empty() && !fits(&next) {
            runs.push(std::mem::take(&mut current));
            current = unit;
        } else {
            current = next;
        }
    }
    if !current.is_empty() {
        runs.push(current);
    }
    runs
}

/// A turn that fits one cue stays whole; a longer one splits at sentence
/// ends, and a sentence that alone is too long splits between words.
fn split_turn(words: Vec<Word>) -> Vec<Vec<Word>> {
    if fits(&words) {
        return vec![words];
    }
    let mut sentences = Vec::new();
    let mut current = Vec::new();
    for word in words {
        let end = ends_sentence(word.0.trim());
        current.push(word);
        if end {
            sentences.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        sentences.push(current);
    }
    pack(
        sentences
            .into_iter()
            .flat_map(|sentence| {
                if fits(&sentence) {
                    vec![sentence]
                } else {
                    pack(sentence.into_iter().map(|word| vec![word]).collect())
                }
            })
            .collect(),
    )
}

/// What one speaker said, with every word's text, start and end. A word's text
/// carries the space before it.
pub struct SubtitleTurn {
    pub speaker: Option<String>,
    pub text: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub words: Vec<(String, i64, i64)>,
}

impl From<Turn> for SubtitleTurn {
    fn from(turn: Turn) -> Self {
        Self {
            speaker: turn.speaker,
            text: turn.text,
            start_ms: turn.start_ms,
            end_ms: turn.end_ms,
            words: turn.words,
        }
    }
}

/// The meeting's subtitles, timed from its first transcript.
pub fn render_subtitles(export: &MeetingExport, format: SubtitleFormat, speakers: bool) -> String {
    let base = export
        .transcripts
        .iter()
        .map(|transcript| transcript.started_at_ms)
        .min()
        .unwrap_or(0);
    let turns = transcript_turns(export).into_iter().map(SubtitleTurn::from);
    subtitles(turns.collect(), base, format, speakers)
}

/// One cue per speaker turn, timed from `base`. Turns longer than 7 seconds or
/// two lines split at sentence ends; each cue starts with its speaker's name
/// unless `speakers` is false.
pub fn subtitles(
    turns: Vec<SubtitleTurn>,
    base: i64,
    format: SubtitleFormat,
    speakers: bool,
) -> String {
    let cues = turns
        .into_iter()
        .flat_map(|turn| {
            let words = turn
                .words
                .into_iter()
                .filter(|(text, _, _)| !text.trim().is_empty())
                .collect::<Vec<_>>();
            if words.is_empty() {
                return vec![Cue {
                    speaker: turn.speaker,
                    text: cue_text(&turn.text),
                    start: turn.start_ms,
                    end: turn.end_ms,
                }];
            }
            split_turn(words)
                .into_iter()
                .map(|run| Cue {
                    speaker: turn.speaker.clone(),
                    text: joined(&run),
                    start: run[0].1,
                    end: run[run.len() - 1].2,
                })
                .collect()
        })
        .filter(|cue| !cue.text.is_empty());

    let mut out = String::new();
    if format == SubtitleFormat::Vtt {
        out.push_str("WEBVTT\n\n");
    }
    let separator = if format == SubtitleFormat::Srt {
        ','
    } else {
        '.'
    };
    for (index, cue) in cues.enumerate() {
        let start = cue.start - base;
        let timing = format!(
            "{} --> {}",
            subtitle_time(start, separator),
            subtitle_time((cue.end - base).max(start), separator)
        );
        let speaker = speakers
            .then(|| cue_text(cue.speaker.as_deref().unwrap_or_default()))
            .filter(|speaker| !speaker.is_empty());
        match format {
            SubtitleFormat::Srt => {
                let text = match speaker {
                    Some(speaker) => wrap_lines(&format!("{speaker}: {}", cue.text)),
                    None => wrap_lines(&cue.text),
                };
                out.push_str(&format!("{}\n{timing}\n{text}\n\n", index + 1));
            }
            SubtitleFormat::Vtt => {
                let text = escape_vtt(&wrap_lines(&cue.text));
                match speaker {
                    Some(speaker) => {
                        out.push_str(&format!("{timing}\n<v {}>{text}\n\n", escape_vtt(&speaker)))
                    }
                    None => out.push_str(&format!("{timing}\n{text}\n\n")),
                }
            }
        }
    }
    out
}

/// The text with the characters WebVTT reads as markup escaped.
pub fn escape_vtt(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subtitle_times_grow_past_99_hours() {
        assert_eq!(subtitle_time(3_723_004, ','), "01:02:03,004");
        assert_eq!(subtitle_time(360_000_000, '.'), "100:00:00.000");
    }

    #[test]
    fn long_turns_split_at_sentence_ends_within_seven_seconds() {
        let text = "We shipped the release on Monday. Then the team fixed two bugs in the importer. Next week we plan the roadmap together.";
        let words = text
            .split(' ')
            .enumerate()
            .map(|(index, word)| {
                let start = index as i64 * 700;
                let text = if index == 0 {
                    word.to_string()
                } else {
                    format!(" {word}")
                };
                (text, start, start + 700)
            })
            .collect::<Vec<_>>();

        let runs = split_turn(words);

        assert_eq!(
            runs.iter().map(|run| joined(run)).collect::<Vec<_>>(),
            [
                "We shipped the release on Monday.",
                "Then the team fixed two bugs in the importer.",
                "Next week we plan the roadmap together.",
            ]
        );
        assert!(
            runs.iter()
                .all(|run| run[run.len() - 1].2 - run[0].1 <= MAX_CUE_MS)
        );
        assert_eq!(
            wrap_lines(&joined(&runs[1])),
            "Then the team fixed two\nbugs in the importer."
        );
    }
}
