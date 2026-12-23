//! Finds card numbers, personal documents, e-mails, phone numbers and passwords in text and
//! replaces them by labels such as `[CARD 1]`, so the text can be sent to an online service, and
//! puts the values back in the answer. Checksums (Luhn, CPF, CNPJ, IBAN) and the words around a
//! number decide; numbers are also found as they are dictated or transcribed in Portuguese and
//! English ("quatro um um um…", "4 1 1 1"). No detector is perfect: it misses values it doesn't
//! know and sometimes labels a number that wasn't private, which restoring puts back.

mod checksum;
mod detect;
mod numbers;
mod secrets;

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

/// What a person chooses to hide.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Card numbers, security codes and IBANs.
    Cards,
    /// CPF, CNPJ, RG, passports, SSN and other numbered documents.
    Documents,
    Emails,
    Phones,
    /// Passwords, PINs, API keys and tokens.
    Secrets,
}

/// The app's setting that holds the chosen kinds, as the text of a JSON array.
pub const SETTING: &str = "privacy_redact_kinds";
/// The kinds hidden until the person chooses: `apps/desktop/src/settings/schema.ts` has the same.
pub const DEFAULT_KINDS: [Kind; 3] = [Kind::Cards, Kind::Documents, Kind::Secrets];

/// The kinds a stored setting asks for. One that can't be read is an error: the caller must then
/// not send, rather than send everything.
pub fn kinds_from_setting(value: Option<&str>) -> Result<Vec<Kind>, String> {
    match value {
        None => Ok(DEFAULT_KINDS.to_vec()),
        Some(text) => serde_json::from_str(text)
            .map_err(|error| format!("the setting for hiding private data can't be read: {error}")),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Label {
    Card,
    CardCode,
    Iban,
    Cpf,
    Cnpj,
    Rg,
    Passport,
    Ssn,
    Id,
    Email,
    Phone,
    Secret,
}

impl Label {
    fn name(self) -> &'static str {
        match self {
            Self::Card => "CARD",
            Self::CardCode => "CARD CODE",
            Self::Iban => "IBAN",
            Self::Cpf => "CPF",
            Self::Cnpj => "CNPJ",
            Self::Rg => "RG",
            Self::Passport => "PASSPORT",
            Self::Ssn => "SSN",
            Self::Id => "ID",
            Self::Email => "EMAIL",
            Self::Phone => "PHONE",
            Self::Secret => "SECRET",
        }
    }
}

/// A value found in a text, by its byte range there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Found {
    pub start: usize,
    pub end: usize,
    pub label: Label,
    /// What makes two mentions the same value, such as the digits alone.
    pub key: String,
    /// What the label is replaced by later: the text itself, or the digits of a number said in
    /// words.
    pub value: String,
}

/// A label and the value it stands for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Replacement {
    pub label: String,
    pub value: String,
}

static LABEL: LazyLock<Regex> = LazyLock::new(|| {
    // Models escape brackets in Markdown and sometimes change the case or the space.
    Regex::new(r"(?i)\\?\[(CARD[ _]CODE|CARD|IBAN|CPF|CNPJ|RG|PASSPORT|SSN|ID|EMAIL|PHONE|SECRET)[ _-]?(\d{1,5})\\?\]").unwrap()
});

fn normal_label(name: &str, number: &str) -> String {
    format!("[{} {number}]", name.to_uppercase().replace('_', " "))
}

/// Labels values and puts them back. The same value keeps its label for as long as this lives.
#[derive(Debug, Clone, Default)]
pub struct Redactor {
    kinds: Vec<Kind>,
    by_value: HashMap<(Label, String), String>,
    by_label: HashMap<String, String>,
    order: Vec<String>,
    next: HashMap<Label, u32>,
    before_first: u32,
    taken: HashSet<String>,
}

impl Redactor {
    pub fn new(kinds: impl IntoIterator<Item = Kind>) -> Self {
        Self {
            kinds: kinds.into_iter().collect(),
            ..Self::default()
        }
    }

    /// Numbers the labels of each kind from `first`. A redactor whose labels outlive it, as in the
    /// conversation of an agent that starts again, takes a first number of its own, so an old
    /// label is unknown to the next one instead of standing for another value.
    pub fn numbered_from(mut self, first: u32) -> Self {
        self.before_first = first.saturating_sub(1);
        self
    }

    /// Changes what is hidden from now on; labels already given keep their values.
    pub fn set_kinds(&mut self, kinds: impl IntoIterator<Item = Kind>) {
        self.kinds = kinds.into_iter().collect();
    }

    /// Keeps the labels written in `text` from being given to a value, so putting values back
    /// never changes words that were there already. Call it with every text before redacting any.
    pub fn reserve(&mut self, text: &str) {
        for found in LABEL.captures_iter(text) {
            let label = normal_label(&found[1], &found[2]);
            if !self.by_label.contains_key(&label) {
                self.taken.insert(label);
            }
        }
    }

    pub fn redact(&mut self, text: &str) -> String {
        if self.kinds.is_empty() {
            return text.to_string();
        }
        self.reserve(text);
        let mut out = String::with_capacity(text.len());
        let mut at = 0;
        for found in detect::find(text, &self.kinds) {
            out.push_str(&text[at..found.start]);
            at = found.end;
            out.push_str(&self.label(found));
        }
        out.push_str(&text[at..]);
        out
    }

    fn label(&mut self, found: Found) -> String {
        let key = (found.label, found.key);
        if let Some(label) = self.by_value.get(&key) {
            return label.clone();
        }
        let next = self.next.entry(found.label).or_insert(self.before_first);
        let label = loop {
            *next += 1;
            let label = format!("[{} {next}]", found.label.name());
            if !self.taken.contains(&label) {
                break label;
            }
        };
        self.by_value.insert(key, label.clone());
        self.by_label.insert(label.clone(), found.value);
        self.order.push(label.clone());
        label
    }

    /// Every string inside a JSON value, not its keys. A string that itself holds a JSON object
    /// or array is read as one, so its quotes stay valid. The words of a transcript are read
    /// together, since a number is often said over several.
    pub fn redact_json(&mut self, value: &mut serde_json::Value) {
        self.redact_json_after(value, &[]);
    }

    /// As [`Self::redact_json`], for an answer to a request in which the labels of `put_back`
    /// were replaced by their values: a value that comes back is hidden also where nothing
    /// around it says what it is.
    pub fn redact_json_after(&mut self, value: &mut serde_json::Value, put_back: &[Replacement]) {
        each_text(value, &mut |mut texts| {
            for text in &mut texts {
                hide(text, put_back);
            }
            match texts.as_mut_slice() {
                [text] => **text = self.redact(text),
                words => self.redact_words(words),
            }
        });
    }

    /// Labels what is found in the words read one after another. The first word of a value gets
    /// its label and the others are left empty.
    fn redact_words(&mut self, words: &mut [&mut String]) {
        if self.kinds.is_empty() {
            return;
        }
        let mut text = String::new();
        let mut places = Vec::with_capacity(words.len());
        for word in words.iter() {
            if !text.is_empty() {
                text.push(' ');
            }
            let start = text.len();
            text.push_str(word.trim());
            places.push(start..text.len());
        }
        self.reserve(&text);
        let found: Vec<_> = detect::find(&text, &self.kinds)
            .into_iter()
            .map(|found| (found.start..found.end, self.label(found)))
            .collect();
        let mut first = 0;
        for (word, place) in words.iter_mut().zip(places) {
            while found
                .get(first)
                .is_some_and(|(at, _)| at.end <= place.start)
            {
                first += 1;
            }
            let mut out = String::new();
            let mut at = place.start;
            let mut changed = false;
            for (hidden, label) in found[first..]
                .iter()
                .take_while(|(hidden, _)| hidden.start < place.end)
            {
                changed = true;
                if hidden.start >= place.start {
                    out.push_str(&text[at..hidden.start]);
                    out.push_str(label);
                }
                at = hidden.end.min(place.end);
            }
            if changed {
                out.push_str(&text[at..place.end]);
                let before = word.len() - word.trim_start().len();
                word.truncate(before);
                word.push_str(&out);
            }
        }
    }

    /// Puts back the values of the labels this gave; any other label stays as written.
    pub fn restore(&self, text: &str) -> String {
        if self.by_label.is_empty() {
            return text.to_string();
        }
        LABEL
            .replace_all(text, |found: &regex::Captures| {
                self.by_label
                    .get(&normal_label(&found[1], &found[2]))
                    .cloned()
                    .unwrap_or_else(|| found[0].to_string())
            })
            .into_owned()
    }

    pub fn restore_json(&self, value: &mut serde_json::Value) {
        each_text(value, &mut |texts| {
            for text in texts {
                *text = self.restore(text);
            }
        });
    }

    /// The labels this gave that `text` has, with their values.
    pub fn labels_in(&self, text: &str) -> Vec<Replacement> {
        let mut found: Vec<Replacement> = Vec::new();
        for label in LABEL.captures_iter(text) {
            let label = normal_label(&label[1], &label[2]);
            if let Some(value) = self.by_label.get(&label)
                && found.iter().all(|known| known.label != label)
            {
                found.push(Replacement {
                    label,
                    value: value.clone(),
                });
            }
        }
        found
    }

    /// A label in `text` that neither this gave nor any text it read has, such as one given
    /// before it was made. `None` while nothing is hidden.
    pub fn unknown_label(&self, text: &str) -> Option<String> {
        if self.kinds.is_empty() {
            return None;
        }
        LABEL
            .captures_iter(text)
            .map(|found| normal_label(&found[1], &found[2]))
            .find(|label| !self.by_label.contains_key(label) && !self.taken.contains(label))
    }

    /// The labels given so far, in order.
    pub fn replacements(&self) -> Vec<Replacement> {
        self.order
            .iter()
            .map(|label| Replacement {
                label: label.clone(),
                value: self.by_label[label].clone(),
            })
            .collect()
    }
}

/// Replaces the values of `put_back` by their labels where they stand on their own, and not
/// inside an id or a longer word.
fn hide(text: &mut String, put_back: &[Replacement]) {
    let joins = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_');
    for Replacement { label, value } in put_back {
        if value.is_empty() || !text.contains(value.as_str()) {
            continue;
        }
        let mut out = String::with_capacity(text.len());
        let mut at = 0;
        for (start, _) in text.match_indices(value.as_str()) {
            let end = start + value.len();
            let whole = !text[..start].ends_with(joins) && !text[end..].starts_with(joins);
            if whole && start >= at {
                out.push_str(&text[at..start]);
                out.push_str(label);
                at = end;
            }
        }
        out.push_str(&text[at..]);
        *text = out;
    }
}

/// Hands each string inside `value` to `change`, and the texts of a transcript's words together.
fn each_text(value: &mut serde_json::Value, change: &mut impl FnMut(Vec<&mut String>)) {
    use serde_json::Value;
    match value {
        Value::String(text) => {
            let trimmed = text.trim_start();
            if (trimmed.starts_with('{') || trimmed.starts_with('['))
                && let Ok(mut inner @ (Value::Object(_) | Value::Array(_))) =
                    serde_json::from_str::<Value>(text)
            {
                let before = inner.clone();
                each_text(&mut inner, change);
                if inner != before {
                    *text = inner.to_string();
                }
            } else {
                change(vec![text]);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| each_text(item, change)),
        Value::Object(entries) => {
            for (key, entry) in entries {
                match entry {
                    Value::Array(words) if key == "words" && words.iter().all(is_word) => {
                        for word in words.iter_mut().filter_map(Value::as_object_mut) {
                            for (key, entry) in word {
                                if key != "text" {
                                    each_text(entry, change);
                                }
                            }
                        }
                        let texts: Vec<&mut String> = words
                            .iter_mut()
                            .filter_map(|word| match word.get_mut("text") {
                                Some(Value::String(text)) => Some(text),
                                _ => None,
                            })
                            .collect();
                        if !texts.is_empty() {
                            change(texts);
                        }
                    }
                    entry => each_text(entry, change),
                }
            }
        }
        _ => {}
    }
}

fn is_word(value: &serde_json::Value) -> bool {
    value.get("text").is_some_and(serde_json::Value::is_string)
}

/// The texts of one request with the values replaced, each value under one label in all of them.
pub fn redact_all(texts: &[String], kinds: &[Kind]) -> (Vec<String>, Vec<Replacement>) {
    let mut redactor = Redactor::new(kinds.iter().copied());
    for text in texts {
        redactor.reserve(text);
    }
    let texts = texts
        .iter()
        .map(|text| {
            let mut value = serde_json::Value::String(text.clone());
            redactor.redact_json(&mut value);
            match value {
                serde_json::Value::String(text) => text,
                other => other.to_string(),
            }
        })
        .collect();
    (texts, redactor.replacements())
}

#[cfg(test)]
mod tests;
