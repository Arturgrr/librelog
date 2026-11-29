//! Notes: concise lines, a list when several items are said, and the connectives and colon lists
//! of English and Portuguese. Spoken line breaks are "Spoken formatting"'s, so this style reads
//! only the lines already there. Ported from Hex's `dictation/style/notes.rs`; see
//! THIRD_PARTY_NOTICES.md.

use super::spacing::{
    capitalize_first_letter, collapse_horizontal_spaces, ends_sentence,
    fix_spacing_before_punctuation,
};
use crate::spoken::Language;
use crate::vocabulary::is_stand_in;

/// Words before a full stop that end no sentence.
const ABBREVIATIONS: &[&str] = &[
    "mr", "mrs", "ms", "dr", "dra", "st", "jr", "sr", "sra", "prof", "profa", "vs", "etc", "inc",
    "ltd", "approx", "av", "obs", "e.g", "i.e",
];

/// Words that open a spoken note but add nothing to a written one, and of those, the ones that
/// may also open it without a comma after them.
struct Connectives {
    all: &'static [&'static str],
    bare: &'static [&'static str],
}

const ENGLISH: Connectives = Connectives {
    all: &[
        "and then",
        "and also",
        "and",
        "also",
        "then",
        "plus",
        "so",
        "okay",
        "ok",
        "yeah",
        "oh",
        "well",
        "anyway",
        "alright",
        "basically",
        "first",
        "firstly",
        "second",
        "secondly",
        "third",
        "thirdly",
        "next",
        "finally",
        "lastly",
    ],
    bare: &["and then", "and also", "and", "also", "then", "plus"],
};

/// "segundo" and "depois" only with their comma: "Segundo o João" and "Depois do almoço" keep
/// them.
const PORTUGUESE: Connectives = Connectives {
    all: &[
        "e aí",
        "e então",
        "e depois",
        "e também",
        "e",
        "também",
        "aí",
        "daí",
        "então",
        "depois",
        "além disso",
        "em seguida",
        "bom",
        "bem",
        "tá",
        "ok",
        "beleza",
        "enfim",
        "basicamente",
        "primeiro",
        "segundo",
        "terceiro",
        "por fim",
        "finalmente",
        "por último",
    ],
    bare: &[
        "e aí",
        "e então",
        "e depois",
        "e também",
        "e",
        "também",
        "aí",
        "daí",
        "além disso",
        "em seguida",
    ],
};

pub(super) fn notes(text: &str, language: Option<Language>) -> String {
    if text.is_empty() {
        return String::new();
    }
    let connectives = match language {
        Some(Language::English) => Some(&ENGLISH),
        Some(Language::Portuguese) => Some(&PORTUGUESE),
        None => None,
    };
    let mut lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
    // Without line breaks, one dictation of several items becomes a list.
    if lines.len() == 1 {
        let line = fix_spacing_before_punctuation(&lines[0]);
        let sentences = note_sentences(&line);
        if sentences.len() >= 2 {
            lines = sentences
                .into_iter()
                .map(|sentence| format!("- {sentence}"))
                .collect();
        } else if let Some((intro, items)) = colon_list(&line, language) {
            lines = std::iter::once(format!("{intro}:"))
                .chain(items.into_iter().map(|item| format!("- {item}")))
                .collect();
        }
    }
    lines
        .into_iter()
        .map(|line| {
            let line = collapse_horizontal_spaces(&line);
            match line.strip_prefix("- ") {
                Some(body) => {
                    let note = concise_note(body.trim(), connectives);
                    if note.is_empty() {
                        String::new()
                    } else {
                        format!("- {note}")
                    }
                }
                None => concise_note(&line, connectives),
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_owned()
}

/// One note: no opening "so," "and" or "então,", no final full stop, and a capital first letter.
fn concise_note(line: &str, connectives: Option<&Connectives>) -> String {
    let mut note = fix_spacing_before_punctuation(line);
    if let Some(connectives) = connectives {
        note = dropping_connectives(&note, connectives);
    }
    if matches!(note.chars().last(), Some('.' | '。')) && !note.ends_with("...") {
        note.pop();
    }
    capitalize_first_letter(note.trim())
}

fn dropping_connectives(line: &str, connectives: &Connectives) -> String {
    let mut note = line.to_owned();
    let mut changed = true;
    while changed {
        changed = false;
        let lowered = note.to_lowercase();
        for connective in connectives.all {
            if !lowered.starts_with(connective) {
                continue;
            }
            let Some(rest) = note.get(connective.len()..) else {
                continue;
            };
            let next = if let Some(rest) = rest.strip_prefix(", ") {
                rest
            } else if let Some(rest) = rest.strip_prefix(' ')
                && connectives.bare.contains(connective)
            {
                rest
            } else {
                continue;
            };
            // Never the whole note, and never into a closing mark ("And?").
            if !next
                .chars()
                .next()
                .is_some_and(|first| first.is_alphanumeric() || is_stand_in(first))
            {
                continue;
            }
            note = next.to_owned();
            changed = true;
            break;
        }
    }
    note
}

/// `line`'s sentences, each with its mark; one sentence or none returns `line`.
fn note_sentences(line: &str) -> Vec<String> {
    let chars: Vec<char> = line.chars().collect();
    let mut sentences = Vec::new();
    let mut start = 0;
    for index in 0..chars.len() {
        if !ends_sentence(&chars, index) {
            continue;
        }
        if chars[index] == '.' {
            let mut word_start = index;
            while word_start > start && !chars[word_start - 1].is_whitespace() {
                word_start -= 1;
            }
            let word: String = chars[word_start..index]
                .iter()
                .collect::<String>()
                .to_lowercase();
            // "Dr." or an initial ("J. K.") ends nothing.
            if ABBREVIATIONS.contains(&word.as_str())
                || (word.chars().count() == 1
                    && word.chars().next().is_some_and(char::is_alphabetic))
            {
                continue;
            }
        }
        let sentence: String = chars[start..=index]
            .iter()
            .collect::<String>()
            .trim()
            .to_owned();
        if !sentence.is_empty() {
            sentences.push(sentence);
        }
        start = index + 1;
    }
    let rest: String = chars[start..].iter().collect::<String>().trim().to_owned();
    if !rest.is_empty() {
        sentences.push(rest);
    }
    if sentences.is_empty() {
        vec![line.to_owned()]
    } else {
        sentences
    }
}

/// "Shopping list: eggs, milk and bread." -> ("Shopping list", ["eggs", "milk", "bread"]):
/// three or more short items (four words at most) after a colon. English splits the last "and"
/// or "or" off too, and Portuguese its "e" or "ou"; other languages take commas only.
fn colon_list(line: &str, language: Option<Language>) -> Option<(String, Vec<String>)> {
    let colon = line.find(": ")?;
    let intro = line[..colon].trim().to_owned();
    let mut body = line[colon + 2..].trim().to_owned();
    if intro.is_empty() || body.contains(": ") {
        return None;
    }
    if matches!(body.chars().last(), Some('.' | '。')) {
        body.pop();
    }
    let mut items: Vec<String> = body
        .split(", ")
        .map(|item| item.trim().to_owned())
        .collect();
    let joiners: &[&str] = match language {
        Some(Language::English) => &["and", "or"],
        Some(Language::Portuguese) => &["e", "ou"],
        None => &[],
    };
    if !joiners.is_empty()
        && let Some(last) = items.pop()
    {
        let mut tail = last;
        for joiner in joiners {
            let opening = format!("{joiner} ");
            if tail.to_lowercase().starts_with(&opening) {
                tail = tail[opening.len()..].to_owned();
            }
        }
        let split = joiners.iter().find_map(|joiner| {
            let separator = format!(" {joiner} ");
            tail.find(&separator).map(|at| (at, separator.len()))
        });
        match split {
            Some((at, separator)) => {
                items.push(tail[..at].trim().to_owned());
                items.push(tail[at + separator..].trim().to_owned());
            }
            None => items.push(tail),
        }
    }
    let short = items
        .iter()
        .all(|item| (1..=4).contains(&item.split_whitespace().count()));
    let punctuation = items.iter().any(|item| {
        item.chars()
            .any(|character| ".!?。！？".contains(character))
    });
    (items.len() >= 3 && short && !punctuation).then_some((intro, items))
}
