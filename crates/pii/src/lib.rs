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
    taken: HashSet<String>,
}

impl Redactor {
    pub fn new(kinds: impl IntoIterator<Item = Kind>) -> Self {
        Self {
            kinds: kinds.into_iter().collect(),
            ..Self::default()
        }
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
        let next = self.next.entry(found.label).or_insert(0);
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
    /// or array is read as one, so its quotes stay valid.
    pub fn redact_json(&mut self, value: &mut serde_json::Value) {
        each_string(value, &mut |text| self.redact(text));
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
        each_string(value, &mut |text| self.restore(text));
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

fn each_string(value: &mut serde_json::Value, change: &mut impl FnMut(&str) -> String) {
    use serde_json::Value;
    match value {
        Value::String(text) => {
            let trimmed = text.trim_start();
            if (trimmed.starts_with('{') || trimmed.starts_with('['))
                && let Ok(mut inner @ (Value::Object(_) | Value::Array(_))) =
                    serde_json::from_str::<Value>(text)
            {
                let before = inner.clone();
                each_string(&mut inner, change);
                if inner != before {
                    *text = inner.to_string();
                }
            } else {
                *text = change(text);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| each_string(item, change)),
        Value::Object(entries) => entries
            .values_mut()
            .for_each(|entry| each_string(entry, change)),
        _ => {}
    }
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
