//! Stop phrase: a spoken phrase at the end of a hands-free dictation finishes it as if its
//! shortcut were pressed again, and the phrase never reaches the typed text. Ported from Hex's
//! `dictation/stop_phrase.rs`; see THIRD_PARTY_NOTICES.md.
//!
//! Matching is the one Rewrite by voice uses: whole words, ignoring case and punctuation, so
//! "Stop dictation." matches while "stops dictation" and "stop-dictation" don't.

use serde::{Deserialize, Serialize};

use crate::voice_prompt::{is_joining, phrase_keys, phrases_for, words};
use crate::wake::near;

const ENGLISH_PHRASES: &[&str] = &["stop dictation"];
const PORTUGUESE_PHRASES: &[&str] = &["parar ditado", "pare o ditado", "parar o ditado"];

/// Stop phrase, turned on: the person's own phrase, or `None` for the phrases of the languages
/// they dictate in.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct StopPhrase {
    pub phrase: Option<String>,
    /// The dictation's languages as BCP 47 tags.
    pub languages: Vec<String>,
    /// The wake word's listener heard the phrase, so the dictation's own model may have spelled
    /// it a little differently: a near miss at the end is left out too.
    #[serde(default)]
    pub heard: bool,
}

impl StopPhrase {
    fn phrases(&self) -> Vec<&str> {
        phrases_for(
            self.phrase.as_deref(),
            &self.languages,
            ENGLISH_PHRASES,
            PORTUGUESE_PHRASES,
        )
    }

    /// Whether the last words of `text` are one of the phrases.
    pub fn ends(&self, text: &str) -> bool {
        trailing_start(&self.phrases(), text).is_some()
    }

    /// `text` without its trailing phrase, and the joins that set it off (`, ; :` and dashes),
    /// while a sentence's own final `.?!` stays: "we ship friday. stop dictation." becomes "we
    /// ship friday.". Text that doesn't end with a phrase stays as it is.
    pub fn strip(&self, text: &str) -> String {
        if let Some(text) = strip_trailing(&self.phrases(), text) {
            return text;
        }
        let near = self.heard.then(|| self.near_end(text)).flatten();
        match near {
            Some(start) => text[..start].trim_end_matches(is_joining).to_owned(),
            None => text.to_owned(),
        }
    }

    /// Where the phrase ends `text`, give or take a few letters.
    pub(crate) fn near_end(&self, text: &str) -> Option<usize> {
        let words = words(text);
        self.phrases().iter().find_map(|phrase| {
            let count = phrase_keys(phrase).len();
            // As many words as the phrase first, then one fewer or more.
            [count, count.saturating_sub(1), count + 1]
                .into_iter()
                .filter(|count| (1..=words.len()).contains(count))
                .map(|count| &words[words.len() - count..])
                .find(|said| near(said, phrase))
                .map(|said| said[0].start)
        })
    }
}

/// Where the one of `phrases` that ends `text` starts, the longest one when several do.
fn trailing_start(phrases: &[&str], text: &str) -> Option<usize> {
    let text = words(text);
    phrases
        .iter()
        .map(|phrase| phrase_keys(phrase))
        .filter(|phrase| !phrase.is_empty() && phrase.len() <= text.len())
        .filter(|phrase| {
            text[text.len() - phrase.len()..]
                .iter()
                .zip(phrase)
                .all(|(word, key)| word.key == *key)
        })
        .max_by_key(Vec::len)
        .map(|phrase| text[text.len() - phrase.len()].start)
}

/// `text` without the one of `phrases` that ends it and the joins that set it off; `None` when
/// none ends it.
pub(crate) fn strip_trailing(phrases: &[&str], text: &str) -> Option<String> {
    trailing_start(phrases, text).map(|start| text[..start].trim_end_matches(is_joining).to_owned())
}

/// One capture's stop-phrase detector, fed the live preview's words. It fires on the update
/// whose committed words end with the phrase, or after two updates in a row whose committed and
/// tentative words together do, so a flickering tentative word can't finish a capture; it never
/// fires twice. A provider often sends nothing more once the speaker goes quiet after the phrase,
/// so a committed phrase can't wait for a second update.
#[derive(Debug, Default)]
pub struct StopPhraseDetector {
    ended: bool,
    fired: bool,
}

impl StopPhraseDetector {
    /// `stable` is what the model committed and `tentative` its volatile guess after it.
    pub fn observe(&mut self, stable: &str, tentative: &str, phrase: &StopPhrase) -> bool {
        if self.fired {
            return false;
        }
        let committed = phrase.ends(stable);
        let ended = phrase.ends(&format!("{stable} {tentative}"));
        let fire = committed || (ended && self.ended);
        self.ended = ended;
        self.fired = fire;
        fire
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn english() -> StopPhrase {
        StopPhrase {
            phrase: None,
            languages: vec!["en".into()],
            heard: false,
        }
    }

    #[test]
    fn the_phrase_matches_only_the_last_whole_words() {
        let phrase = english();
        for text in [
            "we ship friday. Stop Dictation.",
            "stop dictation",
            "we ship friday, stop dictation!",
        ] {
            assert!(phrase.ends(text), "{text}");
        }
        for text in [
            "stop dictation please",
            "stops dictation",
            "stop dictations",
            "stop-dictation",
            "",
        ] {
            assert!(!phrase.ends(text), "{text}");
        }
    }

    #[test]
    fn stripping_keeps_a_sentences_punctuation_and_drops_the_joins() {
        let phrase = english();
        for (text, stripped) in [
            ("we ship friday. stop dictation.", "we ship friday."),
            ("we ship friday, stop dictation.", "we ship friday"),
            ("we ship friday — stop dictation", "we ship friday"),
            ("we ship friday stop dictation", "we ship friday"),
            ("  Stop dictation!  ", ""),
            ("stop dictation please", "stop dictation please"),
        ] {
            assert_eq!(phrase.strip(text), stripped, "{text}");
        }
    }

    #[test]
    fn each_language_brings_its_phrases_and_the_persons_own_replaces_them() {
        let portuguese = StopPhrase {
            phrase: None,
            languages: vec!["pt-BR".into()],
            heard: false,
        };
        assert_eq!(
            portuguese.strip("Entregamos sexta. Pare o ditado."),
            "Entregamos sexta."
        );
        assert!(!portuguese.ends("we ship friday stop dictation"));
        let own = StopPhrase {
            phrase: Some(" that's all folks ".into()),
            languages: vec!["en".into()],
            heard: false,
        };
        assert_eq!(
            own.strip("we ship friday, that's all folks"),
            "we ship friday"
        );
        assert!(!own.ends("we ship friday stop dictation"));
    }

    #[test]
    fn a_committed_phrase_fires_at_once_and_only_once() {
        let mut detector = StopPhraseDetector::default();
        assert!(detector.observe("we ship friday. stop dictation.", "", &english()));
        assert!(!detector.observe("we ship friday. stop dictation.", "", &english()));
    }

    #[test]
    fn a_tentative_phrase_fires_on_the_second_update_in_a_row() {
        let mut detector = StopPhraseDetector::default();
        assert!(!detector.observe("we ship friday. stop", "dictation", &english()));
        assert!(detector.observe("we ship friday. stop", "dictation.", &english()));
    }

    #[test]
    fn a_flickering_tentative_phrase_never_fires() {
        let mut detector = StopPhraseDetector::default();
        for tentative in [
            "stop dictation",
            "stop dictation please",
            "stop dictation",
            "stops dictation",
        ] {
            assert!(!detector.observe("we ship friday.", tentative, &english()));
        }
    }
}
