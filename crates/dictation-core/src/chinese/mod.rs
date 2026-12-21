//! Chinese written in the script the person reads: each character converted one to one between
//! Simplified and Traditional, and a space kept between Chinese and the English words or numbers
//! said in the same sentence. Speech models write whichever script their training favored, and
//! mixed Mandarin and English often comes out run together ("用Python写").
//!
//! The tables are OpenCC's character dictionaries (STCharacters.txt and TSCharacters.txt from
//! OpenCC 1.4.2, Apache-2.0, Copyright (c) 2010-2024 Carbo Kuo and contributors; see
//! THIRD_PARTY_NOTICES.md), reduced to each character's first and most common counterpart.
//! Characters only: phrases whose conversion depends on the words around them (发 as 發 or 髮)
//! take the common one.

use std::collections::HashMap;
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};
use unicode_script::{Script, UnicodeScript};

/// The script Chinese is written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ChineseScript {
    Simplified,
    Traditional,
}

/// How a dictation's Chinese is written, as the person chose.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChineseOutput {
    /// The script Chinese characters are converted to; `None` leaves them as heard.
    pub script: Option<ChineseScript>,
    /// A space between Chinese and Latin letters or digits next to it.
    pub spacing: bool,
}

impl ChineseOutput {
    pub fn apply(&self, text: &str) -> String {
        let text = match self.script {
            Some(script) => convert(text, script),
            None => text.to_owned(),
        };
        if self.spacing {
            space_between_scripts(&text)
        } else {
            text
        }
    }
}

// Each file is one line of pairs: a character, then what it becomes.
static TO_TRADITIONAL: LazyLock<HashMap<char, char>> =
    LazyLock::new(|| table(include_str!("to_traditional.txt")));
static TO_SIMPLIFIED: LazyLock<HashMap<char, char>> =
    LazyLock::new(|| table(include_str!("to_simplified.txt")));

fn table(pairs: &str) -> HashMap<char, char> {
    let chars: Vec<char> = pairs.trim().chars().collect();
    chars
        .chunks_exact(2)
        .map(|pair| (pair[0], pair[1]))
        .collect()
}

/// `text` with every Chinese character in `script`; everything else stays as it is.
pub fn convert(text: &str, script: ChineseScript) -> String {
    let table = match script {
        ChineseScript::Simplified => &*TO_SIMPLIFIED,
        ChineseScript::Traditional => &*TO_TRADITIONAL,
    };
    text.chars()
        .map(|c| table.get(&c).copied().unwrap_or(c))
        .collect()
}

fn is_han(c: char) -> bool {
    c.script() == Script::Han
}

// Latin words and numbers take a space from Chinese; punctuation, which already separates, never.
fn is_spaced_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || (c.is_alphabetic() && c.script() == Script::Latin)
}

/// `text` with one space wherever a Chinese character touches a Latin letter or a digit.
pub fn space_between_scripts(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    let mut previous: Option<char> = None;
    for c in text.chars() {
        if let Some(before) = previous
            && ((is_han(before) && is_spaced_word_char(c))
                || (is_spaced_word_char(before) && is_han(c)))
        {
            out.push(' ');
        }
        out.push(c);
        previous = Some(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_each_character_and_leaves_the_rest() {
        assert_eq!(
            convert("我们说汉语。OK", ChineseScript::Traditional),
            "我們說漢語。OK"
        );
        assert_eq!(
            convert("我們說漢語，對嗎？", ChineseScript::Simplified),
            "我们说汉语，对吗？"
        );
        assert_eq!(convert("hello", ChineseScript::Traditional), "hello");
    }

    #[test]
    fn spaces_chinese_from_english_and_numbers_only() {
        assert_eq!(
            space_between_scripts("我用Python写代码"),
            "我用 Python 写代码"
        );
        assert_eq!(space_between_scripts("有3个bug。"), "有 3 个 bug。");
        assert_eq!(space_between_scripts("我用 Python，好"), "我用 Python，好");
        assert_eq!(space_between_scripts("（OK）"), "（OK）");
    }

    #[test]
    fn mixed_mandarin_and_english_converts_and_spaces() {
        let output = ChineseOutput {
            script: Some(ChineseScript::Traditional),
            spacing: true,
        };
        assert_eq!(output.apply("这个API很好用"), "這個 API 很好用");
        assert_eq!(ChineseOutput::default().apply("这个API"), "这个API");
    }
}
