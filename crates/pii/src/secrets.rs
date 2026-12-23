use std::sync::LazyLock;

use regex::Regex;

use crate::{Found, Label};

fn secret(text: &str, start: usize, end: usize) -> Found {
    let value = text[start..end].to_string();
    Found {
        start,
        end,
        label: Label::Secret,
        key: value.clone(),
        value,
    }
}

/// Keys and tokens with a form of their own.
pub(crate) fn known(text: &str) -> Vec<Found> {
    static KNOWN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            [
                r"-----BEGIN [A-Z ]*PRIVATE KEY(?: BLOCK)?-----(?s:.*?)(?:-----END [A-Z ]*PRIVATE KEY(?: BLOCK)?-----|\z)",
                r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b",
                r"\bgh[pousr]_[A-Za-z0-9]{30,}\b",
                r"\bgithub_pat_[A-Za-z0-9_]{40,}\b",
                r"\bglpat-[A-Za-z0-9_-]{20,}",
                r"\bsk-[A-Za-z0-9_-]{20,}",
                r"\b(?:sk|rk|pk)_(?:live|test)_[A-Za-z0-9]{16,}\b",
                r"\bwhsec_[A-Za-z0-9+/=]{16,}",
                r"\bxox[abeoprs]-[A-Za-z0-9-]{10,}",
                r"\bAIza[A-Za-z0-9_-]{35}",
                r"\bya29\.[A-Za-z0-9_-]{20,}",
                r"\b(?:hf|npm|gsk|xai|pplx|lin_api|dop_v1|sbp|pypi)[_-][A-Za-z0-9_-]{20,}",
                r"\bSG\.[A-Za-z0-9_-]{16,}\.[A-Za-z0-9_-]{16,}",
                r"\b\d{8,10}:AA[A-Za-z0-9_-]{33}\b",
                r"\beyJ[A-Za-z0-9_-]{8,}\.eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]*",
            ]
            .join("|")
            .as_str(),
        )
        .unwrap()
    });
    static HELD: LazyLock<Regex> = LazyLock::new(|| {
        // The password of a connection address, and the token of an HTTP header.
        Regex::new(r"(?i)\b[a-z][a-z0-9+.-]*://[^\s/:@]*:([^\s/@]+)@|\b(?:bearer|basic)\s+([a-z0-9._~+/=-]{16,})").unwrap()
    });
    KNOWN
        .find_iter(text)
        .map(|found| secret(text, found.start(), found.end()))
        .chain(
            HELD.captures_iter(text)
                .filter_map(|found| found.get(1).or_else(|| found.get(2)))
                .map(|value| secret(text, value.start(), value.end())),
        )
        .collect()
}

/// Words that follow "the password is" without being one.
const NOT_A_SECRET: &[&str] = &[
    "a",
    "about",
    "again",
    "already",
    "also",
    "always",
    "an",
    "and",
    "ainda",
    "as",
    "at",
    "because",
    "being",
    "boa",
    "bad",
    "case",
    "certa",
    "changed",
    "complexa",
    "correct",
    "correta",
    "de",
    "different",
    "diferente",
    "do",
    "easy",
    "em",
    "empty",
    "enough",
    "errada",
    "errado",
    "essa",
    "esta",
    "está",
    "expired",
    "expirou",
    "fácil",
    "for",
    "forte",
    "forgotten",
    "fraca",
    "from",
    "going",
    "good",
    "gone",
    "hard",
    "hashed",
    "how",
    "igual",
    "importante",
    "in",
    "incorrect",
    "incorreta",
    "invalid",
    "inválida",
    "isso",
    "it",
    "its",
    "just",
    "kept",
    "longa",
    "long",
    "lá",
    "mais",
    "managed",
    "mandatory",
    "mesma",
    "missing",
    "muito",
    "my",
    "na",
    "needed",
    "no",
    "not",
    "nova",
    "now",
    "nossa",
    "não",
    "o",
    "obrigatória",
    "obrigatório",
    "old",
    "on",
    "only",
    "or",
    "optional",
    "our",
    "para",
    "por",
    "pra",
    "que",
    "quem",
    "required",
    "reset",
    "safe",
    "salva",
    "same",
    "saved",
    "secret",
    "secreta",
    "secure",
    "segura",
    "sempre",
    "set",
    "sent",
    "short",
    "shared",
    "so",
    "still",
    "stored",
    "strong",
    "stuck",
    "só",
    "that",
    "the",
    "there",
    "this",
    "to",
    "too",
    "uma",
    "um",
    "unique",
    "used",
    "very",
    "válida",
    "valid",
    "wants",
    "weak",
    "what",
    "where",
    "why",
    "with",
    "working",
    "wrong",
    "your",
];

/// Passwords, PINs and codes told in words: "my password is …", "a senha do wifi é …",
/// "api_key=…".
pub(crate) fn told(text: &str) -> Vec<Found> {
    static TOLD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r#"(?i)\b(?P<name>passwords?|passcode|passphrase|passwd|pwd|senhas?|palavra[- ]passe|secret(?:[ _-]?key)?|client[ _-]?secret|"#,
            r#"(?:api|access|private|auth)[ _-]?(?:key|token)|chave(?: de)? (?:api|acesso|secreta)|token|pin|"#,
            r#"c[óo]digo de (?:verifica[çc][ãa]o|acesso)|(?:verification|access|security|one[- ]time) code)"#,
            // "of the guest wifi", "do wifi"
            r#"(?:\s+(?:d[aoe]s?|for|of|to|on|n[ao])\s+[\p{L}\d_-]+(?:\s+[\p{L}\d_-]+){0,2}?)?"#,
            r#"["']?\s*(?P<sign>[:=]|\b(?:is|was|é|eh|era|será|to)\b\s*:?)\s*"#
        ))
        .unwrap()
    });
    TOLD.captures_iter(text)
        .filter_map(|found| {
            let start = found.get(0)?.end();
            let written = found["sign"].starts_with([':', '=']);
            // "The token is the unit of a price": these words need a value that looks like one.
            let name = found["name"].to_lowercase();
            let common =
                matches!(name.as_str(), "token" | "secret" | "pin") || name.contains("code");
            let first = text[start..]
                .split_whitespace()
                .next()
                .unwrap_or_default()
                .to_lowercase();
            if common
                && !written
                && !first.contains(|c: char| c.is_ascii_digit())
                && crate::numbers::unit(first.trim_matches(|c: char| !c.is_alphanumeric()))
                    .is_none()
            {
                return None;
            }
            let end = start + value_length(&text[start..], written)?;
            Some(secret(text, start, end))
        })
        .collect()
}

/// How many bytes at the start of `rest` are the password.
fn value_length(rest: &str, written: bool) -> Option<usize> {
    if let Some(quote) = rest
        .chars()
        .next()
        .filter(|c| matches!(c, '"' | '\'' | '`' | '“' | '‘'))
    {
        let close = match quote {
            '“' => '”',
            '‘' => '’',
            other => other,
        };
        let inside = &rest[quote.len_utf8()..];
        return match inside.find(close) {
            Some(0) => None,
            Some(end) => Some(quote.len_utf8() + end + close.len_utf8()),
            None => word_length(rest),
        };
    }
    let first = word_length(rest)?;
    let word = &rest[..first];
    let lower = word.to_lowercase();
    if NOT_A_SECRET.contains(&lower.as_str()) {
        return None;
    }
    if written || word.chars().any(|c| !c.is_alphabetic()) && !is_spoken_part(&lower) {
        return (word.chars().count() > 2).then_some(first);
    }
    // Said aloud, a password can take several words; it ends with the clause.
    let mut end = first;
    for _ in 0..11 {
        let Some(after) = rest[end..].strip_prefix(' ') else {
            break;
        };
        let Some(length) = word_length(after) else {
            break;
        };
        let next = after[..length].to_lowercase();
        // "quarenta e dois" is one number.
        let number_goes_on = next == "e"
            && after[length..]
                .split_whitespace()
                .next()
                .is_some_and(|word| crate::numbers::unit(&word.to_lowercase()).is_some());
        if !number_goes_on
            && matches!(
                next.as_str(),
                "e" | "and"
                    | "but"
                    | "mas"
                    | "so"
                    | "que"
                    | "ok"
                    | "okay"
                    | "então"
                    | "because"
                    | "porque"
                    | "for"
                    | "para"
                    | "pra"
                    | "if"
                    | "se"
                    | "you"
                    | "você"
                    | "please"
            )
        {
            break;
        }
        end += 1 + length;
    }
    Some(end)
}

fn is_spoken_part(word: &str) -> bool {
    word.bytes().all(|b| b.is_ascii_digit())
}

/// The first word, without the punctuation that ends a sentence.
fn word_length(rest: &str) -> Option<usize> {
    let word = rest.split(|c: char| c.is_whitespace()).next()?;
    let word = word.trim_end_matches(['.', ',', ';', ':', '!', '?', ')', '"', '\'']);
    // A label already put there.
    (!word.is_empty() && !word.starts_with('[') && !word.starts_with('<')).then_some(word.len())
}
