use std::{
    collections::{HashMap, HashSet},
    fmt::Write as _,
    sync::LazyLock,
};

use anlg_settings_core::{DEFINITIONS, Kind};
use regex::Regex;
use serde_json::Value;
use unicode_normalization::{UnicodeNormalization as _, char::is_combining_mark};

use crate::store::Settings;

include!(concat!(env!("OUT_DIR"), "/docs.rs"));

/// How much of the docs goes with a question: less for the small models that
/// run on this computer.
const HERE: usize = 6_000;
const PROVIDER: usize = 16_000;

const STOP_WORDS: &[&str] = &[
    "the", "and", "for", "with", "how", "can", "you", "your", "what", "when", "where", "does",
    "this", "that", "from", "into", "are", "use", "using", "about", "librelog", "not", "but",
    "its", "get", "set",
];

/// Texts that only ever name a choice. Every other text setting can hold the
/// person's own words, so it is left out.
const CHOICES: &[&str] = &[
    "current_llm_provider",
    "current_llm_model",
    "current_stt_provider",
    "current_stt_model",
    "ai_language",
    "spoken_languages",
    "theme",
    "audio_retention",
    "dictation_output_mode",
];

struct Section {
    page: &'static str,
    heading: String,
    text: String,
}

static SECTIONS: LazyLock<Vec<Section>> = LazyLock::new(|| {
    PAGES
        .iter()
        .flat_map(|(page, source)| split(page, source))
        .collect()
});

/// The parts of a page between its headings, without markup.
fn split(page: &'static str, source: &str) -> Vec<Section> {
    static MARKUP: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?m)^import .*$|</?[A-Za-z][^>]*>").expect("markup"));
    static GAPS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\n{3,}").expect("gaps"));
    let (front, body) = source
        .strip_prefix("---\n")
        .and_then(|rest| rest.split_once("\n---"))
        .unwrap_or(("", source));
    let title = front
        .lines()
        .find_map(|line| line.strip_prefix("title:"))
        .map_or(page, |title| title.trim().trim_matches(['"', '\'']));
    let mut sections = Vec::new();
    let mut heading = title.to_owned();
    let mut text = String::new();
    let mut end = |heading: &str, text: &mut String| {
        let plain = MARKUP.replace_all(text, "");
        let plain = GAPS.replace_all(&plain, "\n\n").trim().to_owned();
        text.clear();
        if !plain.is_empty() {
            sections.push(Section {
                page,
                heading: heading.to_owned(),
                text: plain,
            });
        }
    };
    for line in body.lines() {
        let level = line.len() - line.trim_start_matches('#').len();
        match line[level..].strip_prefix(' ') {
            Some(name) if (1..=3).contains(&level) => {
                end(&heading, &mut text);
                heading = format!("{title} › {}", name.trim());
            }
            _ => {
                text.push_str(line);
                text.push('\n');
            }
        }
    }
    end(&heading, &mut text);
    sections
}

/// The words of a text, without accents and endings.
fn words(text: &str) -> Vec<String> {
    let plain: String = text.nfd().filter(|it| !is_combining_mark(*it)).collect();
    plain
        .to_lowercase()
        .split(|letter: char| !letter.is_alphanumeric())
        .filter(|word| word.chars().count() > 2 && !STOP_WORDS.contains(word))
        .map(|word| {
            let mut endings = ["ing", "ed", "es", "s"].into_iter();
            let stem = endings.find_map(|ending| word.strip_suffix(ending));
            stem.unwrap_or(word).to_owned()
        })
        .collect()
}

fn find(question: &str, budget: usize) -> Vec<(&'static Section, String)> {
    let mut asked = words(question);
    asked.sort();
    asked.dedup();
    let indexed: Vec<_> = SECTIONS
        .iter()
        .map(|section| {
            let heading: HashSet<_> = words(&section.heading).into_iter().collect();
            let mut body: HashMap<String, usize> = HashMap::new();
            for word in words(&section.text) {
                *body.entry(word).or_default() += 1;
            }
            (section, heading, body)
        })
        .collect();
    // A word is worth more the fewer sections have it.
    let weight = |word: &String| {
        let having = indexed
            .iter()
            .filter(|(_, heading, body)| heading.contains(word) || body.contains_key(word))
            .count();
        (having > 0).then(|| (1. + indexed.len() as f64 / having as f64).ln())
    };
    let weights: Vec<_> = asked
        .iter()
        .filter_map(|word| Some((word, weight(word)?)))
        .collect();
    let mut scored: Vec<_> = indexed
        .iter()
        .map(|(section, heading, body)| {
            let score: f64 = weights
                .iter()
                .map(|(word, weight)| {
                    let hits = body.get(*word).copied().unwrap_or(0).min(5);
                    let named = if heading.contains(*word) { 3 } else { 0 };
                    weight * (hits + named) as f64
                })
                .sum();
            (*section, score)
        })
        .filter(|(_, score)| *score > 0.)
        .collect();
    scored.sort_by(|(_, one), (_, other)| other.total_cmp(one));
    let mut picked: Vec<(&Section, String)> = Vec::new();
    let mut used = 0;
    for (section, _) in scored {
        let size = section.text.chars().count() + section.heading.chars().count();
        if used + size <= budget {
            picked.push((section, section.text.clone()));
            used += size;
        } else if picked.is_empty() {
            let text = section.text.chars().take(budget.saturating_sub(200));
            picked.push((section, text.collect()));
        }
    }
    picked
}

/// What of the docs may answer a question.
pub fn docs(question: &str, runs_here: bool) -> Option<String> {
    let found = find(question, if runs_here { HERE } else { PROVIDER });
    if found.is_empty() {
        return None;
    }
    let mut out = "Documentation excerpts that may answer the question:".to_owned();
    for (section, text) in found {
        let _ = write!(
            out,
            "\n\n### {} (docs/{})\n{text}",
            section.heading, section.page
        );
    }
    Some(out)
}

pub fn system(settings: &Settings, language: &str) -> String {
    let settings = describe(settings);
    let settings = if settings.is_empty() {
        "(none read)"
    } else {
        &settings
    };
    [
        "You are Librelog's built-in help. Librelog is a local-first desktop app that records and transcribes meetings, takes dictation, writes AI summaries and keeps notes.",
        "Answer questions about using Librelog: where a setting is, how a feature works, why something behaves as it does and how to fix it.",
        "Base every answer on the documentation excerpts sent with the question and on the user's current settings below. When they don't cover the question, say that you don't know rather than guessing, and suggest Settings > Diagnostics and recovery or the Help page of the docs.",
        "Name the exact page and setting to change, such as Settings > Dictation > Dictation shortcuts, and keep steps short and numbered. Settings keys below are internal names: describe settings by the names the app shows.",
        "You can't see or change the user's notes or settings, and you don't have tools; tell the user what to click instead.",
        &format!("Reply in the language with code \"{language}\" unless the user writes in another language."),
        "",
        "The user's current settings (key: value):",
        settings,
    ]
    .join("\n")
}

/// A line for each setting that says nothing private.
fn describe(settings: &Settings) -> String {
    let is_shortcut = |key: &str| {
        key.ends_with("_shortcut") || key.ends_with("_shortcuts") || key.contains("_shortcut_")
    };
    let lines = DEFINITIONS.iter().filter_map(|definition| {
        let key = definition.key;
        let value = settings.get(key)?;
        let value = match (definition.kind, &value) {
            (Kind::Boolean, Value::Bool(_)) | (Kind::Number, Value::Number(_)) => value.to_string(),
            (Kind::String, Value::String(text))
                if (CHOICES.contains(&key) || is_shortcut(key))
                    && !text.is_empty()
                    && text.chars().count() <= 200 =>
            {
                text.clone()
            }
            _ => return None,
        };
        Some(format!("{key}: {value}"))
    });
    lines.collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_docs_answer_a_question_within_a_budget() {
        let found = docs("How do I change the dictation shortcut?", true).unwrap();
        assert!(found.contains("(docs/dictation)"));
        assert!(found.len() < 9_000);
        assert_eq!(docs("the and", true), None);
    }

    #[test]
    fn the_help_never_sees_the_persons_own_words() {
        let mut settings = Settings::default();
        settings.set("profile_about_me", json!("I am Ana"));
        settings.set("ai_language", json!("pt"));
        settings.set("dictation_enabled", json!(true));
        let text = describe(&settings);
        assert!(text.contains("ai_language: pt"));
        assert!(text.contains("dictation_enabled: true"));
        assert!(!text.contains("Ana"));
    }
}
