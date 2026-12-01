//! Send phrase: a spoken phrase at the end of a dictation ("send it") presses Return once its
//! text is in, after a short wait that can be cancelled, so a chat message goes out without
//! touching the keyboard. The phrase never reaches the typed text. Matched as the stop phrase is:
//! the last whole words, ignoring case and punctuation.

use serde::{Deserialize, Serialize};

use crate::stop_phrase::strip_trailing;
use crate::voice_prompt::phrases_for;

const ENGLISH_PHRASES: &[&str] = &["send it", "send message"];
const PORTUGUESE_PHRASES: &[&str] = &["pode enviar", "enviar mensagem", "envia isso"];

/// Send phrase, turned on: the person's own phrase, or `None` for the phrases of the languages
/// they dictate in.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SendPhrase {
    pub phrase: Option<String>,
    /// The dictation's languages as BCP 47 tags.
    pub languages: Vec<String>,
}

impl SendPhrase {
    /// `text` without the phrase that ends it, and the joins that set it off; `None` when it
    /// doesn't end with one, so nothing is sent.
    pub fn strip(&self, text: &str) -> Option<String> {
        let phrases = phrases_for(
            self.phrase.as_deref(),
            &self.languages,
            ENGLISH_PHRASES,
            PORTUGUESE_PHRASES,
        );
        strip_trailing(&phrases, text.trim())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_dictation_ending_with_the_phrase_sends_and_the_phrase_is_left_out() {
        let english = SendPhrase {
            phrase: None,
            languages: vec!["en".into()],
        };
        assert_eq!(
            english.strip("See you at noon. Send it."),
            Some("See you at noon.".into())
        );
        assert_eq!(
            english.strip("see you at noon, send it"),
            Some("see you at noon".into())
        );
        assert_eq!(english.strip("send it to Mina"), None);
        let portuguese = SendPhrase {
            phrase: None,
            languages: vec!["pt-BR".into()],
        };
        assert_eq!(
            portuguese.strip("Chego às dez. Pode enviar."),
            Some("Chego às dez.".into())
        );
        let own = SendPhrase {
            phrase: Some("over and out".into()),
            languages: vec!["en".into()],
        };
        assert_eq!(
            own.strip("on my way, over and out"),
            Some("on my way".into())
        );
        assert_eq!(own.strip("on my way, send it"), None);
    }
}
