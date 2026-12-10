use serde::{Deserialize, Serialize};

use crate::text::{char_len, is_unspaced, is_word_char, same_char};

pub const MAX_REPLACEMENTS: usize = 100;
pub const MAX_REPLACEMENT_FROM_LENGTH: usize = 100;
pub const MAX_REPLACEMENT_TO_LENGTH: usize = 2_000;

/// A phrase said in dictation, and what is typed in its place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Replacement {
    pub from: String,
    pub to: String,
}

/// A part of a replacement's phrase that stands for what was said there: `{num}` a number such as
/// `42`, `1,250` or `12-34`, `{word}` one word. Its text can say where each goes back in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wildcard {
    Num,
    Word,
}

impl Wildcard {
    const ALL: [(Self, &'static str); 2] = [(Self::Num, "{num}"), (Self::Word, "{word}")];

    fn parse(word: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .find(|(_, name)| word.eq_ignore_ascii_case(name))
            .map(|(wildcard, _)| *wildcard)
    }
}

enum Token {
    Text(Vec<char>),
    Wild(Wildcard),
}

pub(crate) struct Phrase<'a> {
    words: Vec<Token>,
    // Korean, Japanese and Chinese attach particles straight to a word, so a phrase starting or
    // ending in those scripts still matches with more letters next to it.
    bounded_start: bool,
    bounded_end: bool,
    /// What is typed in its place; `None` keeps the text as said.
    to: Option<&'a str>,
    /// Whether, said alone, it takes the period cleanup ended it with: only a saved replacement.
    drops_period: bool,
}

impl<'a> Phrase<'a> {
    pub(crate) fn new(from: &str, to: Option<&'a str>, drops_period: bool) -> Self {
        let from = from.trim();
        Phrase {
            words: from
                .split_whitespace()
                .map(|w| Token::Text(w.chars().collect()))
                .collect(),
            bounded_start: !from.chars().next().is_some_and(is_unspaced),
            bounded_end: !from.chars().last().is_some_and(is_unspaced),
            to,
            drops_period,
        }
    }

    /// A saved replacement, whose `{num}` and `{word}` match what was said there when the
    /// phrase has a word of its own too; otherwise every word is matched as written.
    fn saved(from: &str, to: &'a str) -> Self {
        let mut phrase = Self::new(from, Some(to), true);
        if has_wildcard(from) {
            for (token, word) in phrase.words.iter_mut().zip(from.split_whitespace()) {
                if let Some(wildcard) = Wildcard::parse(word) {
                    *token = Token::Wild(wildcard);
                }
            }
            phrase.bounded_start |= matches!(phrase.words.first(), Some(Token::Wild(_)));
            phrase.bounded_end |= matches!(phrase.words.last(), Some(Token::Wild(_)));
        }
        phrase
    }
}

/// Whether a replacement's phrase holds `{num}` or `{word}` and a word of its own, so it is a
/// pattern rather than words speech-to-text could listen for.
pub(crate) fn has_wildcard(from: &str) -> bool {
    let words: Vec<_> = from.split_whitespace().map(Wildcard::parse).collect();
    words.iter().any(Option::is_some) && words.iter().any(Option::is_none)
}

pub(crate) fn replacement_phrases(replacements: &[Replacement]) -> Vec<Phrase<'_>> {
    replacements
        .iter()
        .take(MAX_REPLACEMENTS)
        .filter(|r| {
            let from = r.from.trim();
            !from.is_empty()
                && !r.to.is_empty()
                && char_len(from) <= MAX_REPLACEMENT_FROM_LENGTH
                && char_len(&r.to) <= MAX_REPLACEMENT_TO_LENGTH
        })
        .map(|r| Phrase::saved(&r.from, &r.to))
        .collect()
}

/// `text` with each phrase said swapped for what the person saved, in any case and spacing.
/// Longer phrases go first, and text put in is never replaced again. When the phrase is all that
/// was said, the period cleanup ended it with goes too, so "Work mail." types just the address.
/// A phrase's `{num}` or `{word}` matches a number or a word said there, which goes where its
/// text has the same wildcard: "order {num}" saved as "Order #{num}" types "Order #4521".
pub fn apply_replacements(text: &str, replacements: &[Replacement]) -> String {
    apply_phrases(text, replacement_phrases(replacements))
}

pub(crate) fn apply_phrases(text: &str, phrases: Vec<Phrase>) -> String {
    substitute(text, phrases, str::to_owned).0
}

/// `text` with each phrase matched as [`apply_phrases`] does, written as `put` says for what is
/// typed in its place; and whether a saved replacement was all that was said.
pub(crate) fn substitute(
    text: &str,
    mut phrases: Vec<Phrase>,
    mut put: impl FnMut(&str) -> String,
) -> (String, bool) {
    if phrases.is_empty() {
        return (text.to_owned(), false);
    }
    // Stable, so equally long phrases keep the person's order.
    phrases.sort_by_key(|phrase| std::cmp::Reverse(phrase_len(phrase)));

    let trimmed = text.trim();
    let unended = trimmed
        .strip_suffix('.')
        .or_else(|| trimmed.strip_suffix('。'))
        .unwrap_or(trimmed);
    let unended_chars: Vec<char> = unended.chars().collect();
    let alone = phrases.iter().any(|phrase| {
        phrase.drops_period
            && match_at(&unended_chars, 0, phrase).map(|(end, _)| end) == Some(unended_chars.len())
    });
    let chars: Vec<char> = if alone {
        unended_chars
    } else {
        text.chars().collect()
    };

    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        let found = phrases.iter().find_map(|phrase| {
            match_at(&chars, i, phrase).map(|(end, said)| (end, phrase.to, said))
        });
        match found {
            Some((end, Some(to), said)) if end > i => {
                out.push_str(&put(&fill(to, &said)));
                i = end;
            }
            Some((end, None, _)) if end > i => {
                out.push_str(&put(&chars[i..end].iter().collect::<String>()));
                i = end;
            }
            _ => {
                out.push(chars[i]);
                i += 1;
            }
        }
    }
    (out, alone)
}

fn phrase_len(phrase: &Phrase) -> usize {
    phrase
        .words
        .iter()
        .map(|token| match token {
            Token::Text(word) => word.len(),
            Token::Wild(_) => 1,
        })
        .sum::<usize>()
        + phrase.words.len().saturating_sub(1)
}

/// `to` with each `{num}` and `{word}` replaced by what was said for the same wildcard, in
/// order; one with nothing said for it is typed as written.
fn fill(to: &str, said: &[(Wildcard, String)]) -> String {
    if said.is_empty() {
        return to.to_owned();
    }
    let mut used = [0usize; 2];
    let mut out = String::with_capacity(to.len());
    let mut rest = to;
    while let Some(at) = rest.find('{') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let value = Wildcard::ALL.iter().find_map(|(wildcard, name)| {
            let head = tail.get(..name.len())?;
            if !head.eq_ignore_ascii_case(name) {
                return None;
            }
            let index = *wildcard as usize;
            let (_, value) = said
                .iter()
                .filter(|(kind, _)| kind == wildcard)
                .nth(used[index])?;
            used[index] += 1;
            Some((value.as_str(), name.len()))
        });
        match value {
            Some((value, len)) => {
                out.push_str(value);
                rest = &tail[len..];
            }
            None => {
                out.push('{');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Where a number said at `start` ends: digits, with a single `.`, `,`, `:`, `/` or `-` between
/// them, and no letter after.
fn number_end(text: &[char], start: usize) -> Option<usize> {
    let digit = |i: usize| text.get(i).is_some_and(char::is_ascii_digit);
    if !digit(start) {
        return None;
    }
    let mut i = start;
    while digit(i) {
        i += 1;
        if text.get(i).is_some_and(|c| ".,:/-".contains(*c)) && digit(i + 1) {
            i += 1;
        }
    }
    (!text.get(i).is_some_and(|c| is_word_char(*c))).then_some(i)
}

/// Where a word said at `start` ends: letters and digits, with an apostrophe or hyphen inside.
fn word_end(text: &[char], start: usize) -> Option<usize> {
    let letter = |i: usize| text.get(i).is_some_and(|c| is_word_char(*c));
    if !letter(start) {
        return None;
    }
    let mut i = start;
    while letter(i) {
        i += 1;
        if text.get(i).is_some_and(|c| "'’-".contains(*c)) && letter(i + 1) {
            i += 1;
        }
    }
    Some(i)
}

/// Where `phrase` said at `start` ends, with any run of whitespace between its words, and what
/// was said for each of its wildcards.
fn match_at(
    text: &[char],
    start: usize,
    phrase: &Phrase,
) -> Option<(usize, Vec<(Wildcard, String)>)> {
    if phrase.bounded_start && start > 0 && is_word_char(text[start - 1]) {
        return None;
    }
    let mut said = Vec::new();
    let mut i = start;
    for (n, token) in phrase.words.iter().enumerate() {
        if n > 0 {
            let gap = i;
            while i < text.len() && text[i].is_whitespace() {
                i += 1;
            }
            if i == gap {
                return None;
            }
        }
        match token {
            Token::Text(word) => {
                for &expected in word {
                    if i >= text.len() || !same_char(expected, text[i]) {
                        return None;
                    }
                    i += 1;
                }
            }
            Token::Wild(wildcard) => {
                let end = match wildcard {
                    Wildcard::Num => number_end(text, i)?,
                    Wildcard::Word => word_end(text, i)?,
                };
                said.push((*wildcard, text[i..end].iter().collect()));
                i = end;
            }
        }
    }
    if phrase.bounded_end && i < text.len() && is_word_char(text[i]) {
        return None;
    }
    Some((i, said))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved(pairs: &[(&str, &str)]) -> Vec<Replacement> {
        pairs
            .iter()
            .map(|(from, to)| Replacement {
                from: (*from).into(),
                to: (*to).into(),
            })
            .collect()
    }

    #[test]
    fn swaps_phrases_in_any_case_and_spacing_and_drops_the_period_when_alone() {
        let list = saved(&[
            ("work mail", "john@fastrepl.com"),
            ("my website", "https://johnjeong.com"),
        ]);
        assert_eq!(
            apply_replacements("Send it to Work  Mail, please.", &list),
            "Send it to john@fastrepl.com, please."
        );
        assert_eq!(
            apply_replacements("My website.", &list),
            "https://johnjeong.com"
        );
        assert_eq!(
            apply_replacements("내 웹사이트。", &saved(&[("내 웹사이트", "x")])),
            "x"
        );
    }

    #[test]
    fn prefers_longer_phrases_and_never_replaces_what_it_put_in() {
        let list = saved(&[
            ("link", "my link"),
            ("calendar link", "https://cal.com/link"),
        ]);
        assert_eq!(
            apply_replacements("my calendar link and link", &list),
            "my https://cal.com/link and my link"
        );
        // A cascade would turn "a" into "b" and then into "c".
        assert_eq!(
            apply_replacements("say a", &saved(&[("a", "b"), ("b", "c")])),
            "say b"
        );
    }

    #[test]
    fn respects_word_edges_except_in_scripts_that_attach_particles() {
        assert_eq!(
            apply_replacements("recall the local cal", &saved(&[("cal", "calendar")])),
            "recall the local calendar"
        );
        assert_eq!(
            apply_replacements(
                "내 웹사이트를 봐",
                &saved(&[("내 웹사이트", "https://johnjeong.com")])
            ),
            "https://johnjeong.com를 봐"
        );
        assert_eq!(
            apply_replacements("東京駅に集合", &saved(&[("東京駅", "Tokyo Station")])),
            "Tokyo Stationに集合"
        );
        assert_eq!(
            apply_replacements("ÉCOLE et école", &saved(&[("école", "school")])),
            "school et school"
        );
    }

    #[test]
    fn wildcards_take_the_number_or_word_said_and_leave_exact_phrases_as_before() {
        let list = saved(&[
            ("order {num}", "Order #{num}"),
            ("ticket {word} {num}", "{WORD}-{num}"),
            ("{num} percent", "{num}%"),
            ("{num}", "number"),
        ]);
        assert_eq!(
            apply_replacements("Check order 4,521 today and ticket abc 12.", &list),
            "Check Order #4,521 today and abc-12."
        );
        assert_eq!(apply_replacements("Up 12.5 percent.", &list), "Up 12.5%.");
        assert_eq!(apply_replacements("Order 77.", &list), "Order #77");
        // No number said, a number run into letters, and a lone wildcard match only as written.
        assert_eq!(
            apply_replacements("order now, order 12b, {num} and 3", &list),
            "order now, order 12b, number and 3"
        );
    }

    #[test]
    fn types_replacement_text_literally_and_ignores_unusable_entries() {
        assert_eq!(
            apply_replacements("try C++ (new) now", &saved(&[("c++ (new)", "$& $1")])),
            "try $& $1 now"
        );
        assert_eq!(apply_replacements("Work mail.", &[]), "Work mail.");
        assert_eq!(
            apply_replacements("Work mail.", &saved(&[(" ", "x"), ("work", "")])),
            "Work mail."
        );
    }
}
