//! Transcripts written as text: a line with who speaks and when, then what
//! they said (Otter's TXT, Word and PDF exports), or all on one line
//! (`[00:01:05] Name: text`, as Fireflies writes and reads them).

use std::sync::LazyLock;

use anlg_agent_access::ImportedTurn;
use regex::Regex;

use crate::{ImportedMeeting, speaker_index};

/// `Name  0:49`, `Name 1:02:03`.
static HEADER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?P<name>\S(?:.{0,78}\S)?)\s+(?:(?P<h>\d{1,2}):)?(?P<m>\d{1,3}):(?P<s>[0-5]\d)$")
        .expect("the pattern is valid")
});
/// `[00:01:05] Name: text`, `[00:05 - 00:08] Name: text`.
static LINE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^\[(?:(?P<h>\d{1,2}):)?(?P<m>\d{1,3}):(?P<s>[0-5]\d)(?:\s*-\s*(?:(?P<eh>\d{1,2}):)?(?P<em>\d{1,3}):(?P<es>[0-5]\d))?\]\s*(?P<name>[^:\[\]]{1,80}):\s*(?P<text>.*)$",
    )
    .expect("the pattern is valid")
});

/// Reads `text` as a transcript into `meeting`, or as its note when it isn't
/// one. What comes before the first turn becomes the note.
pub(crate) fn read(text: &str, meeting: &mut ImportedMeeting) {
    let (lines, otter) = without_footer(text);
    let mut turns: Vec<ImportedTurn> = Vec::new();
    let mut speakers = Vec::new();
    let mut labels = Vec::new();
    let mut before = Vec::new();
    for line in &lines {
        let trimmed = line.trim();
        let (captures, said) = match (LINE.captures(trimmed), HEADER.captures(trimmed)) {
            (Some(captures), _) => {
                let said = captures["text"].to_owned();
                (Some(captures), said)
            }
            (None, captures) => (captures, String::new()),
        };
        let start = captures
            .as_ref()
            .map(|captures| at(captures, "h", "m", "s").unwrap_or_default())
            // Time runs forward: "Call me at 0:30" in a later turn is speech.
            .filter(|start| turns.last().is_none_or(|last| last.start_ms <= *start));
        match (captures, start) {
            (Some(captures), Some(start_ms)) => turns.push(ImportedTurn {
                speaker: Some(speaker_index(
                    &mut speakers,
                    &mut labels,
                    captures["name"].trim(),
                    false,
                )),
                start_ms,
                end_ms: at(&captures, "eh", "em", "es"),
                text: said,
            }),
            _ => match turns.last_mut() {
                Some(turn) => {
                    turn.text.push(' ');
                    turn.text.push_str(trimmed);
                }
                None => before.push(*line),
            },
        }
    }
    let said = turns
        .iter()
        .filter(|turn| !turn.text.trim().is_empty())
        .count();
    // One line that ends in a time is no transcript, unless Otter signed it.
    if said >= 2 || (said == 1 && otter) {
        turns.retain(|turn| !turn.text.trim().is_empty());
        for turn in &mut turns {
            turn.text = turn.text.split_whitespace().collect::<Vec<_>>().join(" ");
        }
        meeting.turns = turns;
        meeting.speakers = speakers;
        meeting.note = to_markdown(&before.join("\n"));
    } else {
        meeting.note = to_markdown(&lines.join("\n"));
    }
    if otter {
        meeting.source = "otter".into();
    }
}

fn at(captures: &regex::Captures, h: &str, m: &str, s: &str) -> Option<i64> {
    let number = |name| {
        captures
            .name(name)
            .and_then(|found| found.as_str().parse::<i64>().ok())
    };
    Some((number(h).unwrap_or(0) * 3_600 + number(m)? * 60 + number(s)?) * 1_000)
}

/// The lines without "Transcribed by https://otter.ai", and whether it was there.
fn without_footer(text: &str) -> (Vec<&str>, bool) {
    let mut lines: Vec<&str> = text.lines().collect();
    while lines.last().is_some_and(|line| line.trim().is_empty()) {
        lines.pop();
    }
    let otter = lines.last().is_some_and(|line| {
        line.trim()
            .to_lowercase()
            .trim_end_matches('/')
            .ends_with("://otter.ai")
    });
    if otter {
        lines.pop();
    }
    (lines, otter)
}

/// Plain text as Markdown that reads the same: a line stays a line, and a
/// character that means something in Markdown stays itself.
pub(crate) fn to_markdown(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(escape)
        .collect::<Vec<_>>()
        .join("\n\n")
}

pub(crate) fn escape(line: &str) -> String {
    let mut escaped = String::with_capacity(line.len());
    for character in line.chars() {
        if matches!(
            character,
            '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '#' | '|' | '~' | '&'
        ) {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    // A list or a rule only at the start of a line: "- ", "1. ", "---".
    let digits = escaped.chars().take_while(char::is_ascii_digit).count();
    if escaped.starts_with(['-', '+', '=']) {
        escaped.insert(0, '\\');
    } else if digits > 0 && escaped[digits..].starts_with(['.', ')']) {
        escaped.insert(digits, '\\');
    }
    escaped
}

/// Text in UTF-8 or UTF-16, or in the Western encoding older Windows
/// programs write.
pub(crate) fn decode(bytes: &[u8]) -> String {
    if let Some((encoding, _)) = encoding_rs::Encoding::for_bom(bytes) {
        return encoding.decode(bytes).0.into_owned();
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => encoding_rs::WINDOWS_1252.decode(bytes).0.into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn otter_text_becomes_a_transcript_with_names_and_times() {
        let mut meeting = ImportedMeeting::default();
        read(
            "Thor Galle  0:49\nOkay, that's a good point already.\n\nUnknown Speaker  1:02\nSo\n\nThor Galle  1:00:05\nCall me at 9:30\nBye.\n\nTranscribed by https://otter.ai\n",
            &mut meeting,
        );
        assert_eq!(meeting.source, "otter");
        let names: Vec<&str> = meeting.speakers.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Thor Galle", ""]);
        let turns: Vec<_> = meeting
            .turns
            .iter()
            .map(|turn| (turn.speaker.unwrap(), turn.start_ms, turn.text.as_str()))
            .collect();
        assert_eq!(
            turns,
            [
                (0, 49_000, "Okay, that's a good point already."),
                (1, 62_000, "So"),
                (0, 3_605_000, "Call me at 9:30 Bye."),
            ]
        );
        assert_eq!(meeting.note, "");
    }

    #[test]
    fn one_line_turns_and_plain_notes_are_told_apart() {
        let mut meeting = ImportedMeeting::default();
        read(
            "[00:00:05] Ana: Bom dia\n[00:01:10] João: Olá: tudo bem?",
            &mut meeting,
        );
        assert_eq!(meeting.turns[1].start_ms, 70_000);
        assert_eq!(meeting.turns[1].text, "Olá: tudo bem?");

        let mut note = ImportedMeeting::default();
        read("Agenda\n- 1st * item\nLunch at 12:30\n2. b", &mut note);
        assert!(note.turns.is_empty());
        assert_eq!(
            note.note,
            "Agenda\n\n\\- 1st \\* item\n\nLunch at 12:30\n\n2\\. b"
        );
    }

    #[test]
    fn text_from_windows_keeps_its_accents() {
        assert_eq!(decode(b"Reuni\xe3o"), "Reunião");
        assert_eq!(decode(b"\xff\xfeO\x00l\x00\xe1\x00"), "Olá");
        assert_eq!(decode("\u{feff}Olá".as_bytes()), "Olá");
    }
}
