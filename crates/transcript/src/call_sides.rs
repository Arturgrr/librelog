//! Names for the two sides of a call when nobody assigned speakers: your own
//! lines carry your name ("Ada (you)"), and the other side gets a name when
//! the meeting makes it clear who that is, either the only other participant
//! or the other name in a title such as "Ada <> Grace".

use crate::label::SELF_SPEAKER_LABEL;
use crate::{ChannelProfile, RenderTranscriptHuman, RenderedTranscriptSegment};

pub struct CallSides<'a> {
    pub title: Option<&'a str>,
    pub self_human_id: Option<&'a str>,
    pub humans: &'a [RenderTranscriptHuman],
    pub participant_human_ids: &'a [String],
}

impl CallSides<'_> {
    fn name_of(&self, human_id: &str) -> Option<String> {
        self.humans
            .iter()
            .find(|human| human.human_id == human_id)
            .map(|human| human.name.trim().to_string())
            .filter(|name| !name.is_empty())
    }

    fn self_name(&self) -> Option<String> {
        self.self_human_id.and_then(|id| self.name_of(id))
    }

    /// Who the other side is: the one participant besides you, else the other
    /// name in an "A <> B" title when one of the two is you.
    fn other_side_name(&self, self_name: Option<&str>) -> Option<String> {
        let others = self
            .participant_human_ids
            .iter()
            .filter(|id| Some(id.as_str()) != self.self_human_id)
            .collect::<Vec<_>>();
        if let [only] = others.as_slice() {
            return self.name_of(only);
        }
        if !others.is_empty() {
            return None;
        }
        let (left, right) = split_title(self.title?)?;
        let self_name = self_name?;
        if same_person(&left, self_name) {
            Some(right)
        } else if same_person(&right, self_name) {
            Some(left)
        } else {
            None
        }
    }

    pub fn apply(&self, segments: &mut [RenderedTranscriptSegment]) {
        let self_name = self.self_name();
        if let Some(name) = &self_name {
            let label = format!("{name} (you)");
            for segment in segments.iter_mut() {
                if segment.speaker_label == SELF_SPEAKER_LABEL {
                    segment.speaker_label = label.clone();
                }
            }
        }

        // Only a single unnamed voice on the other side can be named this way.
        let unnamed_remote = |segment: &RenderedTranscriptSegment| {
            segment.key.channel == ChannelProfile::RemoteParty
                && segment.key.speaker_human_id.is_none()
                && segment.provisional_speaker.is_none()
        };
        // The call showed who was there; a guess about one other person is out.
        if segments
            .iter()
            .any(|segment| segment.provisional_speaker.is_some())
        {
            return;
        }
        let mut remote_labels = segments
            .iter()
            .filter(|segment| unnamed_remote(segment))
            .map(|segment| segment.speaker_label.clone())
            .collect::<Vec<_>>();
        remote_labels.sort();
        remote_labels.dedup();
        if remote_labels.len() != 1 {
            return;
        }
        let Some(name) = self.other_side_name(self_name.as_deref()) else {
            return;
        };
        for segment in segments
            .iter_mut()
            .filter(|segment| unnamed_remote(segment))
        {
            segment.speaker_label = name.clone();
        }
    }
}

fn split_title(title: &str) -> Option<(String, String)> {
    let (left, right) = title.split_once("<>")?;
    let left = left.trim();
    let right = right.trim();
    if left.is_empty() || right.is_empty() || right.contains("<>") {
        return None;
    }
    Some((left.to_string(), right.to_string()))
}

/// "Ada" in a title matches "Ada Lovelace" in Contacts.
fn same_person(title_name: &str, name: &str) -> bool {
    let title_name = title_name.to_lowercase();
    let name = name.to_lowercase();
    title_name == name
        || name.split_whitespace().next() == Some(title_name.as_str())
        || title_name.split_whitespace().next() == name.split_whitespace().next()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SegmentKey;

    fn segment(channel: ChannelProfile, label: &str) -> RenderedTranscriptSegment {
        RenderedTranscriptSegment {
            provisional_speaker: None,
            id: label.to_string(),
            key: SegmentKey {
                channel,
                speaker_index: None,
                speaker_human_id: None,
            },
            speaker_label: label.to_string(),
            start_ms: 0,
            end_ms: 1,
            text: "hi".to_string(),
            words: Vec::new(),
        }
    }

    fn human(id: &str, name: &str) -> RenderTranscriptHuman {
        RenderTranscriptHuman {
            human_id: id.to_string(),
            name: name.to_string(),
        }
    }

    #[test]
    fn names_you_and_the_only_other_participant() {
        let humans = [human("me", "Ada Lovelace"), human("g", "Grace Hopper")];
        let mut segments = [
            segment(ChannelProfile::DirectMic, "You"),
            segment(ChannelProfile::RemoteParty, "Speaker 1"),
        ];
        CallSides {
            title: None,
            self_human_id: Some("me"),
            humans: &humans,
            participant_human_ids: &["me".to_string(), "g".to_string()],
        }
        .apply(&mut segments);
        assert_eq!(segments[0].speaker_label, "Ada Lovelace (you)");
        assert_eq!(segments[1].speaker_label, "Grace Hopper");
    }

    #[test]
    fn names_the_other_side_from_the_title() {
        let humans = [human("me", "Ada Lovelace")];
        let mut segments = [segment(ChannelProfile::RemoteParty, "Speaker 1")];
        CallSides {
            title: Some("Grace <> Ada"),
            self_human_id: Some("me"),
            humans: &humans,
            participant_human_ids: &[],
        }
        .apply(&mut segments);
        assert_eq!(segments[0].speaker_label, "Grace");
    }

    #[test]
    fn leaves_several_remote_voices_alone() {
        let humans = [human("me", "Ada"), human("g", "Grace")];
        let mut segments = [
            segment(ChannelProfile::RemoteParty, "Speaker 1"),
            segment(ChannelProfile::RemoteParty, "Speaker 2"),
        ];
        CallSides {
            title: None,
            self_human_id: Some("me"),
            humans: &humans,
            participant_human_ids: &["g".to_string()],
        }
        .apply(&mut segments);
        assert_eq!(segments[0].speaker_label, "Speaker 1");
    }
}
