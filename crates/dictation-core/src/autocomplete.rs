//! Autocomplete: when to ask a local model for the words that may follow what is being typed,
//! what to ask it, and what of its answer is worth showing. The caller reads the field and the
//! clock, runs the model and draws the suggestion.
//!
//! The text itself is the prompt: a model continues it with the right spaces, also from the
//! middle of a word, where an instruction would get an answer instead.

use crate::corrections::FieldText;

/// How long typing pauses before the model is asked.
const PAUSE_MS: u64 = 350;
/// Too little text before the caret says nothing about what follows.
const SHORTEST_TEXT: usize = 10;
/// The most text before the caret the model reads.
const PROMPT_CHARS: usize = 2_000;
/// The prompt's start moves in steps this long, so the model keeps what it already read of it
/// while the text grows.
const PROMPT_STEP: usize = 500;
/// The most text around the field the model reads.
const SURROUNDINGS_CHARS: usize = 1_200;
/// A change longer than this between two reads isn't typing, nor a suggestion taken.
const LONGEST_TYPED: usize = 120;

/// The field as read now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TypedField {
    pub text: FieldText,
    /// Where the caret is in the whole field.
    pub caret: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Autocomplete {
    /// Leave things as they are.
    Keep,
    /// Show this suggestion, what is left of one being typed along.
    Show(String),
    /// Nothing fits the field now: hide the suggestion and drop a question under way.
    Clear,
    /// Hide the suggestion and ask for the words after this field's caret.
    Ask,
}

/// Follows one person's typing. Each question is about the last field observed; an answer that
/// arrives after the field changed is dropped by [`Typing::suggest`].
#[derive(Debug, Default)]
pub struct Typing {
    field: Option<TypedField>,
    changed_at: u64,
    /// The last change was typing at the caret, not yet asked about.
    waiting: bool,
    suggestion: Option<String>,
}

impl Typing {
    /// Takes the focused field, or `None` where there is none to complete.
    pub fn observe(&mut self, now_ms: u64, field: Option<TypedField>) -> Autocomplete {
        if field == self.field {
            if self.waiting && now_ms.saturating_sub(self.changed_at) >= PAUSE_MS {
                self.waiting = false;
                return match &self.field {
                    Some(field) if completable(&field.text) => Autocomplete::Ask,
                    _ => Autocomplete::Clear,
                };
            }
            return Autocomplete::Keep;
        }
        let typed = match (&self.field, &field) {
            (Some(before), Some(after)) => typed_between(before, after),
            _ => None,
        };
        let left = typed.as_ref().and_then(|typed| {
            self.suggestion
                .as_ref()?
                .strip_prefix(typed.as_str())
                .filter(|left| !left.is_empty())
                .map(str::to_owned)
        });
        self.field = field;
        self.changed_at = now_ms;
        self.waiting = typed.is_some() && left.is_none();
        self.suggestion = left.clone();
        left.map_or(Autocomplete::Clear, Autocomplete::Show)
    }

    pub fn field(&self) -> Option<&TypedField> {
        self.field.as_ref()
    }

    /// Takes the model's answer for `asked`; returns what to show if the field is still that.
    pub fn suggest(&mut self, asked: &TypedField, answer: &str, cut_off: bool) -> Option<String> {
        if self.field.as_ref() != Some(asked) {
            return None;
        }
        self.suggestion = clean(answer, cut_off, &asked.text);
        self.suggestion.clone()
    }

    /// The suggestion to insert, which counts as typed: the words after it are asked for next.
    pub fn accept(&mut self) -> Option<(TypedField, String)> {
        let suggestion = self.suggestion.take()?;
        Some((self.field.clone()?, suggestion))
    }
}

/// What was typed at the caret between two reads of one field; `None` for anything else, such
/// as deleting, moving the caret, pasting or going to another field.
fn typed_between(before: &TypedField, after: &TypedField) -> Option<String> {
    let (before, after) = (&before.text, &after.text);
    if !before.selected.is_empty() || !after.selected.is_empty() {
        return None;
    }
    after
        .before
        .char_indices()
        .rev()
        .take(LONGEST_TYPED)
        .map(|(index, _)| after.before.split_at(index))
        .find(|(kept, _)| {
            // Of a long field only the text near the caret is read, so its start moves along.
            *kept == before.before || (kept.len() >= PROMPT_CHARS && before.before.ends_with(kept))
        })
        .map(|(_, typed)| typed.to_owned())
}

/// Whether the words after the caret can be suggested: enough was written, and the caret isn't
/// inside a word or before a selection.
fn completable(text: &FieldText) -> bool {
    text.selected.is_empty()
        && text.before.trim().chars().count() >= SHORTEST_TEXT
        && !text
            .after
            .chars()
            .next()
            .is_some_and(|next| next.is_alphanumeric())
}

/// The text the model continues: what is around the field, then the text before the caret.
pub fn autocomplete_prompt(field: &TypedField, surroundings: Option<&str>) -> String {
    let count = field.text.before.chars().count();
    let first = field.caret.saturating_sub(count);
    // Counted from the field's own start, so it doesn't move with every letter.
    let start = field
        .caret
        .saturating_sub(PROMPT_CHARS)
        .div_ceil(PROMPT_STEP)
        * PROMPT_STEP;
    let before: String = field
        .text
        .before
        .chars()
        .skip(start.saturating_sub(first))
        .collect();
    let around: Option<String> = surroundings
        .map(str::trim)
        .filter(|around| !around.is_empty())
        .map(|around| around.chars().take(SURROUNDINGS_CHARS).collect());
    match around {
        Some(around) => format!("{around}\n\n---\n\n{before}"),
        None => before,
    }
}

/// The part of `answer` worth showing after the caret: one line, whole words, something with a
/// letter or digit, and nothing the text already says.
fn clean(answer: &str, cut_off: bool, text: &FieldText) -> Option<String> {
    // Some servers write a model's control tokens out.
    let answer = answer.split("<|").next().unwrap_or_default();
    let (mut line, whole) = match answer.split_once(['\n', '\r']) {
        Some((line, _)) => (line, true),
        None => (answer, !cut_off),
    };
    if !whole {
        // The limit fell inside the last word, or right after it: which one can't be told.
        line = &line[..line.trim_end().rfind(char::is_whitespace)?];
    }
    if text.before.ends_with(char::is_whitespace) {
        line = line.trim_start();
    }
    let line = without_repeated_end(line.trim_end(), &text.after);
    if !line.chars().any(char::is_alphanumeric) {
        return None;
    }
    // A small model may go round in circles.
    let said = line.trim();
    if said.split_whitespace().count() >= 3 && text.before.contains(said) {
        return None;
    }
    Some(line.to_owned())
}

/// `line` without an end that repeats how `after` starts.
fn without_repeated_end<'a>(line: &'a str, after: &str) -> &'a str {
    let after = after.trim_start();
    line.char_indices()
        .map(|(index, _)| index)
        .find(|index| {
            let end = line[*index..].trim_start();
            end.chars().count() >= 3 && after.starts_with(end)
        })
        .map_or(line, |index| line[..index].trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(before: &str, after: &str) -> TypedField {
        TypedField {
            text: FieldText {
                before: before.into(),
                selected: String::new(),
                after: after.into(),
            },
            caret: before.chars().count(),
        }
    }

    /// Types `texts` 100 ms apart and returns the last answer, then the one after a pause.
    fn typing(typing: &mut Typing, texts: &[&str]) -> (Autocomplete, Autocomplete) {
        let mut last = Autocomplete::Keep;
        for (index, text) in texts.iter().enumerate() {
            last = typing.observe(index as u64 * 100, Some(field(text, "")));
        }
        let rest = Some(field(texts[texts.len() - 1], ""));
        (last, typing.observe(10_000, rest))
    }

    #[test]
    fn asks_once_after_typing_pauses_and_never_for_a_field_only_visited() {
        let mut state = Typing::default();
        let long = ["See you at the off", "See you at the offi"];
        assert_eq!(typing(&mut state, &long).1, Autocomplete::Ask);
        assert_eq!(
            state.observe(20_000, Some(field(long[1], ""))),
            Autocomplete::Keep
        );
        // Another field, then deleting in it.
        for texts in [
            &["Some other field with text"][..],
            &["Dear all, thanks", "Dear all, than"],
        ] {
            assert_eq!(typing(&mut Typing::default(), texts).1, Autocomplete::Keep);
        }
        // Too short, and in the middle of a word.
        assert_eq!(
            typing(&mut Typing::default(), &["Hell", "Hello"]).1,
            Autocomplete::Clear
        );
        let mut inside = Typing::default();
        inside.observe(0, Some(field("The meeting is o", "n Friday")));
        inside.observe(1, Some(field("The meeting is oo", "n Friday")));
        assert_eq!(
            inside.observe(999, Some(field("The meeting is oo", "n Friday"))),
            Autocomplete::Clear
        );
    }

    #[test]
    fn typing_along_keeps_the_suggestion_and_anything_else_drops_it() {
        let mut state = Typing::default();
        typing(&mut state, &["See you at the off", "See you at the offi"]);
        let asked = state.field().unwrap().clone();
        assert_eq!(
            state.suggest(&asked, "ce tomorrow", false).as_deref(),
            Some("ce tomorrow")
        );
        assert_eq!(
            state.observe(1, Some(field("See you at the offic", ""))),
            Autocomplete::Show("e tomorrow".into())
        );
        assert_eq!(state.suggest(&asked, "late", false), None);
        assert_eq!(state.accept().unwrap().1, "e tomorrow");
        assert_eq!(state.accept(), None);
        typing(&mut state, &["See you at the off", "See you at the offi"]);
        state.suggest(&asked, "ce tomorrow", false);
        assert_eq!(
            state.observe(1, Some(field("See you at the offix", ""))),
            Autocomplete::Clear
        );
    }

    #[test]
    fn an_answer_is_cut_to_whole_new_words_on_one_line() {
        for (before, after, answer, cut_off, shown) in [
            (
                "I will send",
                "",
                " the report toda",
                true,
                Some(" the report"),
            ),
            (
                "I will send ",
                "",
                " the report\nBest",
                true,
                Some("the report"),
            ),
            ("I will send", "", "\n\nBest", false, None),
            ("I will send", "", "...", false, None),
            (
                "Meet me",
                " on Friday.",
                " there on Friday.",
                false,
                Some(" there"),
            ),
            (
                "we ship it now and we ship it",
                "",
                " now and we ship it",
                false,
                None,
            ),
            ("I will send", "", " it<|im_end|>", false, Some(" it")),
        ] {
            assert_eq!(
                clean(answer, cut_off, &field(before, after).text).as_deref(),
                shown,
                "{answer:?}"
            );
        }
    }

    #[test]
    fn the_prompts_start_stays_put_while_the_text_grows() {
        let text = "0123456789".repeat(230);
        let first = autocomplete_prompt(&field(&text, ""), None);
        assert!(first.chars().count() <= PROMPT_CHARS);
        let next = autocomplete_prompt(&field(&format!("{text}ab"), ""), None);
        assert_eq!(next, format!("{first}ab"));
        assert_eq!(
            autocomplete_prompt(&field("Hello th", ""), Some(" Chat with Ana ")),
            "Chat with Ana\n\n---\n\nHello th"
        );
    }
}
