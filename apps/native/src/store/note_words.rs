//! What a note says that a model may hear: its tags, the names in it, the words
//! it repeats, and where the people of the meeting work.

use std::{collections::HashMap, sync::LazyLock};

use regex::Regex;

/// Mail providers, whose domain says nothing about where someone works.
const PERSONAL_MAIL: [&str; 25] = [
    "gmail",
    "googlemail",
    "outlook",
    "hotmail",
    "live",
    "msn",
    "yahoo",
    "icloud",
    "me",
    "mac",
    "aol",
    "proton",
    "protonmail",
    "pm",
    "gmx",
    "zoho",
    "yandex",
    "mail",
    "fastmail",
    "hey",
    "tutanota",
    "uol",
    "bol",
    "terra",
    "ig",
];

/// Shorter words, unless they are names, are seldom worth telling.
const LONG_WORD: usize = 6;

static NOT_SAID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)```.*?```|`[^`]+`|https?://\S+").expect("a valid pattern"));
static TAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"#([\p{L}\p{N}_]+)").expect("a valid pattern"));

/// `ana@acme.com.br` works at Acme.
pub(super) fn company_of(email: &str) -> Option<String> {
    let (_, domain) = email.trim().split_once('@')?;
    let domain = domain.to_lowercase();
    let labels: Vec<&str> = domain.split('.').filter(|it| !it.is_empty()).collect();
    // The label before the public suffix: acme.com, acme.com.br, acme.co.uk.
    let suffix = match labels[..] {
        [_, .., second, _] if labels.len() > 2 && second.len() <= 3 => 2,
        _ => 1,
    };
    let name = labels.get(labels.len().checked_sub(1 + suffix)?)?;
    if PERSONAL_MAIL.contains(name) {
        return None;
    }
    let mut letters = name.chars();
    let first = letters.next()?;
    Some(first.to_uppercase().chain(letters).collect())
}

/// The tags, the names and then the long words that come up more than once.
pub(super) fn words_of(markdown: &str) -> Vec<String> {
    let text = NOT_SAID.replace_all(markdown, " ");
    let mut found: Vec<String> = TAG
        .captures_iter(&text)
        .map(|it| it[1].to_owned())
        .collect();
    let mut repeated: Vec<(String, usize)> = Vec::new();
    let mut places: HashMap<String, usize> = HashMap::new();
    for sentence in text.split(['\n', '.', '!', '?', ':', ';', ',', '(', ')', '|', '"']) {
        let mut name: Vec<&str> = Vec::new();
        let words = sentence
            .split_whitespace()
            .map(|word| word.trim_matches(|letter: char| !letter.is_alphanumeric()));
        for (index, word) in words
            .filter(|word| !word.is_empty())
            .chain([""])
            .enumerate()
        {
            // The first word of a sentence always begins like a name, so it is
            // one only when something else says so.
            let odd = word
                .chars()
                .skip(1)
                .any(|it| it.is_uppercase() || it.is_numeric())
                && word.chars().any(char::is_alphabetic);
            let named = word.starts_with(char::is_uppercase) && index > 0;
            if odd || named {
                name.push(word);
                continue;
            }
            if !name.is_empty() {
                found.push(std::mem::take(&mut name).join(" "));
            }
            if word.chars().count() >= LONG_WORD && word.chars().all(char::is_alphabetic) {
                let place = *places.entry(word.to_lowercase()).or_insert_with(|| {
                    repeated.push((word.to_owned(), 0));
                    repeated.len() - 1
                });
                repeated[place].1 += 1;
            }
        }
    }
    repeated.retain(|(_, times)| *times > 1);
    repeated.sort_by_key(|(_, times)| std::cmp::Reverse(*times));
    found.extend(repeated.into_iter().map(|(word, _)| word));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_someone_works_comes_from_a_work_email() {
        assert_eq!(company_of("ana@acme.com.br").as_deref(), Some("Acme"));
        assert_eq!(company_of("ana@mail.acme.com").as_deref(), Some("Acme"));
        assert_eq!(company_of("ana@acme.io").as_deref(), Some("Acme"));
        assert_eq!(company_of("ana@gmail.com"), None);
        assert_eq!(company_of("ana@localhost"), None);
        assert_eq!(company_of("ana"), None);
    }

    #[test]
    fn a_note_gives_its_tags_names_and_repeated_words() {
        let note = "# Plano do orçamento\n\nFalar com a Ana Lima do projeto Aurora, #lançamento.\n\
            - O orçamento vai para o GitHub em `let segredo = 1`.\n- iPhone 17 https://example.com/Coisa";
        assert_eq!(
            words_of(note),
            [
                "lançamento",
                "Ana Lima",
                "Aurora",
                "GitHub",
                "iPhone",
                "orçamento"
            ]
        );
        assert!(words_of("").is_empty());
    }
}
