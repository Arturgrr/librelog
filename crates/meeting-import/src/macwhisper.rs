//! The JSON MacWhisper writes: `text`, and `segments` with their times in
//! milliseconds. https://docs.macwhisper.com/article/57-macwhisper-command-line-tool

use anlg_agent_access::ImportedTurn;
use serde::Deserialize;

use crate::{ImportedMeeting, speaker_index};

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
    let mut labels = Vec::new();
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
        meeting.turns.push(ImportedTurn {
            speaker,
            start_ms: segment.start as i64,
            end_ms: Some(segment.end as i64),
            text: text.to_owned(),
        });
    }
    meeting.source = "macwhisper".into();
    true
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
}
