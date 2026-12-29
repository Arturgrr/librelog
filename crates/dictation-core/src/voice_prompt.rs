//! Rewrite by voice: a spoken trigger phrase inside a dictation splits it into the text before
//! it and a one-off instruction after it, which the model applies to that dictation only.
//! Ported from Hex's `dictation/voice_prompt.rs`; see THIRD_PARTY_NOTICES.md.
//!
//! Matching is word-aligned and case-insensitive. Apostrophes and hyphens inside a word are
//! ignored when comparing, and punctuation otherwise separates words: "re-write this" matches
//! "rewrite this", while "write this", "overwrite this", and "this's" do not. A hyphen joins a
//! word, so "Rewrite-this" is one word and doesn't match the two-word phrase.

use serde::{Deserialize, Serialize};

/// The phrases each dictated language brings when the person keeps the default.
const ENGLISH_PHRASES: &[&str] = &["rewrite this"];
const PORTUGUESE_PHRASES: &[&str] = &[
    "reescreva isto",
    "reescreva isso",
    "reescreve isto",
    "reescreve isso",
];

/// The fewest letters a trigger phrase needs, counted after normalization.
const MINIMUM_LETTERS: usize = 6;

/// Rewrite by voice, turned on: the person's own phrase, or `None` for the phrases of the
/// languages they dictate in.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct VoicePrompt {
    pub phrase: Option<String>,
    /// The dictation's languages as BCP 47 tags; English and Portuguese have default phrases,
    /// and any other language uses the English one.
    pub languages: Vec<String>,
}

impl VoicePrompt {
    /// The phrases that split a dictation: the person's own one while it is a valid phrase,
    /// else the defaults of the dictated languages, so an invalid saved value never turns
    /// matching off.
    fn phrases(&self) -> Vec<&str> {
        phrases_for(
            self.phrase.as_deref(),
            &self.languages,
            ENGLISH_PHRASES,
            PORTUGUESE_PHRASES,
        )
    }
}

/// The person's own phrase while it is a valid phrase, else the default phrases of the dictated
/// `languages` (BCP 47 tags), English for a language without its own, so an invalid saved value
/// never turns matching off.
pub(crate) fn phrases_for<'a>(
    own: Option<&'a str>,
    languages: &[String],
    english: &'a [&'a str],
    portuguese: &'a [&'a str],
) -> Vec<&'a str> {
    if let Some(phrase) = own.map(str::trim).filter(|phrase| is_valid_phrase(phrase)) {
        return vec![phrase];
    }
    let mut phrases: Vec<&str> = Vec::new();
    for tag in languages {
        let base = tag.trim().split(['-', '_']).next().unwrap_or_default();
        let table = match base.to_ascii_lowercase().as_str() {
            "en" => english,
            "pt" => portuguese,
            _ => continue,
        };
        for phrase in table {
            if !phrases.contains(phrase) {
                phrases.push(phrase);
            }
        }
    }
    if phrases.is_empty() {
        phrases.extend(english);
    }
    phrases
}

/// The lowercased keys of `phrase`'s words, as a transcript's words are compared with them.
pub(crate) fn phrase_keys(phrase: &str) -> Vec<String> {
    words(phrase).into_iter().map(|word| word.key).collect()
}

/// What a dictation carrying the phrase asks for.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Instruction {
    /// Text before the phrase and the instruction after it.
    Rewrite { text: String, prompt: String },
    /// The phrase with nothing after it: rewrite the text clearly and concisely.
    RewriteText { text: String },
    /// The phrase with nothing before it: write what the instruction asks for.
    Write { prompt: String },
    /// Only the phrase, or the phrase followed by a courtesy word: nothing to ask and nothing
    /// to type.
    Nothing,
}

impl Instruction {
    /// The text before the phrase, which a failed request types; `None` when there is none.
    pub(crate) fn text(&self) -> Option<&str> {
        match self {
            Self::Rewrite { text, .. } | Self::RewriteText { text } => Some(text),
            Self::Write { .. } | Self::Nothing => None,
        }
    }

    pub(crate) fn prompt(&self) -> Option<&str> {
        match self {
            Self::Rewrite { prompt, .. } | Self::Write { prompt } => Some(prompt),
            Self::RewriteText { .. } | Self::Nothing => None,
        }
    }
}

/// Splits `transcript` at the last whole-word occurrence of any of `voice`'s phrases; `None`
/// when no phrase is there, so the dictation goes on exactly as it would have.
pub(crate) fn instruction(transcript: &str, voice: &VoicePrompt) -> Option<Instruction> {
    let transcript_words = words(transcript);
    let mut found: Option<(usize, usize)> = None;
    for phrase in voice.phrases() {
        let phrase_words = phrase_keys(phrase);
        if phrase_words.is_empty() || transcript_words.len() < phrase_words.len() {
            continue;
        }
        for start in 0..=transcript_words.len() - phrase_words.len() {
            let matches = phrase_words
                .iter()
                .zip(&transcript_words[start..])
                .all(|(phrase, word)| *phrase == word.key);
            let later = found.is_none_or(|(at, length)| {
                start > at || (start == at && phrase_words.len() > length)
            });
            if matches && later {
                found = Some((start, phrase_words.len()));
            }
        }
    }
    let (start, length) = found?;
    let first = &transcript_words[start];
    let last = &transcript_words[start + length - 1];
    // The edges against the phrase lose joins and marks that only set it off, while the text's
    // own outer edge keeps its punctuation and quotes: it is what a failed request types.
    let (text, prompt) = pieces(transcript, first.start, last.end);
    let text = if words(text).is_empty() {
        String::new()
    } else {
        text.to_owned()
    };
    let prompt = if courtesy_words(&words(prompt)) {
        String::new()
    } else {
        prompt.to_owned()
    };
    Some(match (text.is_empty(), prompt.is_empty()) {
        (true, true) => Instruction::Nothing,
        (false, true) => Instruction::RewriteText { text },
        (true, false) => Instruction::Write { prompt },
        (false, false) => Instruction::Rewrite { text, prompt },
    })
}

/// The greetings that call the assistant by its name, in English and Portuguese: one is needed,
/// so a dictation that only starts with a word like the name stays a dictation.
const GREETINGS: &[&str] = &["hey", "hi", "ok", "okay", "ei", "oi", "olá", "ola"];

/// A dictation that starts by calling the assistant, "Hey Libby, draft a reply saying yes":
/// what follows the name is an instruction for the model; `None` when it doesn't start so.
pub(crate) fn assistant_instruction(transcript: &str, name: &str) -> Option<Instruction> {
    let name = phrase_keys(name);
    let transcript_words = words(transcript);
    let (greeting, called) = transcript_words.split_first()?;
    if name.is_empty()
        || !GREETINGS.contains(&greeting.key.as_str())
        || called.len() < name.len()
        || !called.iter().zip(&name).all(|(word, key)| word.key == *key)
    {
        return None;
    }
    let prompt = transcript[called[name.len() - 1].end..]
        .trim_start_matches(|character| is_joining(character) || is_inside_pair(character))
        .trim_end();
    Some(if courtesy_words(&words(prompt)) {
        Instruction::Nothing
    } else {
        Instruction::Write {
            prompt: prompt.to_owned(),
        }
    })
}

/// What a dictation that starts by calling the assistant asks, for the apps that answer it
/// somewhere else than in the text.
pub fn assistant_question(transcript: &str, name: &str) -> Option<String> {
    match assistant_instruction(transcript, name)? {
        Instruction::Write { prompt } if !words(&prompt).is_empty() => Some(prompt),
        _ => None,
    }
}

/// At least two words and at least six letters, counted after normalization, so a single
/// common word never triggers a rewrite.
fn is_valid_phrase(phrase: &str) -> bool {
    let words = words(phrase);
    let letters = words
        .iter()
        .flat_map(|word| word.key.chars())
        .filter(|character| character.is_alphabetic())
        .count();
    words.len() >= 2 && letters >= MINIMUM_LETTERS
}

/// A word of a transcript or phrase and where its bytes sit in the original.
pub(crate) struct Word {
    /// Letters and digits, lowercased, with apostrophes and hyphens dropped.
    pub(crate) key: String,
    pub(crate) start: usize,
    pub(crate) end: usize,
}

/// The words of `text` at their byte offsets. Letters, digits, apostrophes, and hyphens make a
/// word; everything else separates words. Apostrophes and hyphens stay in the span but leave
/// the key, so "don't" and "dont" compare equal while "this's" stays different from "this".
pub(crate) fn words(text: &str) -> Vec<Word> {
    let mut words = Vec::new();
    let mut current: Option<Word> = None;
    for (index, character) in text.char_indices() {
        if character.is_alphanumeric() || is_word_joiner(character) {
            let word = current.get_or_insert_with(|| Word {
                key: String::new(),
                start: index,
                end: index,
            });
            if character.is_alphanumeric() {
                word.key.extend(character.to_lowercase());
            }
            word.end = index + character.len_utf8();
        } else if let Some(word) = current.take()
            && !word.key.is_empty()
        {
            words.push(word);
        }
    }
    if let Some(word) = current
        && !word.key.is_empty()
    {
        words.push(word);
    }
    words
}

/// Characters that stay inside a word so its apostrophes and hyphens can be ignored:
/// `re-write`, `don't`, and `don’t` are single words.
fn is_word_joiner(character: char) -> bool {
    matches!(character, '\'' | '’' | '-')
}

/// What sits between a word and the phrase: whitespace and the marks that join a phrase to the
/// words around it.
pub(crate) fn is_joining(character: char) -> bool {
    character.is_whitespace() || matches!(character, ',' | ';' | ':' | '–' | '—')
}

/// The text and prompt around the phrase. Only the edges against the phrase are trimmed: joins,
/// a quote or bracket pair that wraps it, and a lone ASCII dash separator. The pieces keep their
/// own outer punctuation.
fn pieces(transcript: &str, phrase_start: usize, phrase_end: usize) -> (&str, &str) {
    let mut text = &transcript[..phrase_start];
    let mut prompt = &transcript[phrase_end..];
    // Strip a pair only while its opening mark sits directly before the phrase and its closing
    // mark follows it, possibly after the pair's own joining marks and terminal punctuation.
    // Whitespace is not skipped first: `"Ship it" rewrite this "formal"` keeps both quotes.
    while strip_pair(&mut text, &mut prompt) {}
    let text = trim_spaced_dash_end(text.trim_end_matches(is_joining));
    let prompt = trim_spaced_dash_start(prompt.trim_start_matches(is_joining));
    (text.trim_start(), prompt.trim_end())
}

/// Strips one quote or bracket directly touching the phrase from both sides. `false` leaves
/// both pieces as they were.
fn strip_pair<'a>(text: &mut &'a str, prompt: &mut &'a str) -> bool {
    let Some(open) = text.chars().next_back() else {
        return false;
    };
    let mut close = None;
    for (index, character) in prompt.char_indices() {
        if closes(open, character) {
            close = Some(index + character.len_utf8());
            break;
        }
        if !is_inside_pair(character) {
            return false;
        }
    }
    let Some(close_end) = close else {
        return false;
    };
    *text = &text[..text.len() - open.len_utf8()];
    *prompt = &prompt[close_end..];
    true
}

/// What may sit inside a quote or bracket pair after the phrase before its closing mark: joins
/// and terminal punctuation.
fn is_inside_pair(character: char) -> bool {
    is_joining(character) || matches!(character, '.' | '?' | '!' | '…')
}

fn closes(open: char, close: char) -> bool {
    matches!(
        (open, close),
        ('(', ')')
            | ('[', ']')
            | ('{', '}')
            | ('<', '>')
            | ('"', '"')
            | ('\'', '\'')
            | ('“', '”')
            | ('‘', '’')
            | ('«', '»')
    )
}

/// Removes a lone `-`, `--` or `---` separator at the end of `text`, meaning one preceded by
/// whitespace (or the start).
fn trim_spaced_dash_end(text: &str) -> &str {
    let trimmed = text.trim_end();
    for dash in ["---", "--", "-"] {
        if let Some(rest) = trimmed.strip_suffix(dash)
            && (rest.is_empty() || rest.ends_with(char::is_whitespace))
        {
            return rest.trim_end();
        }
    }
    text
}

/// Removes a lone `-`, `--` or `---` separator at the start of `text`, meaning one followed by
/// whitespace (or the end).
fn trim_spaced_dash_start(text: &str) -> &str {
    let trimmed = text.trim_start();
    for dash in ["---", "--", "-"] {
        if let Some(rest) = trimmed.strip_prefix(dash)
            && (rest.is_empty() || rest.starts_with(char::is_whitespace))
        {
            return rest.trim_start();
        }
    }
    text
}

/// Whether these words say only thanks or please, or nothing at all.
fn courtesy_words(words: &[Word]) -> bool {
    let tokens: Vec<&str> = words.iter().map(|word| word.key.as_str()).collect();
    courtesy_sequence(&tokens)
}

/// One or more courtesy phrases in a row, such as "thanks a lot, please".
fn courtesy_sequence(tokens: &[&str]) -> bool {
    tokens.is_empty()
        || COURTESY
            .iter()
            .any(|phrase| tokens.starts_with(phrase) && courtesy_sequence(&tokens[phrase.len()..]))
}

/// The courtesy phrases a prompt may be made of and nothing else.
const COURTESY: &[&[&str]] = &[
    &["thanks"],
    &["thanks", "a", "lot"],
    &["thanks", "so", "much"],
    &["thanks", "very", "much"],
    &["thank", "you"],
    &["thank", "you", "a", "lot"],
    &["thank", "you", "so", "much"],
    &["thank", "you", "very", "much"],
    &["please"],
    &["please", "and", "thank", "you"],
    &["obrigado"],
    &["obrigada"],
    &["brigado"],
    &["brigada"],
    &["muito", "obrigado"],
    &["muito", "obrigada"],
    &["valeu"],
    &["por", "favor"],
];

#[cfg(test)]
mod tests {
    use super::*;

    fn voice(languages: &[&str], phrase: Option<&str>) -> VoicePrompt {
        VoicePrompt {
            phrase: phrase.map(str::to_owned),
            languages: languages.iter().map(|tag| (*tag).to_owned()).collect(),
        }
    }

    fn split(transcript: &str) -> Option<Instruction> {
        instruction(transcript, &voice(&["en"], None))
    }

    fn rewrite(text: &str, prompt: &str) -> Option<Instruction> {
        Some(Instruction::Rewrite {
            text: text.into(),
            prompt: prompt.into(),
        })
    }

    #[test]
    fn calling_the_assistant_by_name_makes_the_rest_an_instruction() {
        assert_eq!(
            assistant_instruction("Hey Libby, draft a reply saying yes.", "Libby"),
            Some(Instruction::Write {
                prompt: "draft a reply saying yes.".into(),
            })
        );
        assert_eq!(
            assistant_instruction("Oi, Libby Bot! resuma isto", "libby bot"),
            Some(Instruction::Write {
                prompt: "resuma isto".into(),
            })
        );
        assert_eq!(
            assistant_instruction("hey Libby, thanks", "Libby"),
            Some(Instruction::Nothing)
        );
        for transcript in [
            "Libby, draft a reply",
            "I told Libby hey",
            "hey Libbys draft a reply",
            "hey",
        ] {
            assert_eq!(
                assistant_instruction(transcript, "Libby"),
                None,
                "{transcript}"
            );
        }
    }

    #[test]
    fn a_question_is_what_follows_the_name() {
        assert_eq!(
            assistant_question("Hey Libby, what does this mean?", "Libby").as_deref(),
            Some("what does this mean?")
        );
        assert_eq!(assistant_question("Hey Libby!", "Libby"), None);
        assert_eq!(assistant_question("what does this mean?", "Libby"), None);
    }

    #[test]
    fn the_phrase_matches_whole_words_in_any_case_and_spelling() {
        assert_eq!(
            split("Ship it Friday. REWRITE THIS, make it formal."),
            rewrite("Ship it Friday.", "make it formal.")
        );
        assert_eq!(
            split("We're shipping on Friday. Re-write this: make it formal!"),
            rewrite("We're shipping on Friday.", "make it formal!")
        );
        for transcript in [
            "write this make it formal",
            "overwrite this make it formal",
            "rewriting this",
            "rewrite this's ok",
            "Re-write-this: make it formal!",
        ] {
            assert_eq!(split(transcript), None, "{transcript}");
        }
    }

    #[test]
    fn the_edges_against_the_phrase_lose_only_what_sets_it_off() {
        assert_eq!(
            split("Are we shipping Friday? rewrite this"),
            Some(Instruction::RewriteText {
                text: "Are we shipping Friday?".into(),
            })
        );
        assert_eq!(
            split("He said \"rewrite this\" and left"),
            rewrite("He said", "and left")
        );
        assert_eq!(
            split("He said (\"rewrite this.\") and left"),
            rewrite("He said", "and left")
        );
        assert_eq!(
            split("Ship it -- rewrite this -- formal"),
            rewrite("Ship it", "formal")
        );
        assert_eq!(
            split("\"Ship it\" rewrite this \"formal\""),
            rewrite("\"Ship it\"", "\"formal\"")
        );
        assert_eq!(
            split("Ship it; rewrite this — make it formal"),
            rewrite("Ship it", "make it formal")
        );
    }

    #[test]
    fn the_last_occurrence_splits_the_dictation() {
        assert_eq!(
            split("Rewrite this is not the trigger. Ship it. rewrite this make it formal"),
            rewrite(
                "Rewrite this is not the trigger. Ship it.",
                "make it formal"
            )
        );
        // Across phrases too: the later one wins.
        assert_eq!(
            instruction(
                "Reescreva isto não é o gatilho. Entregamos sexta. Reescreve isso, deixe formal.",
                &voice(&["pt-BR"], None)
            ),
            rewrite(
                "Reescreva isto não é o gatilho. Entregamos sexta.",
                "deixe formal."
            )
        );
    }

    #[test]
    fn the_outcome_table_covers_every_piece() {
        assert_eq!(
            split("rewrite this: an email to Bob about Friday."),
            Some(Instruction::Write {
                prompt: "an email to Bob about Friday.".into(),
            })
        );
        for transcript in [
            "rewrite this",
            "Rewrite this.",
            "rewrite this, thanks",
            "rewrite this thank you very much",
            "rewrite this please and thank you",
        ] {
            assert_eq!(
                split(transcript),
                Some(Instruction::Nothing),
                "{transcript}"
            );
        }
        assert_eq!(
            split("rewrite this please make it formal"),
            Some(Instruction::Write {
                prompt: "please make it formal".into(),
            })
        );
        assert_eq!(split("We ship Friday."), None);
    }

    #[test]
    fn each_language_brings_its_own_phrases() {
        let portuguese = voice(&["pt-BR"], None);
        assert_eq!(
            instruction(
                "Entregamos sexta. Reescreva isto, deixe formal.",
                &portuguese
            ),
            rewrite("Entregamos sexta.", "deixe formal.")
        );
        assert_eq!(
            instruction("Reescreve isso, obrigado", &portuguese),
            Some(Instruction::Nothing)
        );
        // "rewrite this" is an English phrase only.
        assert_eq!(
            instruction("Ship it. rewrite this formal", &portuguese),
            None
        );
        // Both languages dictated: both tables.
        let both = voice(&["pt", "en"], None);
        assert!(instruction("Ship it. rewrite this formal", &both).is_some());
        assert!(instruction("Entregamos. reescreva isso formal", &both).is_some());
        // A language without a table uses the English phrase.
        assert!(instruction("Ship it. rewrite this formal", &voice(&["de"], None)).is_some());
    }

    #[test]
    fn the_persons_phrase_replaces_the_defaults_unless_it_is_too_short() {
        let own = voice(&["en"], Some("  Say it better "));
        assert_eq!(
            instruction("Ship it. say it better, formal", &own),
            rewrite("Ship it.", "formal")
        );
        assert_eq!(instruction("Ship it. rewrite this formal", &own), None);
        for invalid in ["", "rewrite", "a b c"] {
            assert!(
                instruction(
                    "Ship it. rewrite this formal",
                    &voice(&["en"], Some(invalid))
                )
                .is_some(),
                "{invalid:?} falls back to the default"
            );
        }
    }
}
