//! A long dictation broken into paragraphs, and a dictation's length in words. A paragraph ends
//! at the first sentence end after about 45 words, unless less than 20 would be left for the
//! next one; a dictation under 80 words, or one that already has line breaks, stays as it is.

use crate::text::is_unspaced_writing;

const MIN_WORDS: usize = 80;
const PARAGRAPH_WORDS: usize = 45;
const MIN_REST_WORDS: usize = 20;

const SENTENCE_END: &[char] = &['.', '!', '?', '…', '。', '！', '？'];
const UNSPACED_END: &[char] = &['。', '！', '？'];
const CLOSERS: &str = "\"'”’)]}»」』";

/// How many words `text` says: each run of letters or digits between spaces, and each Chinese or
/// Japanese character, which are written without spaces.
pub(crate) fn word_count(text: &str) -> usize {
    text.split_whitespace()
        .map(|token| {
            let unspaced = token
                .chars()
                .filter(|c| c.is_alphanumeric() && is_unspaced_writing(*c))
                .count();
            match unspaced {
                0 => usize::from(token.chars().any(char::is_alphanumeric)),
                count => count,
            }
        })
        .sum()
}

/// `text` in paragraphs separated by a blank line, when it is long and has no line breaks.
pub(crate) fn paragraphs(text: &str) -> String {
    let total = word_count(text);
    if text.contains('\n') || total < MIN_WORDS {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len() + 8);
    let mut current = 0;
    let mut written = 0;
    for (sentence, separator) in sentences(text) {
        out.push_str(sentence);
        let words = word_count(sentence);
        current += words;
        written += words;
        if current >= PARAGRAPH_WORDS && total - written >= MIN_REST_WORDS {
            out.push_str("\n\n");
            current = 0;
        } else {
            out.push_str(separator);
        }
    }
    out
}

/// The sentences of `text`, each with the spaces that follow it.
fn sentences(text: &str) -> Vec<(&str, &str)> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let at = |index: usize| chars.get(index).map_or(text.len(), |(byte, _)| *byte);
    let mut parts = Vec::new();
    let mut start = 0;
    let mut index = 0;
    while index < chars.len() {
        let mark = chars[index].1;
        if !SENTENCE_END.contains(&mark) {
            index += 1;
            continue;
        }
        let mut end = index + 1;
        while end < chars.len()
            && (SENTENCE_END.contains(&chars[end].1) || CLOSERS.contains(chars[end].1))
        {
            end += 1;
        }
        let mut next = end;
        while next < chars.len() && chars[next].1.is_whitespace() {
            next += 1;
        }
        let ends = next < chars.len()
            && (next > end || UNSPACED_END.contains(&mark))
            && !chars[next].1.is_lowercase()
            && !(mark == '.' && abbreviation(&text[start..chars[index].0]));
        if ends {
            parts.push((&text[start..at(end)], &text[at(end)..at(next)]));
            start = at(next);
        }
        index = end;
    }
    parts.push((&text[start..], ""));
    parts
}

/// Whether the period after `before` may close a short word ("Dr.", "e.g.") rather than end the
/// sentence.
fn abbreviation(before: &str) -> bool {
    let word = before
        .rsplit(|c: char| !c.is_alphabetic() && c != '.')
        .next()
        .unwrap_or("");
    !word.is_empty() && (word.contains('.') || word.chars().count() < 3)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sentence(words: usize, label: &str) -> String {
        format!("{label} {}.", vec!["word"; words - 1].join(" "))
    }

    #[test]
    fn a_long_dictation_breaks_into_paragraphs_at_sentence_ends() {
        let text = [
            sentence(30, "One"),
            sentence(20, "Two"),
            sentence(30, "Three"),
            sentence(25, "Four"),
        ]
        .join(" ");
        let written = paragraphs(&text);
        let found: Vec<&str> = written.split("\n\n").collect();
        assert_eq!(found.len(), 2);
        assert!(found[0].starts_with("One ") && found[0].ends_with('.'));
        assert!(found[1].starts_with("Three ") && found[1].contains(" Four "));
        assert_eq!(written.replace("\n\n", " "), text);
    }

    #[test]
    fn short_or_already_broken_dictations_and_abbreviations_are_kept() {
        let short = sentence(40, "Short");
        assert_eq!(paragraphs(&short), short);
        let broken = format!("{}\n{}", sentence(60, "One"), sentence(60, "Two"));
        assert_eq!(paragraphs(&broken), broken);
        let doctor = format!(
            "{} Dr. Smith {}",
            sentence(50, "One").trim_end_matches('.'),
            sentence(50, "agrees")
        );
        assert!(!paragraphs(&doctor).contains("Dr.\n\n"));
    }

    #[test]
    fn counts_words_and_unspaced_characters() {
        assert_eq!(word_count("Send it, please — now!"), 4);
        assert_eq!(word_count("明日の会議"), 5);
        assert_eq!(word_count(""), 0);
    }
}
