//! The JSON MacWhisper writes: `text`, and `segments` with their times in
//! milliseconds. https://docs.macwhisper.com/article/57-macwhisper-command-line-tool
//! Whisper itself, and what is built on it, write the same with the times in
//! seconds. https://github.com/openai/whisper/blob/main/whisper/transcribe.py

use anlg_agent_access::ImportedTurn;
use serde::Deserialize;

use crate::{ImportedMeeting, files::digest, speaker_index};

#[derive(Deserialize)]
struct Transcript {
    segments: Vec<Segment>,
}

#[derive(Deserialize)]
struct Segment {
    start: f64,
    end: f64,
    text: String,
    /// Only when voices were told apart.
    #[serde(default)]
    speaker: Option<serde_json::Value>,
}

/// Whether the file is one of them, read into `meeting`.
pub(crate) fn read(bytes: &[u8], meeting: &mut ImportedMeeting) -> bool {
    let Ok(transcript) = serde_json::from_slice::<Transcript>(bytes) else {
        return false;
    };
    let seconds = in_seconds(&transcript.segments);
    let ms = |time: f64| (if seconds { time * 1000.0 } else { time }).round() as i64;
    let mut labels = Vec::new();
    let mut starts = Vec::new();
    for segment in transcript.segments {
        let text = segment.text.trim();
        if text.is_empty() {
            continue;
        }
        let speaker = segment.speaker.and_then(|speaker| {
            let label = match speaker {
                serde_json::Value::String(name) => name,
                serde_json::Value::Number(number) => format!("Speaker {number}"),
                _ => return None,
            };
            Some(speaker_index(
                &mut meeting.speakers,
                &mut labels,
                &label,
                false,
            ))
        });
        starts.push(segment.start as i64);
        meeting.turns.push(ImportedTurn {
            speaker,
            start_ms: ms(segment.start),
            end_ms: Some(ms(segment.end)),
            text: text.to_owned(),
        });
    }
    if seconds {
        // Before 0.26 these were read as MacWhisper's, the seconds as milliseconds.
        let mut before = meeting.clone();
        for (turn, start) in before.turns.iter_mut().zip(starts) {
            turn.start_ms = start;
        }
        meeting.former_key = Some(format!("macwhisper:{}", digest(&before)));
    } else {
        meeting.source = "macwhisper".into();
    }
    true
}

/// Nothing in the file names the unit. Milliseconds are whole numbers, and
/// nobody says a character in each of them.
fn in_seconds(segments: &[Segment]) -> bool {
    let characters: usize = segments
        .iter()
        .map(|segment| segment.text.trim().chars().count())
        .sum();
    let spoken: f64 = segments
        .iter()
        .map(|segment| segment.end - segment.start)
        .sum();
    segments
        .iter()
        .any(|segment| segment.start.fract() != 0.0 || segment.end.fract() != 0.0)
        || characters as f64 > spoken
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segments_become_turns_and_other_json_is_refused() {
        let mut meeting = ImportedMeeting::default();
        assert!(read(
            br#"{"text":"Hi. Hello.","segments":[
                {"id":1,"start":0,"end":900,"text":"Hi.","speaker":"Ana","words":[]},
                {"id":2,"start":1000,"end":1800,"text":" Hello."}]}"#,
            &mut meeting
        ));
        assert_eq!(meeting.speakers[0].name, "Ana");
        assert_eq!(
            (meeting.turns[0].speaker, meeting.turns[1].speaker),
            (Some(0), None)
        );
        assert_eq!(
            (meeting.turns[1].start_ms, meeting.turns[1].text.as_str()),
            (1000, "Hello.")
        );
        assert!(!read(br#"{"name":"package"}"#, &mut meeting));
    }

    #[test]
    fn whispers_own_seconds_are_not_read_as_milliseconds() {
        for segment in [
            r#"{"start":61.5,"end":64,"text":"Hello everyone."}"#,
            r#"{"start":61,"end":64,"text":"Hello everyone."}"#,
        ] {
            let mut meeting = ImportedMeeting::default();
            assert!(read(
                format!(r#"{{"text":"","segments":[{segment}],"language":"en"}}"#).as_bytes(),
                &mut meeting
            ));
            assert!(meeting.turns[0].start_ms >= 61_000);
            assert_eq!(meeting.turns[0].end_ms, Some(64_000));
            assert!(meeting.source.is_empty());
        }
    }

    /// The key 0.25 gave the file, which this must keep telling.
    #[test]
    fn whispers_seconds_are_known_by_the_key_they_were_first_imported_with() {
        let mut meeting = ImportedMeeting::default();
        assert!(read(
            br#"{"text":"","segments":[
                {"start":0.0,"end":61.9996,"text":" Hello everyone."},
                {"start":61.9996,"end":64,"text":"Hi.","speaker":"Ana"}]}"#,
            &mut meeting
        ));
        assert_eq!(meeting.turns[1].start_ms, 62_000);
        assert_eq!(
            meeting.former_key.as_deref(),
            Some("macwhisper:76d439ad50c440d97b92ebf1a015d263f5688dc90e112776506cab7fca257ccc")
        );
    }
}
