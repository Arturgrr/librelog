//! Wake phrase: a spoken phrase starts a hands-free dictation, and the stop phrase ends it, both
//! heard by a small local model that transcribes short stretches of speech.
//!
//! A small model misspells, so a phrase matches when it is nearly right. To keep that from
//! firing in a conversation, the start phrase has to be all that was said between two pauses,
//! give or take a word ("hey, start dictation").

use crate::fuzzy::{distance, flat};
use crate::stop_phrase::StopPhrase;
use crate::voice_prompt::{Word, phrases_for, words};

const ENGLISH_PHRASES: &[&str] = &["start dictation"];
const PORTUGUESE_PHRASES: &[&str] = &["começar ditado", "iniciar ditado", "comece o ditado"];

/// One wrong letter in this many still matches: "start" and "stop dictation" stay apart.
const LETTERS_PER_EDIT: usize = 6;

/// The phrases listened for.
#[derive(
    Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type,
)]
#[serde(rename_all = "camelCase")]
pub struct WakePhrases {
    /// The person's own start phrase, or `None` for those of the languages they dictate in.
    pub start: Option<String>,
    /// The person's own stop phrase, or `None` likewise.
    pub stop: Option<String>,
    /// The dictation's languages as BCP 47 tags.
    pub languages: Vec<String>,
}

impl WakePhrases {
    /// Whether `heard`, everything said between two pauses, is the start phrase.
    pub fn starts(&self, heard: &str) -> bool {
        let heard = words(heard);
        let phrases = phrases_for(
            self.start.as_deref(),
            &self.languages,
            ENGLISH_PHRASES,
            PORTUGUESE_PHRASES,
        );
        let without_first = heard.get(1..).unwrap_or_default();
        let without_last = heard.split_last().map_or(&heard[..], |(_, before)| before);
        [&heard[..], without_first, without_last]
            .into_iter()
            .any(|said| phrases.iter().any(|phrase| near(said, phrase)))
    }

    /// Whether `heard` ends with the stop phrase.
    pub fn stops(&self, heard: &str) -> bool {
        self.stop_phrase().near_end(heard).is_some()
    }

    fn stop_phrase(&self) -> StopPhrase {
        StopPhrase {
            phrase: self.stop.clone(),
            languages: self.languages.clone(),
            heard: true,
        }
    }
}

/// Whether `said` is `phrase` but for a few letters. Word breaks don't count: a model may hear
/// "start dictation" as "startdictation".
pub(crate) fn near(said: &[Word], phrase: &str) -> bool {
    let said = flat(
        &said
            .iter()
            .map(|word| word.key.as_str())
            .collect::<String>(),
    );
    let phrase = flat(phrase);
    !phrase.is_empty() && distance(&said, &phrase) <= phrase.len() / LETTERS_PER_EDIT
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phrases(languages: &[&str]) -> WakePhrases {
        WakePhrases {
            languages: languages.iter().map(|tag| (*tag).to_owned()).collect(),
            ..WakePhrases::default()
        }
    }

    #[test]
    fn starts_when_the_phrase_is_all_that_was_said() {
        let english = phrases(&["en"]);
        for heard in [
            "Start dictation.",
            "Hey, start dictation",
            "Start dictation, please.",
            "Start dictations",
            "Startdictation",
        ] {
            assert!(english.starts(heard), "{heard}");
        }
        for heard in [
            "",
            "Stop dictation.",
            "You start dictation with the shortcut",
            "Start dictation is a feature of the app",
            "Dictation",
            "Start the station wagon",
        ] {
            assert!(!english.starts(heard), "{heard}");
        }
        let portuguese = phrases(&["pt-BR"]);
        assert!(portuguese.starts("Comecar ditado."));
        assert!(!portuguese.starts("Vou começar o ditado amanhã"));
        let own = WakePhrases {
            start: Some("ok computer".into()),
            ..english
        };
        assert!(own.starts("OK, computer!"));
        assert!(!own.starts("Start dictation"));
    }

    #[test]
    fn stops_when_the_phrase_closes_what_was_said() {
        let english = phrases(&["en"]);
        assert!(english.stops("We ship on Friday. Stop dictations."));
        assert!(!english.stops("Stop dictation when the bell rings"));
        assert!(!english.stops("We start dictation"));
    }
}
