//! SubRip and WebVTT: cues with times, and the speaker as WebVTT's voice tag
//! or a name before the text.

use std::collections::HashMap;
use std::sync::LazyLock;

use anlg_agent_access::ImportedTurn;
use regex::Regex;

use crate::{ImportedMeeting, speaker_index};

static TIMES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^\s*(?:(\d+):)?(\d{1,2}):(\d{2})[.,](\d{3})\s*-->\s*(?:(\d+):)?(\d{1,2}):(\d{2})[.,](\d{3})",
    )
    .expect("the pattern is valid")
});
static VOICE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^<v(?:\.[^\s>]+)?\s+([^>]+)>").expect("the pattern is valid"));
static TAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"</?[a-zA-Z][^>]*>|<[\d:.]+>").expect("the pattern is valid"));
static NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([^:]{1,60}):\s+(\S.*)$").expect("the pattern is valid"));

/// Whether there were any cues.
pub(crate) fn read(text: &str, meeting: &mut ImportedMeeting) -> bool {
    let mut cues = Vec::new();
    for block in text.replace("\r\n", "\n").split("\n\n") {
        let mut lines = block.lines();
        let Some(times) = lines.find_map(|line| TIMES.captures(line)) else {
            continue;
        };
        let ms = |first: usize| -> i64 {
            let part = |at: usize| {
                times
                    .get(first + at)
                    .and_then(|part| part.as_str().parse::<i64>().ok())
                    .unwrap_or(0)
            };
            part(0)
                .saturating_mul(3_600_000)
                .saturating_add(part(1) * 60_000 + part(2) * 1_000 + part(3))
        };
        let said = lines.map(str::trim).collect::<Vec<_>>().join(" ");
        let voice = VOICE.captures(&said).map(|voice| unescape(voice[1].trim()));
        let said = unescape(TAG.replace_all(&said, "").trim());
        if !said.is_empty() {
            cues.push((ms(1), ms(5), voice, said));
        }
    }

    // "Name: text", as Librelog and Otter write SubRip files. A name that
    // comes up once may be the start of a sentence.
    let mut named: HashMap<String, usize> = HashMap::new();
    for (_, _, _, said) in cues.iter().filter(|cue| cue.2.is_none()) {
        if let Some(name) = NAME.captures(said) {
            *named.entry(name[1].trim().to_owned()).or_default() += 1;
        }
    }
    let prefixed: usize = named.values().sum();
    let mostly = prefixed * 2 >= cues.len();

    let mut labels = Vec::new();
    for (start_ms, end_ms, voice, said) in cues {
        let (label, said) = match (voice, NAME.captures(&said)) {
            (Some(voice), _) => (Some(voice), said),
            (None, Some(parts)) if mostly || named[parts[1].trim()] > 1 => {
                (Some(parts[1].trim().to_owned()), parts[2].to_owned())
            }
            _ => (None, said),
        };
        // A cue without a name goes on with whoever was speaking.
        let speaker = match label {
            Some(label) => Some(speaker_index(
                &mut meeting.speakers,
                &mut labels,
                &label,
                false,
            )),
            None => meeting
                .turns
                .last()
                .and_then(|turn: &ImportedTurn| turn.speaker),
        };
        meeting.turns.push(ImportedTurn {
            speaker,
            start_ms,
            end_ms: Some(end_ms),
            text: said,
        });
    }
    !meeting.turns.is_empty()
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voices_and_leading_names_become_speakers() {
        let mut vtt = ImportedMeeting::default();
        assert!(read(
            "WEBVTT\n\n1\n00:01.000 --> 00:02.500\n<v Ana Lima>Bom &amp; <b>dia</b></v>\n\n01:00:00.000 --> 01:00:01.000\nmais\n",
            &mut vtt,
        ));
        assert_eq!(vtt.speakers[0].name, "Ana Lima");
        assert_eq!(vtt.turns[0].text, "Bom & dia");
        assert_eq!(
            (vtt.turns[1].start_ms, vtt.turns[1].speaker),
            (3_600_000, Some(0))
        );

        let mut srt = ImportedMeeting::default();
        read(
            "1\r\n00:00:01,000 --> 00:00:02,000\r\nAna: oi\r\n\r\n2\r\n00:00:02,000 --> 00:00:03,000\r\nBob: hi\r\nthere\r\n\r\n3\r\n00:00:03,000 --> 00:00:04,000\r\nand more\r\n",
            &mut srt,
        );
        assert_eq!(srt.speakers.len(), 2);
        assert_eq!(srt.turns[1].text, "hi there");
        assert_eq!(srt.turns[2].speaker, Some(1));
    }
}
