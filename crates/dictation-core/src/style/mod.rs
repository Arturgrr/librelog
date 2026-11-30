//! Dictation styles: four ways to write a spoken dictation, applied after its replacements and
//! any cleanup or rewrite, and before it is fitted at the caret. Every rule is punctuation, case,
//! and word-list work, with no model. Literal leaves the text exactly as it is, which is how
//! dictation always wrote. Ported from Hex's `dictation/style.rs`, with Portuguese rules of our
//! own; see THIRD_PARTY_NOTICES.md.
//!
//! The language-specific rules (informal contractions, the English pronoun "I", Casual's
//! interjections, and Notes' connectives and colon lists) apply only when the dictation has one
//! language with rules, English or Portuguese. Several languages, or none, say nothing about
//! which one was spoken, so they get only the rules that work in every language. Hesitations are
//! dropped with the same tables as "Remove hesitations".

mod notes;
mod spacing;

use serde::{Deserialize, Serialize};

use self::notes::notes;
use self::spacing::{
    capitalize_sentence_starts, capitalized_lower, collapse_horizontal_spaces, ending_sentence,
    ends_sentence, fix_spacing_before_punctuation, lowercasing_sentence_starts, recasing_pronoun_i,
    starts_sentence_or_item,
};
use crate::spoken::{Language, known_languages, remove_fillers};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum DictationStyle {
    /// The words exactly as heard and corrected.
    #[default]
    Literal,
    /// Full sentences: capitals, a final full stop, and informal contractions written out.
    Polished,
    /// As people text: lowercase sentence starts and no final full stop on a short message.
    Casual,
    /// Concise lines, and a list when several items are said.
    Notes,
}

/// The style to write a dictation in, and the languages it is dictated in.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct StyleRules {
    pub style: DictationStyle,
    /// The dictation's languages as BCP 47 tags ("pt-BR", "en").
    pub languages: Vec<String>,
    /// Break a long dictation into paragraphs; Notes keeps its own lines.
    #[serde(default)]
    pub paragraphs: bool,
}

/// `text` written in `rules`' style. Literal returns it unchanged; the other styles trim it, and
/// an empty dictation stays empty.
pub(crate) fn apply_style(text: &str, rules: &StyleRules) -> String {
    if rules.style == DictationStyle::Literal {
        return text.to_owned();
    }
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    // "auto" leaves the language to the speech model: whatever else is listed,
    // it could be any of them, or another.
    let detected = rules.languages.iter().any(|tag| tag == "auto");
    let language = match known_languages(&rules.languages)[..] {
        [language] if !detected => Some(language),
        _ => None,
    };
    let words = collapse_horizontal_spaces(&remove_fillers(trimmed, &rules.languages));
    match rules.style {
        DictationStyle::Literal => words,
        DictationStyle::Polished => polished(&words, language),
        DictationStyle::Casual => casual(&words, language),
        DictationStyle::Notes => notes(&words, language),
    }
}

fn polished(text: &str, language: Option<Language>) -> String {
    if text.is_empty() {
        return String::new();
    }
    let mut normalized = fix_spacing_before_punctuation(text);
    let contractions = match language {
        Some(Language::English) => ENGLISH_CONTRACTIONS,
        Some(Language::Portuguese) => PORTUGUESE_CONTRACTIONS,
        None => &[],
    };
    normalized = expanding_contractions(&normalized, contractions);
    normalized = capitalize_sentence_starts(&normalized);
    if language == Some(Language::English) {
        normalized = recasing_pronoun_i(&normalized, 'i', 'I');
    }
    normalized
        .split('\n')
        .map(ending_sentence)
        .collect::<Vec<_>>()
        .join("\n")
}

/// An informal spoken form and what Polished writes instead. `before_word` holds it back unless
/// another word follows it, where the form is also an interjection or a word of its own ("Tá,
/// entendi", "tá?").
struct Contraction {
    spoken: &'static str,
    written: &'static str,
    before_word: bool,
}

const fn contraction(spoken: &'static str, written: &'static str) -> Contraction {
    Contraction {
        spoken,
        written,
        before_word: false,
    }
}

const fn contraction_before_word(spoken: &'static str, written: &'static str) -> Contraction {
    Contraction {
        spoken,
        written,
        before_word: true,
    }
}

const ENGLISH_CONTRACTIONS: &[Contraction] = &[
    contraction("gonna", "going to"),
    contraction("wanna", "want to"),
    contraction("gotta", "got to"),
    contraction("kinda", "kind of"),
    contraction("lemme", "let me"),
];

/// What Brazilian speech models write as said. "pro" and "pros" are also words ("a versão pro")
/// and "tá" an answer ("Tá, entendi"), so they change only before another word; "né", "num" and
/// "tão" mean too many things to change.
const PORTUGUESE_CONTRACTIONS: &[Contraction] = &[
    contraction("pra", "para"),
    contraction("pras", "para as"),
    contraction_before_word("pro", "para o"),
    contraction_before_word("pros", "para os"),
    contraction("prum", "para um"),
    contraction("pruma", "para uma"),
    contraction_before_word("tá", "está"),
    contraction("tô", "estou"),
    contraction("tava", "estava"),
    contraction("tavam", "estavam"),
    contraction("tamo", "estamos"),
    contraction("cê", "você"),
    contraction("cês", "vocês"),
    contraction("vamo", "vamos"),
];

fn is_word_character(character: char) -> bool {
    character.is_alphanumeric() || matches!(character, '\'' | '’')
}

/// "I'm gonna call" -> "I'm going to call", "vou pra casa" -> "vou para casa". Never inside
/// quotes (he said "gonna win") or on a capitalized word mid-sentence, which is a name or a title
/// ("Gonna Fly Now"); a capitalized one starting a sentence keeps its capital.
fn expanding_contractions(text: &str, table: &[Contraction]) -> String {
    if table.is_empty() {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut output = String::with_capacity(text.len());
    let mut in_straight_quote = false;
    let mut curly_quotes = 0_usize;
    let mut index = 0;
    while index < chars.len() {
        let character = chars[index];
        if !is_word_character(character) {
            match character {
                '"' => in_straight_quote = !in_straight_quote,
                '“' => curly_quotes += 1,
                '”' => curly_quotes = curly_quotes.saturating_sub(1),
                _ => {}
            }
            output.push(character);
            index += 1;
            continue;
        }
        let start = index;
        while chars.get(index).copied().is_some_and(is_word_character) {
            index += 1;
        }
        let word: String = chars[start..index].iter().collect();
        let lower = word.to_lowercase();
        let followed_by_word = chars.get(index) == Some(&' ')
            && chars.get(index + 1).is_some_and(|c| c.is_alphabetic());
        let written = table
            .iter()
            .find(|entry| entry.spoken == lower && (!entry.before_word || followed_by_word))
            .map(|entry| entry.written);
        match written {
            Some(_) if in_straight_quote || curly_quotes > 0 => output.push_str(&word),
            Some(written) if word == lower => output.push_str(written),
            Some(written)
                if word == capitalized_lower(&lower) && starts_sentence_or_item(&output) =>
            {
                output.push_str(&capitalized_lower(written));
            }
            _ => output.push_str(&word),
        }
    }
    output
}

/// Interjections that open a text without their comma in Casual ("yeah sounds good", "oi tudo
/// bem").
const ENGLISH_INTERJECTIONS: &[&str] = &[
    "yeah", "yes", "yep", "yup", "no", "nope", "nah", "ok", "okay", "oh", "hey", "hi", "hello",
    "so", "well", "sure", "alright", "cool", "thanks",
];

const PORTUGUESE_INTERJECTIONS: &[&str] = &[
    "sim",
    "não",
    "ok",
    "tá",
    "oi",
    "olá",
    "opa",
    "beleza",
    "valeu",
    "então",
    "bom",
    "bem",
    "claro",
    "certo",
    "show",
    "nossa",
    "ah",
    "eita",
    "obrigado",
    "obrigada",
    "tranquilo",
];

fn casual(text: &str, language: Option<Language>) -> String {
    let mut message = fix_spacing_before_punctuation(text);
    let interjections = match language {
        Some(Language::English) => ENGLISH_INTERJECTIONS,
        Some(Language::Portuguese) => PORTUGUESE_INTERJECTIONS,
        None => &[],
    };
    message = dropping_interjection_commas(&message, interjections);
    message = lowercasing_sentence_starts(&message);
    if language == Some(Language::English) {
        message = recasing_pronoun_i(&message, 'I', 'i');
    }
    // A short message drops its final full stop; a question or an exclamation keeps its mark.
    let chars: Vec<char> = message.chars().collect();
    let sentences = (0..chars.len())
        .filter(|&index| ends_sentence(&chars, index))
        .count();
    if !message.contains('\n')
        && sentences <= 3
        && !message.ends_with("...")
        && matches!(message.chars().last(), Some('.' | '。'))
    {
        message.pop();
    }
    message.trim().to_owned()
}

/// "Yeah, sounds good. Ok, see you." -> "Yeah sounds good. Ok see you.": an interjection at a
/// sentence start loses its comma.
fn dropping_interjection_commas(text: &str, interjections: &[&str]) -> String {
    if interjections.is_empty() {
        return text.to_owned();
    }
    let mut words: Vec<String> = text.split(' ').map(str::to_owned).collect();
    let mut at_start = true;
    for index in 0..words.len() {
        let word = words[index].clone();
        if at_start
            && index + 1 < words.len()
            && let Some(bare) = word.strip_suffix(',')
            && interjections.contains(&bare.to_lowercase().as_str())
        {
            words[index].pop();
        }
        let mut chars: Vec<char> = word.chars().collect();
        let last = chars.len().checked_sub(1);
        chars.push(' ');
        at_start = word.contains('\n') || last.is_some_and(|last| ends_sentence(&chars, last));
    }
    words.join(" ")
}

#[cfg(test)]
mod tests;
