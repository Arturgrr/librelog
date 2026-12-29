//! How the models that write are called, as the current app's `model-display.ts`
//! writes them.

use std::sync::LazyLock;

use regex::Regex;

const NAMES: &[(&str, &str)] = &[
    ("qwen3-4b", "Qwen3 4B"),
    ("qwen3-8b", "Qwen3 8B"),
    ("granite-4.0-micro", "Granite 4.0 Micro"),
    ("ministral-3-8b", "Ministral 3 8B"),
    ("ministral-3-3b", "Ministral 3 3B"),
    ("openwhispr-text-edit-0.8b", "OpenWhispr Text Edit 0.8B"),
    ("openwhispr-text-edit-2b", "OpenWhispr Text Edit 2B"),
    ("openwhispr-text-edit-4b", "OpenWhispr Text Edit 4B"),
    ("chat-latest", "Chat Latest"),
    ("gpt-chat-latest", "GPT Chat Latest"),
    ("claude-sonnet-latest", "Claude Sonnet 5"),
    ("claude-sonnet-5", "Claude Sonnet 5"),
];

/// Who some gateways say a model is of, before a dot.
const OWNERS: &[&str] = &[
    "ai21",
    "amazon",
    "anthropic",
    "cohere",
    "deepseek",
    "google",
    "meta",
    "minimax",
    "mistral",
    "moonshot",
    "nvidia",
    "openai",
    "qwen",
    "stability",
    "twelvelabs",
    "writer",
    "xai",
    "zai",
];

/// The families whose version is written with a dot.
const FAMILIES: &[(&str, &str)] = &[
    ("claude-opus-", "Claude Opus"),
    ("claude-sonnet-", "Claude Sonnet"),
    ("claude-haiku-", "Claude Haiku"),
    ("claude-fable-", "Claude Fable"),
    ("gpt-", "GPT"),
    ("gemini-", "Gemini"),
    ("mistral-", "Mistral"),
    ("voxtral-", "Voxtral"),
    ("ministral-", "Ministral"),
    ("magistral-", "Magistral"),
    ("kimi-", "Kimi"),
];

static DATE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"-(?:\d{2}-20\d{2}|20\d{6}|20\d{2}-\d{2}-\d{2}|2\d{3})$").expect("a valid pattern")
});
static VERSION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(\d+) (\d+)\b").expect("a valid pattern"));

/// A model without who it is of: `openai/gpt-5` is `gpt-5`.
pub fn plain_name(id: &str) -> String {
    let id = id.trim().trim_start_matches('~').to_lowercase();
    let name = id.rsplit('/').next().unwrap_or(&id);
    let parts: Vec<_> = name.split('.').collect();
    let owner = parts.iter().position(|part| OWNERS.contains(part));
    match owner {
        Some(at) if at + 1 < parts.len() => parts[at + 1..].join("."),
        _ => name.to_owned(),
    }
}

fn word(word: &str) -> String {
    if matches!(word, "api" | "oss" | "vl" | "llm" | "ai") {
        return word.to_uppercase();
    }
    let mut before = ' ';
    word.chars()
        .map(|letter| {
            let first = !(before.is_alphanumeric() || before == '_');
            before = letter;
            if first {
                letter.to_ascii_uppercase()
            } else {
                letter
            }
        })
        .collect()
}

pub fn text_model_name(model: &str) -> String {
    let name = plain_name(model);
    let name = DATE.replace(&name, "");
    if let Some((_, known)) = NAMES.iter().find(|(id, _)| *id == name) {
        return (*known).to_owned();
    }
    let family = FAMILIES
        .iter()
        .find_map(|(id, family)| Some((name.strip_prefix(id)?, family)));
    match family.filter(|(version, _)| !version.is_empty()) {
        Some((version, family)) => {
            let version = version.replace('-', " ");
            let version = VERSION.replace_all(&version, "$1.$2");
            let words = version.split(' ').filter(|part| *part != "latest");
            let words = words.map(word).collect::<Vec<_>>().join(" ");
            format!("{family} {words}")
        }
        None => {
            let words = name.split(['-', '_', ' ']).map(word);
            words.collect::<Vec<_>>().join(" ")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_is_called_as_in_the_current_app() {
        for (id, name) in [
            ("claude-opus-4-8", "Claude Opus 4.8"),
            ("anthropic/claude-haiku-4.5-20251001", "Claude Haiku 4.5"),
            ("gpt-5.6-sol", "GPT 5.6 Sol"),
            ("gemini-3.8-flash", "Gemini 3.8 Flash"),
            ("us.anthropic.claude-sonnet-5", "Claude Sonnet 5"),
            ("openai/gpt-oss-120b", "GPT OSS 120b"),
            ("qwen3:4b", "Qwen3:4b"),
            ("mistral-large-latest", "Mistral Large"),
            ("ministral-3-3b", "Ministral 3 3B"),
        ] {
            assert_eq!(text_model_name(id), name, "{id}");
        }
        let source = include_str!("../../../desktop/src/settings/ai/shared/model-display.ts");
        for (id, name) in NAMES {
            assert!(source.contains(&format!("\"{id}\": \"{name}\"")), "{id}");
        }
        let source = include_str!("../../../desktop/src/settings/ai/shared/model-id.ts");
        assert_eq!(source.matches("\",\n").count(), OWNERS.len());
        assert!(
            OWNERS
                .iter()
                .all(|it| source.contains(&format!("\"{it}\"")))
        );
    }
}
