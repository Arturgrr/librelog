//! Dictionary terms with the spellings speech-to-text tends to write instead of them
//! ("misheard as"). After transcription each spelling becomes its term, in the same pass as the
//! person's replacements, and cleanup's prompt names them. Speech-to-text never hears the
//! spellings: they would teach it the mistake. Adapted from Hex at 96d8ed31
//! (`src/dictation/vocabulary.rs`); see THIRD_PARTY_NOTICES.md.

use serde::{Deserialize, Serialize};

use crate::replace::{Phrase, Replacement, apply_phrases, replacement_phrases};
use crate::text::char_len;

/// Longest term or misheard spelling, in characters.
pub const MAX_TERM_CHARS: usize = 64;
/// Most entries in the Dictionary.
pub const MAX_ENTRIES: usize = 500;
/// Most misheard spellings per term.
pub const MAX_SOUNDS_LIKE: usize = 16;

/// A Dictionary term and the spellings a transcript may show instead of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct VocabularyEntry {
    pub term: String,
    #[serde(default)]
    pub sounds_like: Vec<String>,
}

/// Each entry within the bounds with its usable spellings, skipping entries with none.
pub(crate) fn misheard(vocabulary: &[VocabularyEntry]) -> Vec<(&str, Vec<&str>)> {
    vocabulary
        .iter()
        .take(MAX_ENTRIES)
        .filter_map(|entry| {
            let term = entry.term.trim();
            if term.is_empty() || char_len(term) > MAX_TERM_CHARS {
                return None;
            }
            let mut spellings: Vec<&str> = Vec::new();
            for spelling in entry.sounds_like.iter().map(|s| s.trim()) {
                if usable(spelling)
                    && char_len(spelling) <= MAX_TERM_CHARS
                    && !same(spelling, term)
                    && !spellings.iter().any(|kept| same(kept, spelling))
                {
                    spellings.push(spelling);
                }
            }
            spellings.truncate(MAX_SOUNDS_LIKE);
            (!spellings.is_empty()).then_some((term, spellings))
        })
        .collect()
}

/// `text` with the person's replacements and each misheard spelling written as its term, whole
/// words in any case, in one pass. Every term is kept as said once any spelling is listed, so a
/// spelling inside a term never rewrites it: "next" for Next.js leaves "Next.js" alone.
pub fn apply_dictionary(
    text: &str,
    replacements: &[Replacement],
    vocabulary: &[VocabularyEntry],
) -> String {
    let mut phrases = replacement_phrases(replacements);
    let corrections = misheard(vocabulary);
    if !corrections.is_empty() {
        for (term, spellings) in &corrections {
            for spelling in spellings {
                phrases.push(Phrase::new(spelling, Some(term), false));
            }
        }
        for entry in vocabulary.iter().take(MAX_ENTRIES) {
            if !entry.term.trim().is_empty() {
                phrases.push(Phrase::new(&entry.term, None, false));
            }
        }
    }
    apply_phrases(text, phrases)
}

/// At least two letters or digits once spaces and ASCII punctuation are dropped, as Hex's
/// engine requires: a one-letter spelling would rewrite ordinary words.
fn usable(spelling: &str) -> bool {
    spelling
        .chars()
        .filter(|c| !c.is_ascii() || c.is_ascii_alphanumeric())
        .count()
        >= 2
}

fn same(left: &str, right: &str) -> bool {
    left.to_lowercase() == right.to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(term: &str, sounds_like: &[&str]) -> VocabularyEntry {
        VocabularyEntry {
            term: term.into(),
            sounds_like: sounds_like.iter().map(|s| (*s).into()).collect(),
        }
    }

    #[test]
    fn misheard_spellings_become_their_term_as_whole_words_in_any_case() {
        let vocabulary = [entry("Arturgrr", &["arthur gr", "artur"])];
        assert_eq!(
            apply_dictionary("Ask Arthur  GR about it.", &[], &vocabulary),
            "Ask Arturgrr about it."
        );
        assert_eq!(
            apply_dictionary("Arthur gr.", &[], &vocabulary),
            "Arturgrr.",
            "a spelling said alone keeps the sentence's period"
        );
        assert_eq!(
            apply_dictionary("arthur grove and arturo", &[], &vocabulary),
            "arthur grove and arturo"
        );
    }

    #[test]
    fn a_spelling_never_rewrites_a_term_and_replacements_still_apply() {
        let vocabulary = [entry("Next.js", &["next"]), entry("Supabase", &[])];
        let replacements = [Replacement {
            from: "work mail".into(),
            to: "john@fastrepl.com".into(),
        }];
        assert_eq!(
            apply_dictionary(
                "next.js is next, mail work mail",
                &replacements,
                &vocabulary
            ),
            "next.js is Next.js, mail john@fastrepl.com"
        );
        assert_eq!(
            apply_dictionary(
                "supa base",
                &[],
                &[entry("Supabase", &["supa base", "s", "SUPABASE"])]
            ),
            "Supabase"
        );
    }
}
