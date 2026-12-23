//! Names for the far side of a call from what the call app itself showed.
//!
//! Everyone else on a call arrives on one track. The call app marks who is
//! speaking; lining that up with the words gives each a name. The rules here
//! are a smaller version of Hex's `src/meeting/speakers` (MIT, Copyright (c)
//! 2026 Christopher Langton, revision f813fc6ae4ea7b87bb15c63630559a686f65324e),
//! as is the cleaning of names.
//!
//! Names are chosen by other people on the call and end up in Markdown,
//! prompts and what agents read, so they are cleaned here, on the way out,
//! however they were saved.

use crate::{ChannelProfile, SegmentWord};

/// Someone else on the call and when the call app showed them speaking, in
/// the time of the recording: Unix milliseconds with pauses taken out.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct CallSpeaker {
    pub name: String,
    #[serde(default)]
    pub spans: Vec<(i64, i64)>,
}

const MAX_NAME_CHARS: usize = 64;
/// How far a word may be from the moment someone was seen speaking.
const REACH_MS: i64 = 1_000;
/// What share of a separated voice's seen words one name needs to take it whole.
const VOICE_SHARE_PERCENT: usize = 70;

/// Cleans a name someone else chose. `None` when nothing usable is left, or
/// when it would read as one of Librelog's own labels.
pub fn clean_call_name(shown: &str) -> Option<String> {
    let visible = shown
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| !c.is_control() && !is_invisible(*c))
        .filter(|c| !matches!(c, '*' | '`' | '[' | ']' | '<' | '>' | '\\' | '|'))
        .collect::<String>();
    let spaced = visible.split_whitespace().collect::<Vec<_>>().join(" ");
    let name = spaced
        .trim_start_matches(['#', '-', ' '])
        .chars()
        .take(MAX_NAME_CHARS)
        .collect::<String>();
    let name = name.trim_end().trim_end_matches(':').trim_end();
    (name.chars().any(char::is_alphanumeric) && !is_own_label(name)).then(|| name.to_owned())
}

fn is_own_label(name: &str) -> bool {
    let lower = name.to_lowercase();
    if [
        "you",
        "them",
        "speaker",
        "notes",
        "system",
        "assistant",
        "user",
    ]
    .contains(&lower.as_str())
        || lower.ends_with("(you)")
    {
        return true;
    }
    lower
        .strip_prefix("speaker ")
        .is_some_and(|rest| rest.chars().all(|c| c.is_ascii_digit()))
}

fn is_invisible(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{034F}'
            | '\u{061C}'
            | '\u{115F}'
            | '\u{1160}'
            | '\u{17B4}'
            | '\u{17B5}'
            | '\u{180B}'..='\u{180F}'
            | '\u{200B}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{3164}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FEFF}'
            | '\u{FFA0}'
            | '\u{FFF9}'..='\u{FFFB}'
            | '\u{E0000}'..='\u{E0FFF}'
    )
}

/// The people the call app showed, cleaned and merged by name.
pub(crate) struct CallPeople(Vec<CallSpeaker>);

impl CallPeople {
    pub(crate) fn new(seen: &[CallSpeaker]) -> Self {
        let mut people: Vec<CallSpeaker> = Vec::new();
        for person in seen {
            // Someone with no usable name still counts: they are not the others.
            let name = clean_call_name(&person.name).unwrap_or_default();
            let spans = person.spans.iter().copied().filter(|(from, to)| from < to);
            match people.iter_mut().find(|known| known.name == name) {
                Some(known) => known.spans.extend(spans),
                None => people.push(CallSpeaker {
                    name,
                    spans: spans.collect(),
                }),
            }
        }
        for person in &mut people {
            person.spans.sort_unstable();
        }
        Self(people)
    }

    pub(crate) fn count(&self) -> usize {
        self.0.len()
    }

    /// The one person there was, when there was only one.
    pub(crate) fn only(&self) -> Option<&str> {
        match self.0.as_slice() {
            [only] if !only.name.is_empty() => Some(&only.name),
            _ => None,
        }
    }

    fn name(&self, index: usize) -> Option<String> {
        Some(self.0[index].name.clone()).filter(|name| !name.is_empty())
    }

    /// Who was seen speaking at `at`: the person marked then, or the nearest
    /// one within reach. Two people marked at once are nobody.
    fn at(&self, at: i64) -> Option<usize> {
        let mut nearest: Option<(i64, usize)> = None;
        let mut tied = false;
        for (index, person) in self.0.iter().enumerate() {
            let from = person.spans.partition_point(|(_, to)| *to < at - REACH_MS);
            let distance = person.spans[from.min(person.spans.len())..]
                .iter()
                .take_while(|(start, _)| *start <= at + REACH_MS)
                .map(|(start, end)| (start - at).max(at - end).max(0))
                .min();
            let Some(distance) = distance.filter(|distance| *distance <= REACH_MS) else {
                continue;
            };
            match nearest {
                Some((best, _)) if distance > best => {}
                Some((best, _)) if distance == best => tied = true,
                _ => {
                    nearest = Some((distance, index));
                    tied = false;
                }
            }
        }
        nearest.filter(|_| !tied).map(|(_, index)| index)
    }

    /// Splits a remote segment's words into runs by who was seen saying them.
    /// A voice that transcription already told apart (`voice_known`) keeps to
    /// one name when most of its words agree.
    pub(crate) fn runs(
        &self,
        channel: ChannelProfile,
        voice_known: bool,
        words: Vec<SegmentWord>,
        started_at: i64,
    ) -> Vec<(Option<String>, Vec<SegmentWord>)> {
        if channel != ChannelProfile::RemoteParty || self.0.is_empty() {
            return vec![(None, words)];
        }
        if let Some(only) = self.only() {
            return vec![(Some(only.to_owned()), words)];
        }
        let mut said = words
            .iter()
            .map(|word| self.at(started_at.saturating_add((word.start_ms + word.end_ms) / 2)))
            .collect::<Vec<_>>();
        if voice_known {
            let seen = said.iter().flatten().count();
            for index in 0..self.0.len() {
                let theirs = said.iter().filter(|who| **who == Some(index)).count();
                if theirs > 0 && theirs * 100 >= seen * VOICE_SHARE_PERCENT {
                    return vec![(self.name(index), words)];
                }
            }
        }
        // A gap the marks left inside one person's stretch is still theirs.
        let mut last: Option<(usize, usize)> = None;
        for index in 0..said.len() {
            let Some(who) = said[index] else { continue };
            if let Some((from, previous)) = last
                && previous == who
            {
                said[from + 1..index].fill(Some(who));
            }
            last = Some((index, who));
        }
        let mut runs: Vec<(Option<usize>, Vec<SegmentWord>)> = Vec::new();
        for (word, who) in words.into_iter().zip(said) {
            match runs.last_mut() {
                Some((last, run)) if *last == who => run.push(word),
                _ => runs.push((who, vec![word])),
            }
        }
        runs.into_iter()
            .map(|(who, words)| (who.and_then(|index| self.name(index)), words))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(start_ms: i64) -> SegmentWord {
        SegmentWord {
            text: format!(" w{start_ms}"),
            start_ms,
            end_ms: start_ms + 200,
            channel: ChannelProfile::RemoteParty,
            is_final: true,
            id: Some(start_ms.to_string()),
        }
    }

    fn person(name: &str, spans: &[(i64, i64)]) -> CallSpeaker {
        CallSpeaker {
            name: name.into(),
            spans: spans.to_vec(),
        }
    }

    fn names(
        people: &[CallSpeaker],
        voice_known: bool,
        words: &[i64],
    ) -> Vec<(Option<String>, usize)> {
        CallPeople::new(people)
            .runs(
                ChannelProfile::RemoteParty,
                voice_known,
                words.iter().map(|start| word(*start)).collect(),
                0,
            )
            .into_iter()
            .map(|(name, words)| (name, words.len()))
            .collect()
    }

    #[test]
    fn a_name_from_the_call_cannot_carry_markup_or_pass_for_a_librelog_label() {
        assert_eq!(
            clean_call_name("  Ana\n\u{202e} **Silva** <b>[x](y)`").as_deref(),
            Some("Ana Silva bx(y)")
        );
        assert_eq!(clean_call_name("# Ana:").as_deref(), Some("Ana"));
        assert_eq!(clean_call_name(&"a".repeat(200)).unwrap().len(), 64);
        for own in [
            "You",
            "y\u{200b}ou",
            "Speaker 2",
            "speaker",
            "Ana (you)",
            "\u{200b}",
            "***",
            "Assistant",
        ] {
            assert_eq!(clean_call_name(own), None, "{own:?}");
        }
    }

    #[test]
    fn words_take_the_name_seen_speaking_and_far_ones_take_none() {
        let people = [
            person("Ana", &[(0, 2_000)]),
            person("Bruno", &[(4_000, 6_000)]),
        ];
        assert_eq!(
            names(&people, false, &[500, 1_500, 2_500, 4_500, 9_000]),
            vec![
                (Some("Ana".into()), 3),
                (Some("Bruno".into()), 1),
                (None, 1)
            ]
        );
    }

    #[test]
    fn a_separated_voice_keeps_one_name_when_most_of_it_agrees() {
        let people = [
            person("Ana", &[(0, 4_000)]),
            person("Bruno", &[(4_000, 5_000)]),
        ];
        let words = [500, 1_500, 2_500, 3_300, 4_500];
        assert_eq!(names(&people, true, &words), vec![(Some("Ana".into()), 5)]);
        assert_eq!(names(&people, false, &words).len(), 2);
    }

    #[test]
    fn people_talking_over_each_other_are_not_guessed() {
        let people = [person("Ana", &[(0, 2_000)]), person("Bruno", &[(0, 2_000)])];
        assert_eq!(names(&people, false, &[500]), vec![(None, 1)]);
    }

    #[test]
    fn a_second_person_without_a_name_keeps_the_first_from_taking_everything() {
        let people = [person("Ana", &[(0, 1_000)]), person("", &[])];
        assert_eq!(
            names(&people, false, &[500, 9_000]),
            vec![(Some("Ana".into()), 1), (None, 1)]
        );
    }
}
