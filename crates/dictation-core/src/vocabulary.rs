//! Dictionary terms with the spellings speech-to-text tends to write instead of them
//! ("misheard as"). After transcription each spelling becomes its term, in the same pass as the
//! person's replacements, and cleanup's prompt names them. Speech-to-text never hears the
//! spellings: they would teach it the mistake. Adapted from Hex at 96d8ed31
//! (`src/dictation/vocabulary.rs`); see THIRD_PARTY_NOTICES.md.

use serde::{Deserialize, Serialize};

use crate::replace::{Phrase, Replacement, apply_phrases, replacement_phrases, substitute};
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
    apply_phrases(text, dictionary_phrases(replacements, vocabulary, false))
}

/// `text` with each misheard spelling and each term said in another case written exactly as the
/// term, whole words, longer phrases first.
pub(crate) fn exact_terms(text: &str, vocabulary: &[VocabularyEntry]) -> String {
    let mut phrases: Vec<Phrase> = misheard(vocabulary)
        .into_iter()
        .flat_map(|(term, spellings)| {
            spellings
                .into_iter()
                .map(move |spelling| Phrase::new(spelling, Some(term), false))
        })
        .collect();
    for entry in vocabulary.iter().take(MAX_ENTRIES) {
        let term = entry.term.trim();
        if !term.is_empty() && char_len(term) <= MAX_TERM_CHARS {
            phrases.push(Phrase::new(term, Some(term), false));
        }
    }
    apply_phrases(text, phrases)
}

/// The phrases [`apply_dictionary`] matches; `every_term` also matches the terms as said when no
/// term lists a spelling.
fn dictionary_phrases<'a>(
    replacements: &'a [Replacement],
    vocabulary: &'a [VocabularyEntry],
    every_term: bool,
) -> Vec<Phrase<'a>> {
    let mut phrases = replacement_phrases(replacements);
    let corrections = misheard(vocabulary);
    for (term, spellings) in &corrections {
        for spelling in spellings {
            phrases.push(Phrase::new(spelling, Some(term), false));
        }
    }
    if every_term || !corrections.is_empty() {
        for entry in vocabulary.iter().take(MAX_ENTRIES) {
            if !entry.term.trim().is_empty() {
                phrases.push(Phrase::new(&entry.term, None, false));
            }
        }
    }
    phrases
}

/// A dictation with the person's replacements and Dictionary terms held out of what a style
/// writes, so it neither recases them nor ends one said alone with a full stop.
pub(crate) struct Protected {
    /// The text with each span stood for by one character of its own.
    pub(crate) text: String,
    spans: Vec<String>,
    /// A saved replacement was all that was said: it is typed exactly as saved.
    pub(crate) alone: bool,
}

const FIRST_STAND_IN: u32 = 0xF0000;
const LAST_STAND_IN: u32 = 0xFFFFD;

fn stand_in(index: usize) -> Option<char> {
    u32::try_from(index)
        .ok()
        .and_then(|index| FIRST_STAND_IN.checked_add(index))
        .filter(|&code| code <= LAST_STAND_IN)
        .and_then(char::from_u32)
}

/// Whether `c` stands for a span a style must leave as typed.
pub(crate) fn is_stand_in(c: char) -> bool {
    (FIRST_STAND_IN..=LAST_STAND_IN).contains(&(c as u32))
}

/// [`apply_dictionary`] for a dictation a style writes next. Each span it typed (a replacement,
/// a spelling written as its term, or a term as said) becomes a character a style moves like a
/// word but never recases. A span's last character stays in the text when it has no case, so
/// the style still sees "Best regards." end its sentence. `None` when `text` already holds those
/// characters.
pub(crate) fn protect_dictionary(
    text: &str,
    replacements: &[Replacement],
    vocabulary: &[VocabularyEntry],
) -> Option<Protected> {
    if text.chars().any(is_stand_in) {
        return None;
    }
    let mut spans = Vec::new();
    let mut fits = true;
    let (text, alone) = substitute(
        text,
        dictionary_phrases(replacements, vocabulary, true),
        |typed| {
            let Some(stand_in) = stand_in(spans.len()) else {
                fits = false;
                return typed.to_owned();
            };
            let (span, kept) = match typed.chars().last() {
                Some(last) if !last.is_lowercase() && !last.is_uppercase() => {
                    (&typed[..typed.len() - last.len_utf8()], Some(last))
                }
                _ => (typed, None),
            };
            spans.push(span.to_owned());
            stand_in.to_string() + &kept.map(String::from).unwrap_or_default()
        },
    );
    fits.then_some(Protected { text, spans, alone })
}

impl Protected {
    /// `styled` with each span typed back in.
    pub(crate) fn restore(&self, styled: &str) -> String {
        let mut out = String::with_capacity(styled.len());
        for c in styled.chars() {
            match (c as u32)
                .checked_sub(FIRST_STAND_IN)
                .and_then(|index| self.spans.get(index as usize))
            {
                Some(span) if is_stand_in(c) => out.push_str(span),
                _ => out.push(c),
            }
        }
        out
    }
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
