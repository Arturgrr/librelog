//! Dictionary terms written in place of words that are spelled or sound almost like them, so a
//! name speech-to-text got nearly right ("Arthur gr", "Kubernetis") comes out as the person's
//! term without listing each misheard spelling. Off unless the person turns it on; how close a
//! word must be is their choice. Dictation and meetings both use [`fuzzy_dictionary`].

use serde::{Deserialize, Serialize};

use crate::text::{char_len, is_unspaced, is_word_char};
use crate::vocabulary::{MAX_ENTRIES, MAX_TERM_CHARS, VocabularyEntry};

/// How close a word must be to a Dictionary term to be written as it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum FuzzySensitivity {
    /// Only exact terms and their misheard spellings.
    #[default]
    Off,
    /// One letter off in a term of seven letters or more.
    Low,
    /// A letter off in five, two in ten, or the same sound.
    Medium,
    /// A letter off in four, more in longer terms, or nearly the same sound.
    High,
}

/// Most words one term may be heard as, beyond its own.
const MAX_EXTRA_WORDS: usize = 1;
const MAX_TERM_WORDS: usize = 4;

struct Term<'a> {
    text: &'a str,
    flat: Vec<char>,
    sound: String,
    words: usize,
}

impl FuzzySensitivity {
    /// The shortest term, in letters and digits, that may be matched.
    fn shortest(self) -> usize {
        match self {
            Self::Off => usize::MAX,
            Self::Low => 7,
            Self::Medium => 5,
            Self::High => 4,
        }
    }

    /// The most letters a spelling may differ by from a term `len` letters long.
    fn spelling_edits(self, len: usize) -> usize {
        match self {
            Self::Off => 0,
            Self::Low => len / 7,
            Self::Medium => len / 5,
            Self::High => len / 4,
        }
    }

    /// The most letters a word that sounds like a term may differ by.
    fn sound_edits(self, len: usize) -> usize {
        match self {
            Self::Off | Self::Low => 0,
            Self::Medium => len / 3,
            Self::High => len / 2,
        }
    }
}

/// `text` with each run of up to a term's words that is close enough to one Dictionary term, by
/// spelling or by sound, written as that term. A run that is already a term, holds a digit, or is
/// as close to two terms is left as said, and so is text in scripts written without spaces.
pub fn fuzzy_dictionary(
    text: &str,
    vocabulary: &[VocabularyEntry],
    sensitivity: FuzzySensitivity,
) -> String {
    let spans = fuzzy_spans(text, vocabulary, sensitivity);
    if spans.is_empty() {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (start, end, term) in spans {
        out.extend(&chars[at..start]);
        out.push_str(term);
        at = end;
    }
    out.extend(&chars[at..]);
    out
}

/// The runs [`fuzzy_dictionary`] writes as a term, in order, as `(start, end, term)` character
/// offsets into `text`.
pub(crate) fn fuzzy_spans<'a>(
    text: &str,
    vocabulary: &'a [VocabularyEntry],
    sensitivity: FuzzySensitivity,
) -> Vec<(usize, usize, &'a str)> {
    if sensitivity == FuzzySensitivity::Off {
        return Vec::new();
    }
    let terms: Vec<Term> = vocabulary
        .iter()
        .take(MAX_ENTRIES)
        .filter_map(|entry| {
            let text = entry.term.trim();
            let flat = flat(text);
            let words = text.split_whitespace().count();
            (char_len(text) <= MAX_TERM_CHARS
                && flat.len() >= sensitivity.shortest()
                && words <= MAX_TERM_WORDS
                && !text.chars().any(is_unspaced))
            .then(|| Term {
                text,
                sound: sound(&flat),
                flat,
                words,
            })
        })
        .collect();
    if terms.is_empty() {
        return Vec::new();
    }

    let chars: Vec<char> = text.chars().collect();
    let words = word_spans(&chars);
    let longest = terms.iter().map(|t| t.words).max().unwrap_or(1) + MAX_EXTRA_WORDS;
    let mut spans = Vec::new();
    let mut index = 0;
    while index < words.len() {
        let found = (1..=longest.min(words.len() - index))
            .rev()
            .find_map(|count| {
                let run = &words[index..index + count];
                spaced(&chars, run)
                    .then(|| closest(&chars, run, &terms, sensitivity))
                    .flatten()
                    .map(|term| (count, term))
            });
        match found {
            Some((count, Some(term))) => {
                let (start, _) = words[index];
                let (_, end) = words[index + count - 1];
                spans.push((start, end, term));
                index += count;
            }
            // Already a term: its words are not matched again.
            Some((count, None)) => index += count,
            None => index += 1,
        }
    }
    spans
}

/// `Some(Some(term))` when the run should be written as `term`, `Some(None)` when it already is a
/// term, and `None` when no term is close enough.
fn closest<'a>(
    chars: &[char],
    run: &[(usize, usize)],
    terms: &[Term<'a>],
    sensitivity: FuzzySensitivity,
) -> Option<Option<&'a str>> {
    let said: String = run
        .iter()
        .map(|&(start, end)| chars[start..end].iter().collect::<String>())
        .collect::<Vec<_>>()
        .join(" ");
    if said.chars().any(|c| c.is_numeric() || is_unspaced(c)) {
        return None;
    }
    let said_flat = flat(&said);
    if terms.iter().any(|term| term.flat == said_flat) {
        return Some(None);
    }
    let said_sound = sound(&said_flat);
    let mut best: Option<(usize, &Term)> = None;
    let mut tied = false;
    for term in terms {
        if run.len() < term.words || run.len() > term.words + MAX_EXTRA_WORDS {
            continue;
        }
        let len = term.flat.len();
        if said_flat.len().abs_diff(len) > (len / 3).max(2) {
            continue;
        }
        if said_sound.chars().next() != term.sound.chars().next() {
            continue;
        }
        let edits = distance(&said_flat, &term.flat);
        let near = edits <= sensitivity.spelling_edits(len)
            || (said_sound == term.sound && edits <= sensitivity.sound_edits(len));
        if !near {
            continue;
        }
        match best {
            Some((closest, _)) if closest < edits => {}
            Some((closest, other)) if closest == edits => tied |= other.text != term.text,
            _ => {
                best = Some((edits, term));
                tied = false;
            }
        }
    }
    match best {
        Some((_, term)) if !tied => Some(Some(term.text)),
        _ => None,
    }
}

/// The words of `chars` as `(start, end)`: letters and digits, with an apostrophe inside.
fn word_spans(chars: &[char]) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if !is_word_char(chars[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len()
            && (is_word_char(chars[i])
                || ("'’".contains(chars[i]) && chars.get(i + 1).is_some_and(|c| is_word_char(*c))))
        {
            i += 1;
        }
        spans.push((start, i));
    }
    spans
}

/// Whether only spaces come between the run's words, so a sentence's end or a comma splits it.
fn spaced(chars: &[char], run: &[(usize, usize)]) -> bool {
    run.windows(2)
        .all(|pair| chars[pair[0].1..pair[1].0].iter().all(|c| *c == ' '))
}

/// Lowercase letters and digits, accents dropped.
pub(crate) fn flat(text: &str) -> Vec<char> {
    text.chars()
        .filter(|c| is_word_char(*c))
        .flat_map(char::to_lowercase)
        .map(plain)
        .collect()
}

fn plain(c: char) -> char {
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
        'è' | 'é' | 'ê' | 'ë' => 'e',
        'ì' | 'í' | 'î' | 'ï' => 'i',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' => 'o',
        'ù' | 'ú' | 'û' | 'ü' => 'u',
        'ç' => 's',
        'ñ' => 'n',
        'ý' | 'ÿ' => 'y',
        c => c,
    }
}

/// A key that words spelled differently but said alike share, for Latin script: letters that
/// sound alike as one, silent and doubled letters and vowels after the first letter dropped.
/// Other scripts are compared as written.
fn sound(flat: &[char]) -> String {
    if !flat.iter().all(char::is_ascii_lowercase) {
        return flat.iter().collect();
    }
    let word: String = flat.iter().collect();
    let word = word
        .strip_prefix("kn")
        .map_or(word.clone(), |rest| format!("n{rest}"));
    let word = word
        .strip_prefix("wr")
        .map_or(word.clone(), |rest| format!("r{rest}"));
    let word = word
        .replace("ph", "f")
        .replace("ck", "k")
        .replace("sch", "x")
        .replace("sh", "x")
        .replace("ch", "x")
        .replace("th", "t")
        .replace("gh", "g")
        .replace("qu", "k")
        .replace("wh", "w")
        .replace('x', "ks");
    let chars: Vec<char> = word.chars().collect();
    let mut key = String::new();
    for (i, &c) in chars.iter().enumerate() {
        let next = chars.get(i + 1).copied();
        let soft = matches!(next, Some('e' | 'i' | 'y'));
        let mapped = match c {
            'c' if soft => 's',
            'c' | 'q' => 'k',
            'g' if soft => 'j',
            'z' => 's',
            'y' => 'i',
            'h' if i > 0 => continue,
            'a' | 'e' | 'i' | 'o' | 'u' if i > 0 => continue,
            'a' | 'e' | 'i' | 'o' | 'u' => 'a',
            c => c,
        };
        if !key.ends_with(mapped) {
            key.push(mapped);
        }
    }
    key
}

/// Letters inserted, removed, changed, or two side by side swapped, between `a` and `b`.
pub(crate) fn distance(a: &[char], b: &[char]) -> usize {
    let width = b.len() + 1;
    let mut rows = vec![0usize; (a.len() + 1) * width];
    for (i, row) in rows.chunks_mut(width).enumerate() {
        row[0] = i;
    }
    for (j, cell) in rows.iter_mut().take(width).enumerate() {
        *cell = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut best = (rows[(i - 1) * width + j] + 1)
                .min(rows[i * width + j - 1] + 1)
                .min(rows[(i - 1) * width + j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(rows[(i - 2) * width + j - 2] + 1);
            }
            rows[i * width + j] = best;
        }
    }
    rows[a.len() * width + b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn terms(terms: &[&str]) -> Vec<VocabularyEntry> {
        terms
            .iter()
            .map(|term| VocabularyEntry {
                term: (*term).into(),
                sounds_like: Vec::new(),
            })
            .collect()
    }

    #[test]
    fn writes_near_spellings_and_sound_alikes_as_the_term_only_as_close_as_asked() {
        let vocabulary = terms(&["Kubernetes", "Arturgrr", "Anarlog", "Next.js"]);
        let fix = |text, sensitivity| fuzzy_dictionary(text, &vocabulary, sensitivity);
        let said = "Deploy kubernetis for arthur gr, then nextjs.";
        assert_eq!(fix(said, FuzzySensitivity::Off), said);
        assert_eq!(
            fix(said, FuzzySensitivity::Low),
            "Deploy Kubernetes for arthur gr, then nextjs."
        );
        assert_eq!(
            fix(said, FuzzySensitivity::Medium),
            "Deploy Kubernetes for Arturgrr, then nextjs."
        );
        // A run that already flattens to a term, a number, and words split by punctuation stay.
        assert_eq!(
            fix(
                "Use Next JS, 2 analogs and arthur. gr",
                FuzzySensitivity::High
            ),
            "Use Next JS, 2 analogs and arthur. gr"
        );
    }

    #[test]
    fn leaves_a_word_as_close_to_two_terms_as_said() {
        let vocabulary = terms(&["Marlen", "Marten"]);
        assert_eq!(
            fuzzy_dictionary("ask marlem", &vocabulary, FuzzySensitivity::Medium),
            "ask Marlen"
        );
        assert_eq!(
            fuzzy_dictionary("ask marken", &vocabulary, FuzzySensitivity::Medium),
            "ask marken"
        );
    }
}
