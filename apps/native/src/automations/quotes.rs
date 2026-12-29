//! Whether a quote is really in the meeting it is said to come from, looked up
//! without a model.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization as _;

use crate::store::MeetingReading;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Check {
    Found,
    /// Only the summary, which a model wrote, says it.
    SummaryOnly,
    NotFound,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Token {
    text: String,
    at: Option<i64>,
}

/// The part of a quote's words that has to be there, in order.
const LEAST_MATCH: f64 = 0.8;
/// A shorter quote says too little to forgive a wrong word.
const EXACT_BELOW: usize = 5;

/// Looks for `quote`, and says when in the recording it was said.
pub fn check(quote: &str, meeting: &MeetingReading) -> (Check, Option<i64>) {
    let wanted: Vec<_> = tokens(quote, None).into_iter().map(|it| it.text).collect();
    if wanted.is_empty() {
        return (Check::SummaryOnly, None);
    }
    // The recording starts with its first transcript.
    let start = meeting.transcripts.iter().map(|it| it.started_at).min();
    for transcript in &meeting.transcripts {
        let said: Vec<_> = transcript
            .words
            .iter()
            .flat_map(|(text, at)| tokens(text, *at))
            .collect();
        if let Some(at) = find(&wanted, &said) {
            let offset = transcript.started_at - start.unwrap_or_default();
            return (Check::Found, said[at].at.map(|at| at + offset));
        }
    }
    let memos = meeting.transcripts.iter().map(|it| &it.memo);
    let has = |text: &String| find(&wanted, &tokens(text, None)).is_some();
    if std::iter::once(&meeting.notes).chain(memos).any(has) {
        (Check::Found, None)
    } else if meeting.summaries.iter().any(has) {
        (Check::SummaryOnly, None)
    } else {
        (Check::NotFound, None)
    }
}

/// Letters and numbers, without case or accents. In what is written without
/// spaces each character is a word.
fn tokens(text: &str, at: Option<i64>) -> Vec<Token> {
    static MARKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{M}").unwrap());
    static JOINED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\p{L})['’](\p{L})").unwrap());
    static WORDS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"[\p{Han}\p{Hiragana}\p{Katakana}\p{Thai}]|[\p{L}\p{N}--[\p{Han}\p{Hiragana}\p{Katakana}\p{Thai}]]+",
        )
        .unwrap()
    });
    let plain: String = text.nfkd().collect();
    let plain = MARKS.replace_all(&plain, "").to_lowercase();
    let plain = JOINED.replace_all(&plain, "$1$2");
    WORDS
        .find_iter(&plain)
        .map(|word| Token {
            text: word.as_str().to_owned(),
            at,
        })
        .collect()
}

/// Where in `source` the quote starts.
fn find(quote: &[String], source: &[Token]) -> Option<usize> {
    let needed = if quote.len() < EXACT_BELOW {
        quote.len()
    } else {
        (quote.len() as f64 * LEAST_MATCH).ceil() as usize
    };
    // With room for the fillers that a model leaves out of what it copies.
    let reach = quote.len() + quote.len().div_ceil(3);

    let mut places: HashMap<&str, Vec<usize>> = HashMap::new();
    for token in source {
        places.entry(&token.text).or_insert_with(|| {
            let alike = |(at, word): (usize, &String)| same_word(word, &token.text).then_some(at);
            quote.iter().enumerate().filter_map(alike).collect()
        });
    }
    let hits: Vec<&[usize]> = source
        .iter()
        .map(|token| places[token.text.as_str()].as_slice())
        .collect();

    let mut within = 0;
    for end in 0..source.len() {
        within += usize::from(!hits[end].is_empty());
        let start = (end + 1).checked_sub(reach);
        if let Some(start) = start.filter(|start| *start > 0) {
            within -= usize::from(!hits[start - 1].is_empty());
        }
        let full = start.is_some() || end == source.len() - 1;
        if !full || within < needed {
            continue;
        }
        let from = start.unwrap_or(0);
        let found = longest_in_order(quote.len(), &hits[from..=end]);
        if found.len() < needed {
            continue;
        }
        let matched: HashSet<_> = found.iter().map(|(word, _)| *word).collect();
        // Another number makes it say something else.
        let numbers = quote.iter().enumerate();
        if numbers
            .filter(|(_, word)| is_number(word))
            .any(|(at, _)| !matched.contains(&at))
        {
            continue;
        }
        return Some(from + found[0].1);
    }
    None
}

fn same_word(one: &str, other: &str) -> bool {
    if one == other {
        return true;
    }
    if is_number(one) || is_number(other) {
        return false;
    }
    let length = one.chars().count().min(other.chars().count());
    length >= 5 && strsim::levenshtein(one, other) <= if length >= 9 { 2 } else { 1 }
}

fn is_number(text: &str) -> bool {
    text.chars().any(char::is_numeric)
}

/// The most words of the quote that come in its order, with where they are.
fn longest_in_order(words: usize, hits: &[&[usize]]) -> Vec<(usize, usize)> {
    let mut lengths = vec![vec![0_u16; words + 1]; hits.len() + 1];
    for i in (0..hits.len()).rev() {
        for j in (0..words).rev() {
            lengths[i][j] = if hits[i].contains(&j) {
                lengths[i + 1][j + 1] + 1
            } else {
                lengths[i + 1][j].max(lengths[i][j + 1])
            };
        }
    }
    let mut found = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < hits.len() && j < words {
        if hits[i].contains(&j) {
            found.push((j, i));
            i += 1;
            j += 1;
        } else if lengths[i + 1][j] >= lengths[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Recorded;

    fn meeting() -> MeetingReading {
        let said = |started_at, text: &str| Recorded {
            started_at,
            memo: String::new(),
            words: text
                .split(' ')
                .enumerate()
                .map(|(at, word)| (word.to_owned(), Some(at as i64 * 1000)))
                .collect(),
        };
        MeetingReading {
            notes: "Ana fica com o orçamento".into(),
            summaries: vec!["The budget was approved by everyone".into()],
            transcripts: vec![
                said(5_000, "hello there"),
                said(
                    65_000,
                    "so the launch um moves to the 12th of May then, that's it",
                ),
            ],
            ..MeetingReading::default()
        }
    }

    #[test]
    fn a_quote_is_found_where_it_was_said() {
        let meeting = meeting();
        let check = |quote| check(quote, &meeting);
        assert_eq!(
            check("The launch moves to the 12th of May"),
            (Check::Found, Some(61_000))
        );
        assert_eq!(check("Thats it").0, Check::Found);
        // One letter off is the same word, another number is another thing.
        assert_eq!(check("the lounch moves to the 12th of May").0, Check::Found);
        assert_eq!(
            check("the launch moves to the 13th of May").0,
            Check::NotFound
        );
        assert_eq!(check("ana fica com o orcamento"), (Check::Found, None));
        assert_eq!(check("budget was approved").0, Check::SummaryOnly);
        assert_eq!(check(" ").0, Check::SummaryOnly);
        assert_eq!(check("nobody ever said this at all").0, Check::NotFound);
    }

    #[test]
    fn what_has_no_spaces_is_compared_by_character() {
        let meeting = MeetingReading {
            notes: "来週の火曜日に会います".into(),
            ..MeetingReading::default()
        };
        assert_eq!(check("火曜日に会い", &meeting).0, Check::Found);
        assert_eq!(check("水曜日に食べた", &meeting).0, Check::NotFound);
    }
}
