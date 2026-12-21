//! "Clean up what I say": the disfluencies a speech model writes down verbatim leave the
//! dictation, without an AI model. A tagger marks each heard word as kept or as part of a
//! repetition ("I I think"), a false start ("the wa- the window") or a spoken correction ("at
//! 3, no, at 4"), and a guard refuses every cut it can't be sure of: numbers, names
//! (capitalised words inside a sentence), grammatical doubles ("that that", "had had"), cuts
//! across a sentence's end and corrections whose repair doesn't restate a word of what it
//! corrects. A cut can only drop heard words, never write one, so the cleanup can't answer a
//! question or invent text; whatever it can't do safely is left as heard. Hesitations ("um")
//! are the fillers rule's job and run before this one.
//!
//! The idea and the tag-then-guard split follow Hex's "Clean up what I say", whose tagger is a
//! small on-device model trained on English; these are rules, for English and Portuguese, so
//! the tagger can later be swapped for a model behind the same guard.

use super::Language;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tag {
    Keep,
    /// The first saying of a word or phrase said twice in a row.
    Repetition,
    /// A word cut off and restarted: "wa-".
    FalseStart,
    /// What a spoken correction replaces, with its marker ("no", "I mean").
    Correction,
}

struct Token<'a> {
    /// The word with the punctuation attached to it.
    text: &'a str,
    /// Lowercase letters and digits only, what repetitions are compared on.
    key: String,
}

impl Token<'_> {
    fn ends_sentence(&self) -> bool {
        self.text.ends_with(['.', '!', '?', '…', '\n'])
    }

    fn ends_clause(&self) -> bool {
        self.text.ends_with([',', ';', '—'])
    }

    fn has_digit(&self) -> bool {
        self.text.chars().any(|c| c.is_ascii_digit())
    }

    fn capitalised(&self) -> bool {
        self.text.chars().next().is_some_and(char::is_uppercase)
    }
}

/// Doubles that are grammar, not a stumble.
fn grammatical_doubles(language: Language) -> &'static [&'static str] {
    match language {
        Language::English => &["that", "had", "is", "do", "no", "bye", "very", "so"],
        Language::Portuguese => &["que", "se", "a", "o", "é", "não", "muito", "tchau", "pra"],
    }
}

/// Spoken correction markers, longest first.
fn correction_markers(language: Language) -> &'static [&'static [&'static str]] {
    match language {
        Language::English => &[&["no", "wait"], &["i", "mean"], &["sorry"], &["no"]],
        Language::Portuguese => &[&["quer", "dizer"], &["ou", "melhor"], &["digo"], &["não"]],
    }
}

/// How many words back a correction may reach: past that the guess gets risky.
const MAX_CORRECTION_WORDS: usize = 6;

/// `text` without the disfluencies the guard lets go, for the dictation's `languages`; as heard
/// when none of them has rules.
pub(super) fn apply(text: &str, languages: &[Language]) -> String {
    if languages.is_empty() {
        return text.to_owned();
    }
    let tokens: Vec<Token> = text
        .split(' ')
        .filter(|word| !word.is_empty())
        .map(|text| Token {
            text,
            key: text
                .chars()
                .filter(|c| c.is_alphanumeric())
                .flat_map(char::to_lowercase)
                .collect(),
        })
        .collect();
    let tags = tag(&tokens, languages);
    if tags.iter().all(|tag| *tag == Tag::Keep) {
        return text.to_owned();
    }
    join(&tokens, &tags)
}

fn tag(tokens: &[Token], languages: &[Language]) -> Vec<Tag> {
    let mut tags = vec![Tag::Keep; tokens.len()];
    tag_false_starts(tokens, &mut tags);
    tag_corrections(tokens, languages, &mut tags);
    tag_repetitions(tokens, languages, &mut tags);
    tags
}

/// A cut-off word, and the word before it too when the restart says that one again: "the wa-
/// the window" restarts at "the".
fn tag_false_starts(tokens: &[Token], tags: &mut [Tag]) {
    for (index, token) in tokens.iter().enumerate() {
        let cut = token
            .text
            .strip_suffix('-')
            .or(token.text.strip_suffix('—'));
        let restarted = tokens
            .get(index + 1)
            .is_some_and(|next| !next.key.is_empty());
        if let Some(stem) = cut
            && !stem.is_empty()
            && stem.chars().all(char::is_alphabetic)
            && restarted
        {
            tags[index] = Tag::FalseStart;
            if index > 0
                && !tokens[index - 1].ends_sentence()
                && tokens[index - 1].key == tokens[index + 1].key
            {
                tags[index - 1] = Tag::FalseStart;
            }
        }
    }
}

fn tag_repetitions(tokens: &[Token], languages: &[Language], tags: &mut [Tag]) {
    let mut index = 0;
    while index < tokens.len() {
        let length = (1..=3)
            .rev()
            .find(|&length| repeats(tokens, tags, languages, index, length));
        match length {
            Some(length) => {
                tags[index..index + length].fill(Tag::Repetition);
                index += length;
            }
            None => index += 1,
        }
    }
}

/// Whether the `length` words at `start` are said again right after, and dropping the first
/// saying is safe.
fn repeats(
    tokens: &[Token],
    tags: &[Tag],
    languages: &[Language],
    start: usize,
    length: usize,
) -> bool {
    let Some(second) = tokens.get(start + length..start + 2 * length) else {
        return false;
    };
    let first = &tokens[start..start + length];
    let sentence_start = start == 0 || tokens[start - 1].ends_sentence();
    let same = first.iter().zip(second).all(|(a, b)| a.key == b.key);
    let kept = tags[start..start + 2 * length]
        .iter()
        .all(|tag| *tag == Tag::Keep);
    // Only the last word of the first saying may carry a comma ("I, I think"); a period means
    // two sentences that happen to start alike.
    let one_phrase = first[..length - 1]
        .iter()
        .all(|token| !token.ends_sentence() && !token.ends_clause())
        && !first[length - 1].ends_sentence();
    let guarded = first.iter().enumerate().any(|(offset, token)| {
        token.key.is_empty()
            || token.has_digit()
            || (token.capitalised() && !(sentence_start && offset == 0) && token.key != "i")
    }) || (length == 1
        && languages
            .iter()
            .any(|language| grammatical_doubles(*language).contains(&first[0].key.as_str())));
    same && kept && one_phrase && !guarded
}

fn tag_corrections(tokens: &[Token], languages: &[Language], tags: &mut [Tag]) {
    let mut index = 1;
    while index < tokens.len() {
        let marker = languages
            .iter()
            .flat_map(|language| correction_markers(*language))
            .find(|marker| marker_at(tokens, index, marker));
        let Some(marker) = marker else {
            index += 1;
            continue;
        };
        let repair = index + marker.len();
        match correction_start(tokens, index, repair) {
            Some(start) => {
                tags[start..repair].fill(Tag::Correction);
                index = repair;
            }
            None => index += 1,
        }
    }
}

/// Whether `marker` is said at `index` as a correction: after a comma or dash, and, for a lone
/// "no" or "não", followed by one too, so "I said no to it" stays.
fn marker_at(tokens: &[Token], index: usize, marker: &[&str]) -> bool {
    let Some(words) = tokens.get(index..index + marker.len()) else {
        return false;
    };
    let said = words
        .iter()
        .zip(marker)
        .all(|(token, word)| token.key == *word);
    let after_pause = tokens[index - 1].ends_clause();
    let last = &words[marker.len() - 1];
    let closed =
        marker.len() > 1 || marker[0] == "sorry" || marker[0] == "digo" || last.ends_clause();
    said && after_pause && closed && !last.ends_sentence()
}

/// Where the corrected words start: the closest earlier saying of the repair's first word, in
/// the same sentence and a few words back. `None` when the repair restates nothing, since then
/// how much it replaces is a guess.
fn correction_start(tokens: &[Token], marker: usize, repair: usize) -> Option<usize> {
    let anchor = tokens.get(repair)?;
    if anchor.key.is_empty() || anchor.ends_sentence() && repair + 1 == tokens.len() {
        return None;
    }
    let earliest = marker.saturating_sub(MAX_CORRECTION_WORDS);
    (earliest..marker)
        .rev()
        .take_while(|&index| index + 1 == marker || !tokens[index].ends_sentence())
        .find(|&index| tokens[index].key == anchor.key)
}

/// The kept words, spaced as before; a cut at the start of a sentence hands its capital to the
/// next kept word.
fn join(tokens: &[Token], tags: &[Tag]) -> String {
    let mut words: Vec<String> = Vec::with_capacity(tokens.len());
    let mut capitalise = false;
    for (index, token) in tokens.iter().enumerate() {
        let sentence_start = index == 0 || tokens[index - 1].ends_sentence();
        if tags[index] != Tag::Keep {
            if sentence_start && token.capitalised() {
                capitalise = true;
            }
            continue;
        }
        let mut word = token.text.to_owned();
        if std::mem::take(&mut capitalise) {
            word = capitalise_first(&word);
        }
        words.push(word);
    }
    words.join(" ")
}

fn capitalise_first(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn en(text: &str) -> String {
        apply(text, &[Language::English])
    }

    fn pt(text: &str) -> String {
        apply(text, &[Language::Portuguese])
    }

    /// The cleanup's promise: what it writes is the heard words, in order, minus some.
    fn only_drops(heard: &str, written: &str) -> bool {
        let key = |word: &str| -> String {
            word.chars()
                .filter(|c| c.is_alphanumeric())
                .flat_map(char::to_lowercase)
                .collect()
        };
        let mut heard = heard.split_whitespace().map(key);
        written
            .split_whitespace()
            .map(key)
            .all(|word| heard.any(|candidate| candidate == word))
    }

    #[test]
    fn repetitions_and_false_starts_leave() {
        let cases = [
            ("I I think we should go.", "I think we should go."),
            ("we should we should ship it", "we should ship it"),
            ("I, I think so", "I think so"),
            ("open the wa- the window", "open the window"),
            ("I wa- I want it", "I want it"),
            ("The the report is late.", "The report is late."),
        ];
        for (heard, written) in cases {
            assert_eq!(en(heard), written, "{heard}");
            assert!(only_drops(heard, &en(heard)));
        }
    }

    #[test]
    fn spoken_corrections_keep_only_the_repair() {
        let cases = [
            (
                "let's meet at 3, no, at 4 tomorrow",
                "let's meet at 4 tomorrow",
            ),
            ("Call Ana, sorry, call Bia.", "Call Bia."),
            (
                "send it to the team, I mean to the client",
                "send it to the client",
            ),
        ];
        for (heard, written) in cases {
            assert_eq!(en(heard), written, "{heard}");
            assert!(only_drops(heard, &en(heard)));
        }
        assert_eq!(
            pt("vamos na terça, quer dizer, na quarta"),
            "vamos na quarta"
        );
        assert_eq!(pt("manda pro João, não, pro Pedro"), "manda pro Pedro");
    }

    #[test]
    fn the_guard_keeps_what_it_cant_be_sure_of() {
        for heard in [
            // Grammar, numbers and names.
            "I know that that works",
            "she had had enough",
            "dial 5 5 5 now",
            "we flew to Bora Bora",
            // Two sentences that start alike.
            "Go. Go now.",
            // A correction that restates nothing: how much it replaces is a guess.
            "meet on Tuesday, I mean Wednesday",
            // Markers that aren't corrections.
            "I said no to it",
            "I mean it",
            "sorry, I'm late",
            // A cut word with nothing after it.
            "it was wa-",
        ] {
            assert_eq!(en(heard), heard, "{heard}");
        }
        assert_eq!(pt("o que que é isso"), "o que que é isso");
    }

    #[test]
    fn other_languages_are_left_as_heard() {
        assert_eq!(apply("die die Zeitung", &[]), "die die Zeitung");
    }
}
