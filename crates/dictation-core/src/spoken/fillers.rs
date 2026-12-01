//! Hesitations a speech model writes down verbatim leave the dictation. A filler matches as a
//! whole word, lowercase or with only its first letter capitalised, so "umbrella", "Uhura",
//! "uh-huh", "ER" and "é" the verb stay. The comma or ellipsis that comes with a filler goes
//! with it, the spaces around it close up, and a capitalised filler that started a sentence
//! hands its capital to the next word. Line breaks are kept, and a filler asked as a question
//! ("Hã?") is kept. The person's own words and phrases leave the same way, in any case, and a
//! word said three times or more in a row ("eu eu eu") is written once.

use super::{fold, is_space, phrase_at, trim_end, word_start};

#[derive(Clone, Copy)]
enum Filler {
    /// Exactly this word.
    Word(&'static str),
    /// This word, its last letter held as long as the speaker held it: "um", "umm", "ummm".
    Held(&'static str),
    /// This word trailing off into an ellipsis at the start of a sentence: "É... eu acho".
    /// Anywhere else it is a word ("Ele é... complicado").
    TrailingOff(&'static str),
}

/// English, from Hex: "er" and "erm" are never held, so "err" the verb stays.
const ENGLISH: &[Filler] = &[
    Filler::Held("um"),
    Filler::Held("uh"),
    Filler::Word("erm"),
    Filler::Word("er"),
    Filler::Held("ah"),
];

/// Portuguese, kept to sounds that are never words: "é" only held ("éé") or trailing off at
/// the start of a sentence, and never "tipo", "então", "né" or "assim", which often mean
/// something.
const PORTUGUESE: &[Filler] = &[
    Filler::Held("éé"),
    Filler::TrailingOff("é"),
    Filler::Held("hã"),
    Filler::Word("ãh"),
    Filler::Word("ahn"),
    Filler::Word("ãhn"),
    Filler::Held("hum"),
    Filler::Held("hm"),
];

/// Spanish, without "este", "pues" or "o sea", which are also words.
const SPANISH: &[Filler] = &[
    Filler::Held("eh"),
    Filler::Held("ehm"),
    Filler::Held("em"),
    Filler::Held("mm"),
    Filler::Held("hm"),
];

/// French, without "ben", "genre" or "du coup", which are also words.
const FRENCH: &[Filler] = &[
    Filler::Held("euh"),
    Filler::Held("heu"),
    Filler::Held("hum"),
    Filler::Held("hm"),
];

/// German, without "halt", "also" or "quasi", which are also words.
const GERMAN: &[Filler] = &[
    Filler::Held("äh"),
    Filler::Held("ähm"),
    Filler::Held("öh"),
    Filler::Held("öhm"),
    Filler::Held("hm"),
];

const ITALIAN: &[Filler] = &[
    Filler::Held("ehm"),
    Filler::Held("uhm"),
    Filler::Held("mm"),
    Filler::Held("hm"),
];

/// A language's hesitations, and its ordinary words that sound like another language's: "um"
/// is Portuguese for "a" and German for "around", "er" is German for "he", "hum" is English.
fn table(tag: &str) -> Option<(&'static [Filler], &'static [&'static str])> {
    let base = tag.trim().split(['-', '_']).next()?.to_ascii_lowercase();
    Some(match base.as_str() {
        "en" => (ENGLISH, &["hum"][..]),
        "pt" => (PORTUGUESE, &["um", "ah", "em"][..]),
        "es" => (SPANISH, &["ah"][..]),
        "fr" => (FRENCH, &["ah"][..]),
        "de" => (GERMAN, &["um", "er", "ah"][..]),
        "it" => (ITALIAN, &["ah", "eh"][..]),
        _ => return None,
    })
}

struct Rules {
    fillers: Vec<Filler>,
    ordinary: Vec<&'static str>,
    /// The person's own words and phrases, folded, each as its words.
    custom: Vec<Vec<String>>,
}

impl Rules {
    fn new(tags: &[String], custom: &[String]) -> Self {
        let mut rules = Rules {
            fillers: Vec::new(),
            ordinary: Vec::new(),
            custom: custom_phrases(custom),
        };
        let mut seen = Vec::new();
        for (fillers, ordinary) in tags.iter().filter_map(|tag| table(tag)) {
            if seen.contains(&fillers.as_ptr()) {
                continue;
            }
            seen.push(fillers.as_ptr());
            rules.fillers.extend_from_slice(fillers);
            rules.ordinary.extend_from_slice(ordinary);
        }
        rules
    }
}

/// The most entries of the person's own list that are read.
const MAX_CUSTOM: usize = 200;

fn custom_phrases(custom: &[String]) -> Vec<Vec<String>> {
    custom
        .iter()
        .take(MAX_CUSTOM)
        .map(|phrase| {
            phrase
                .split(|c: char| !joins_word(c))
                .filter(|word| !word.is_empty())
                .map(|word| word.chars().map(fold).collect::<String>())
                .collect::<Vec<_>>()
        })
        .filter(|words| !words.is_empty())
        .collect()
}

/// Words that are said several times on purpose: laughter, emphasis, a farewell, and digits
/// read out one at a time ("five five five").
const SAID_AGAIN: &[&str] = &[
    "ha", "haha", "he", "hehe", "hi", "ho", "rs", "kk", "kkk", "bla", "blah", "la", "no", "nao",
    "yes", "sim", "si", "very", "muito", "so", "tao", "bye", "tchau", "oh", "zero", "one", "two",
    "three", "four", "five", "six", "seven", "eight", "nine", "um", "dois", "tres", "quatro",
    "cinco", "seis", "sete", "oito", "nove", "cero", "uno", "dos", "cuatro", "siete", "ocho",
    "nueve",
];

/// `text` with a word said three times or more in a row, with only spaces or commas between,
/// written once: "eu eu eu acho" is "eu acho".
fn collapse_repeats(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let word_end = |start: usize| {
        start
            + chars[start..]
                .iter()
                .take_while(|c| joins_word(**c))
                .count()
    };
    let folded = |start: usize, end: usize| {
        chars[start..end]
            .iter()
            .map(|c| fold(*c))
            .collect::<String>()
    };
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while index < chars.len() {
        if !(chars[index].is_alphabetic() && word_start(&chars, index)) {
            out.push(chars[index]);
            index += 1;
            continue;
        }
        let end = word_end(index);
        let word = folded(index, end);
        let mut said = 1;
        let mut last = end;
        if !SAID_AGAIN.contains(&word.as_str()) {
            loop {
                let next = super::skip(&chars, last, &[',']);
                let next_end = word_end(next);
                if next == last || next_end == next || folded(next, next_end) != word {
                    break;
                }
                said += 1;
                last = next_end;
            }
        }
        out.extend(&chars[index..end]);
        index = if said >= 3 { last } else { end };
    }
    out
}

/// `transcript` without the hesitations of the languages in `tags` and the person's own
/// `custom` words and phrases, and with a word said three times or more in a row written once.
pub(super) fn apply(transcript: &str, tags: &[String], custom: &[String]) -> String {
    let rules = Rules::new(tags, custom);
    let transcript = collapse_repeats(transcript);
    let chars: Vec<char> = transcript.chars().collect();
    let mut out = String::with_capacity(transcript.len());
    // A filler was just removed: the next text decides the spacing.
    let mut removed = false;
    let mut capitalize = false;
    let mut index = 0;
    while index < chars.len() {
        if let Some(end) = filler_at(&chars, index, &rules, sentence_start(&out)) {
            trim_end(&mut out, &[], 0);
            if !removed {
                capitalize = chars[index].is_uppercase() && sentence_start(&out);
            }
            index = after_filler(&chars, end);
            removed = true;
            continue;
        }
        let c = chars[index];
        index += 1;
        if removed {
            if is_space(c) {
                continue;
            }
            if c == '\n' {
                removed = false;
                capitalize = false;
                out.push(c);
                continue;
            }
            if matches!(c, '.' | '!' | ',') && sentence_start(&out) {
                continue;
            }
            removed = false;
            let closing = matches!(
                c,
                '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '}' | '”' | '’' | '…'
            ) || (c == '"'
                && chars.get(index).is_none_or(|next| !next.is_alphanumeric()));
            if closing {
                trim_end(&mut out, &[','], 0);
                capitalize = false;
            } else {
                if needs_space(&out) {
                    out.push(' ');
                }
                if std::mem::take(&mut capitalize) {
                    out.extend(c.to_uppercase());
                    continue;
                }
            }
        }
        out.push(c);
    }
    if removed {
        trim_end(&mut out, &[','], 0);
    }
    out
}

fn joins_word(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '-' | '\'' | '’')
}

/// Where the filler starting at `start` ends, if one does.
fn filler_at(
    chars: &[char],
    start: usize,
    rules: &Rules,
    at_sentence_start: bool,
) -> Option<usize> {
    if start > 0 && joins_word(chars[start - 1]) {
        return None;
    }
    if let Some(end) = rules.custom.iter().find_map(|words| {
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        phrase_at(chars, start, &words)
    }) && chars.get(super::skip(chars, end, &[])) != Some(&'?')
    {
        return Some(end);
    }
    let end = start
        + chars[start..]
            .iter()
            .take_while(|c| joins_word(**c))
            .count();
    let word = &chars[start..end];
    let (first, rest) = word.split_first()?;
    if !rest.iter().all(|c| c.is_lowercase()) || !first.is_alphabetic() {
        return None;
    }
    let lower: String = word.iter().flat_map(|c| c.to_lowercase()).collect();
    if rules.ordinary.contains(&lower.as_str()) {
        return None;
    }
    let next = super::skip(chars, end, &[]);
    if chars.get(next) == Some(&'?') {
        return None;
    }
    let trails_off =
        chars.get(next) == Some(&'…') || chars.get(next..next + 3) == Some(&['.', '.', '.'][..]);
    rules
        .fillers
        .iter()
        .any(|filler| match *filler {
            Filler::Word(filler) => lower == filler,
            Filler::Held(filler) => held(&lower, filler),
            Filler::TrailingOff(filler) => lower == filler && trails_off && at_sentence_start,
        })
        .then_some(end)
}

/// Whether `word` is `filler` with its last letter held for as long as the speaker held it.
fn held(word: &str, filler: &str) -> bool {
    let Some(rest) = word.strip_prefix(filler) else {
        return false;
    };
    let last = filler.chars().next_back();
    rest.chars().all(|c| Some(c) == last)
}

/// Where the text continues after a filler ending at `end`, past its own comma or ellipsis.
fn after_filler(chars: &[char], end: usize) -> usize {
    let mut index = super::skip(chars, end, &[]);
    match chars.get(index) {
        Some(',' | '…') => index += 1,
        Some('.') if chars.get(index + 1) == Some(&'.') && chars.get(index + 2) == Some(&'.') => {
            index += 3
        }
        _ => {}
    }
    super::skip(chars, index, &[])
}

fn sentence_start(out: &str) -> bool {
    out.trim_end_matches(is_space)
        .chars()
        .next_back()
        .is_none_or(|last| matches!(last, '.' | '!' | '?' | '\n'))
}

fn needs_space(out: &str) -> bool {
    let mut reversed = out.chars().rev();
    match reversed.next() {
        None | Some('\n' | '(' | '[' | '{' | '“' | '‘') => false,
        Some('"') => reversed
            .next()
            .is_some_and(|before| !before.is_whitespace()),
        Some(_) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tagged(text: &str, tag: &str) -> String {
        apply(text, &[tag.to_owned()], &[])
    }

    fn english(text: &str) -> String {
        tagged(text, "en")
    }

    fn portuguese(text: &str) -> String {
        tagged(text, "pt-BR")
    }

    #[test]
    fn spanish_french_german_and_italian_hesitations_leave_but_their_words_stay() {
        assert_eq!(tagged("Ehh, no sé", "es"), "No sé");
        assert_eq!(
            tagged("Je pense, euh, que oui", "fr-FR"),
            "Je pense, que oui"
        );
        assert_eq!(tagged("Ähm, er kommt um zehn", "de"), "Er kommt um zehn");
        assert_eq!(tagged("Allora ehm andiamo", "it"), "Allora andiamo");
        assert_eq!(tagged("Ah, ya entiendo", "es"), "Ah, ya entiendo");
        assert_eq!(
            apply("Um, er kommt", &["en".into(), "de".into()], &[]),
            "Um, er kommt"
        );
    }

    #[test]
    fn a_word_said_three_times_in_a_row_is_written_once() {
        assert_eq!(portuguese("Eu eu eu acho que sim"), "Eu acho que sim");
        assert_eq!(english("we we, we should go"), "we should go");
        assert_eq!(
            english("I think that that is fine"),
            "I think that that is fine"
        );
        for text in [
            "ha ha ha",
            "no no no",
            "five five five one",
            "very very very good",
        ] {
            assert_eq!(english(text), text);
        }
    }

    #[test]
    fn the_persons_own_words_and_phrases_leave_in_any_language() {
        let custom = ["tipo".to_owned(), "you know".to_owned()];
        assert_eq!(
            apply("Tipo, eu fui lá, you know, ontem", &["pt".into()], &custom),
            "Eu fui lá, ontem"
        );
        assert_eq!(
            apply("Also, YOU KNOW, er kommt", &["de".into()], &custom),
            "Also, er kommt"
        );
        assert_eq!(apply("tipos de café", &[], &custom), "tipos de café");
    }

    #[test]
    fn english_fillers_leave_with_their_commas_and_spaces() {
        assert_eq!(english("So, um, we should go."), "So, we should go.");
        assert_eq!(english("I think uh we should go."), "I think we should go.");
        assert_eq!(english("I think, um."), "I think.");
        assert_eq!(english("Well umm... maybe"), "Well maybe");
        assert_eq!(english("It was, er, erm, fine"), "It was, fine");
        assert_eq!(english("Done, uhhh"), "Done");
        assert_eq!(english("(um, aside)"), "(aside)");
    }

    #[test]
    fn a_filler_that_started_a_sentence_hands_on_its_capital() {
        assert_eq!(english("Um, so I think"), "So I think");
        assert_eq!(
            english("Hello. Uh, we left. Ah. Then"),
            "Hello. We left. Then"
        );
        assert_eq!(english("Uh, um, okay"), "Okay");
        assert_eq!(portuguese("Éé, vamos lá"), "Vamos lá");
    }

    #[test]
    fn line_breaks_are_kept() {
        assert_eq!(english("First line.\nUm, second"), "First line.\nSecond");
        assert_eq!(english("one um\ntwo"), "one\ntwo");
    }

    #[test]
    fn english_words_that_look_like_fillers_are_left_alone() {
        for text in [
            "The umbrella is ahead of the error.",
            "Uhura said uh-huh.",
            "Take him to the ER.",
            "UM is a university.",
            "To err is human.",
            "drum, Ahab, ermine",
            "Uh? What did you say",
            "Plain text, nothing to do.",
            "",
        ] {
            assert_eq!(english(text), text);
        }
    }

    #[test]
    fn portuguese_hesitations_leave_but_the_verb_e_stays() {
        assert_eq!(portuguese("é... eu acho que sim"), "eu acho que sim");
        assert_eq!(portuguese("É... eu acho que sim"), "Eu acho que sim");
        assert_eq!(portuguese("Certo. É… eu acho"), "Certo. Eu acho");
        assert_eq!(portuguese("Eu acho, éé, que sim"), "Eu acho, que sim");
        assert_eq!(portuguese("Então ééé vamos"), "Então vamos");
        assert_eq!(portuguese("Hã, não sei"), "Não sei");
        assert_eq!(portuguese("Ahn, beleza"), "Beleza");
        assert_eq!(portuguese("Hmm, talvez amanhã"), "Talvez amanhã");
        assert_eq!(portuguese("Humm... pode ser"), "Pode ser");
        assert_eq!(portuguese("Vou, hum, pensar"), "Vou, pensar");
    }

    #[test]
    fn portuguese_words_are_left_alone() {
        for text in [
            "Ele é bom.",
            "É bom demais.",
            "É, eu acho que sim.",
            "Ele é... complicado.",
            "Então, é... difícil.",
            "Eu quero um café.",
            "Ah, entendi.",
            "Tipo assim, foi ótimo, né?",
            "Hã? Não entendi.",
            "humano, hábito, ahnn",
            "",
        ] {
            assert_eq!(portuguese(text), text);
        }
    }
}
