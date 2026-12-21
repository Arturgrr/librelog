//! The last steps of a dictation's text, after cleanup, rewrites and style: a spoken phrase
//! ("paste clipboard") that becomes the clipboard's text, and a signature line at the end.
//! Neither runs for a voice edit. Ported from Hex's `dictation/clipboard_phrase.rs` and
//! `dictation/signature.rs`; see THIRD_PARTY_NOTICES.md.

use serde::{Deserialize, Serialize};

use crate::voice_prompt::{phrase_keys, phrases_for, words};

const ENGLISH_CLIPBOARD_PHRASES: &[&str] = &["paste clipboard"];
const PORTUGUESE_CLIPBOARD_PHRASES: &[&str] = &[
    "colar área de transferência",
    "cole a área de transferência",
];

/// The longest signature kept, in characters.
pub const MAX_SIGNATURE_CHARS: usize = 200;

/// What a finished dictation gets before it is typed, as the person turned each on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct OutputRules {
    /// One line appended at the end of each dictation; `None` or empty appends nothing.
    pub signature: Option<String>,
    /// The phrase that becomes the clipboard's text; `None` while it is off.
    pub clipboard_phrase: Option<ClipboardPhrase>,
    /// Chinese in the person's script, spaced from English; `None` leaves it as heard.
    #[serde(default)]
    pub chinese: Option<crate::chinese::ChineseOutput>,
    /// The punctuation habits learned from the person's corrections, as stored; `None` while
    /// learning punctuation is off.
    #[serde(default)]
    pub punctuation: Option<String>,
}

/// The clipboard phrase, turned on: the person's own phrase, or `None` for the phrases of the
/// languages they dictate in.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardPhrase {
    pub phrase: Option<String>,
    pub languages: Vec<String>,
}

impl ClipboardPhrase {
    /// Where each whole-word phrase sits in `text`, as byte ranges, left to right and never
    /// overlapping; at one place the longest phrase wins.
    fn spans(&self, text: &str) -> Vec<(usize, usize)> {
        let phrases: Vec<Vec<String>> = phrases_for(
            self.phrase.as_deref(),
            &self.languages,
            ENGLISH_CLIPBOARD_PHRASES,
            PORTUGUESE_CLIPBOARD_PHRASES,
        )
        .into_iter()
        .map(phrase_keys)
        .filter(|keys| !keys.is_empty())
        .collect();
        let text = words(text);
        let mut spans = Vec::new();
        let mut start = 0;
        while start < text.len() {
            let found = phrases
                .iter()
                .filter(|keys| {
                    start + keys.len() <= text.len()
                        && text[start..]
                            .iter()
                            .zip(*keys)
                            .all(|(word, key)| word.key == *key)
                })
                .map(Vec::len)
                .max();
            match found {
                Some(length) => {
                    spans.push((text[start].start, text[start + length - 1].end));
                    start += length;
                }
                None => start += 1,
            }
        }
        spans
    }
}

impl OutputRules {
    /// Whether finishing `text` reads the clipboard: only when the phrase is in it.
    pub fn wants_clipboard(&self, text: &str) -> bool {
        self.clipboard_phrase
            .as_ref()
            .is_some_and(|phrase| !phrase.spans(text).is_empty())
    }

    /// `text` with its Chinese written as chosen, the learned punctuation habits applied, every
    /// clipboard phrase replaced by `clipboard`, trimmed, and then the signature on its own line.
    /// Without clipboard text the phrase stays as it was said. The clipboard's text and the
    /// signature are kept as they are.
    pub fn finish(&self, text: &str, clipboard: Option<&str>) -> String {
        let text = match &self.chinese {
            Some(chinese) => chinese.apply(text),
            None => text.to_owned(),
        };
        let text = match &self.punctuation {
            Some(habits) => crate::punctuation::apply_punctuation_habits(&text, Some(habits)),
            None => text,
        };
        let text = text.as_str();
        let text = match (&self.clipboard_phrase, clipboard.map(str::trim)) {
            (Some(phrase), Some(copied)) if !copied.is_empty() => {
                let mut replaced = String::with_capacity(text.len() + copied.len());
                let mut rest = 0;
                for (start, end) in phrase.spans(text) {
                    replaced.push_str(&text[rest..start]);
                    replaced.push_str(copied);
                    rest = end;
                }
                replaced.push_str(&text[rest..]);
                replaced
            }
            _ => text.to_owned(),
        };
        match self.signature.as_deref().map(signature_line) {
            Some(signature)
                if !signature.is_empty()
                    && !text.trim().is_empty()
                    && !already_signed(text.trim(), &signature) =>
            {
                format!("{text}\n{signature}")
            }
            _ => text,
        }
    }
}

/// The saved signature as the one line it appends: trimmed, its line breaks and control
/// characters made spaces, and no longer than [`MAX_SIGNATURE_CHARS`].
fn signature_line(signature: &str) -> String {
    let line: String = signature
        .trim()
        .chars()
        .map(|character| {
            if character.is_control() || matches!(character, '\u{2028}' | '\u{2029}') {
                ' '
            } else {
                character
            }
        })
        .take(MAX_SIGNATURE_CHARS)
        .collect();
    line.trim().to_owned()
}

/// Whether the text already carries the signature as a line of its own. A signature that only
/// ends a line of prose ("I love Librelog") does not count.
fn already_signed(text: &str, signature: &str) -> bool {
    text == signature
        || text
            .strip_suffix(signature)
            .is_some_and(|rest| rest.trim_end_matches([' ', '\t']).ends_with(['\n', '\r']))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clipboard(phrase: Option<&str>) -> OutputRules {
        OutputRules {
            signature: None,
            clipboard_phrase: Some(ClipboardPhrase {
                phrase: phrase.map(str::to_owned),
                languages: vec!["en".into(), "pt".into()],
            }),
            ..Default::default()
        }
    }

    fn signed(signature: &str) -> OutputRules {
        OutputRules {
            signature: Some(signature.into()),
            ..Default::default()
        }
    }

    #[test]
    fn the_phrase_becomes_the_clipboard_where_it_was_said() {
        let rules = clipboard(None);
        assert_eq!(
            rules.finish(
                "Fix the error paste clipboard, please",
                Some("  index out of range\n")
            ),
            "Fix the error index out of range, please"
        );
        assert_eq!(
            rules.finish("Paste clipboard. And again: paste clipboard!", Some("42")),
            "42. And again: 42!"
        );
        assert_eq!(
            rules.finish("Veja: colar área de transferência.", Some("x")),
            "Veja: x."
        );
    }

    #[test]
    fn only_whole_words_read_the_clipboard_and_empty_text_leaves_the_phrase() {
        let rules = clipboard(None);
        for text in ["paste clipboards", "paste-clipboard", "clipboard paste", ""] {
            assert!(!rules.wants_clipboard(text), "{text:?}");
        }
        assert!(rules.wants_clipboard("see Paste Clipboard"));
        assert_eq!(
            rules.finish("see paste clipboard", Some(" \n")),
            "see paste clipboard"
        );
        assert_eq!(
            rules.finish("see paste clipboard", None),
            "see paste clipboard"
        );
        assert!(!signed("Sent by voice").wants_clipboard("paste clipboard"));
    }

    #[test]
    fn the_persons_phrase_replaces_the_defaults() {
        let rules = clipboard(Some("insert my copy"));
        assert_eq!(
            rules.finish("reply to insert my copy now", Some("ab")),
            "reply to ab now"
        );
        assert!(!rules.wants_clipboard("paste clipboard"));
    }

    #[test]
    fn the_signature_is_appended_once_on_its_own_line() {
        let rules = signed("  — sent by voice ");
        assert_eq!(
            rules.finish("we ship friday", None),
            "we ship friday\n— sent by voice"
        );
        assert_eq!(
            rules.finish("we ship friday\n— sent by voice", None),
            "we ship friday\n— sent by voice"
        );
        assert_eq!(
            signed("voice").finish("I love voice", None),
            "I love voice\nvoice"
        );
        assert_eq!(rules.finish("   ", None), "   ");
        assert_eq!(signed(" \n ").finish("hi", None), "hi");
        assert_eq!(signed("two\nlines").finish("hi", None), "hi\ntwo lines");
    }

    #[test]
    fn the_signature_follows_the_clipboard_text() {
        let rules = OutputRules {
            signature: Some("Sent by voice".into()),
            ..clipboard(None)
        };
        assert_eq!(
            rules.finish("see paste clipboard", Some("Sent by voice")),
            "see Sent by voice\nSent by voice"
        );
    }
}
