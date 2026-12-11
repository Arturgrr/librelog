//! Slash commands and file mentions said to a coding agent: "slash compact" at the start of a
//! dictation types "/compact", and "at main dot rs" (or "arroba main ponto rs") types
//! "@main.rs". Only a name with a known file extension becomes a mention, so "meet at noon"
//! stays as said. The caller turns it on only where the person codes.

/// Extensions a spoken file name may end with.
const EXTENSIONS: &[&str] = &[
    "c", "cc", "cfg", "cjs", "cpp", "cs", "css", "dart", "env", "erl", "ex", "exs", "go", "gradle",
    "h", "hpp", "html", "ini", "java", "js", "json", "jsx", "kt", "lock", "lua", "md", "mdx",
    "mjs", "php", "py", "rb", "rs", "scss", "sh", "sql", "svelte", "swift", "toml", "ts", "tsx",
    "txt", "vue", "xml", "yaml", "yml", "zig",
];

const MENTION: &[&str] = &["at", "arroba"];
const DOT: &[&str] = &["dot", "ponto"];
const SLASH: &str = "slash";

/// `text` with a leading spoken slash command and spoken file mentions written as typed.
pub(super) fn apply(text: &str) -> String {
    let words = words(text);
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    let mut index = 0;
    while index < words.len() {
        let found = if index == 0 {
            slash_command(text, &words)
        } else {
            None
        }
        .or_else(|| mention(text, &words, index));
        let Some((count, written)) = found else {
            index += 1;
            continue;
        };
        let (start, _) = words[index];
        let (_, end) = words[index + count - 1];
        out.push_str(&text[at..start]);
        let last = index + count == words.len();
        // A mention or command ending the dictation keeps no full stop, which would follow it
        // into the agent's input.
        out.push_str(
            written
                .strip_suffix('.')
                .filter(|_| last)
                .unwrap_or(&written),
        );
        at = end;
        index += count;
    }
    out.push_str(&text[at..]);
    out
}

/// Byte ranges of the whitespace-separated words of `text`.
fn words(text: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut start = None;
    for (i, c) in text.char_indices() {
        match (c.is_whitespace(), start) {
            (true, Some(s)) => {
                spans.push((s, i));
                start = None;
            }
            (false, None) => start = Some(i),
            _ => {}
        }
    }
    if let Some(s) = start {
        spans.push((s, text.len()));
    }
    spans
}

/// A word without the punctuation after it, and that punctuation.
fn split_tail(word: &str) -> (&str, &str) {
    let core = word.trim_end_matches(['.', ',', '!', '?', ';', ':']);
    (core, &word[core.len()..])
}

fn is(word: &str, choices: &[&str]) -> bool {
    choices
        .iter()
        .any(|choice| word.eq_ignore_ascii_case(choice))
}

fn is_name(word: &str) -> bool {
    word.chars().next().is_some_and(char::is_alphabetic)
        && word
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-'))
}

/// "slash compact" as the dictation's first words: "/compact".
fn slash_command(text: &str, words: &[(usize, usize)]) -> Option<(usize, String)> {
    let [first, second, ..] = words else {
        return None;
    };
    let said = text[first.0..first.1].trim_end_matches(',');
    if !said.eq_ignore_ascii_case(SLASH) {
        return None;
    }
    let (command, tail) = split_tail(&text[second.0..second.1]);
    is_name(command).then(|| (2, format!("/{}{tail}", command.to_lowercase())))
}

/// "at main.rs" or "at main dot rs" at `index`: "@main.rs", with how many words it took.
fn mention(text: &str, words: &[(usize, usize)], index: usize) -> Option<(usize, String)> {
    let word = |offset: usize| {
        words
            .get(index + offset)
            .map(|&(start, end)| &text[start..end])
    };
    if !is(word(0)?, MENTION) {
        return None;
    }
    let (file, tail) = split_tail(word(1)?);
    if let Some((name, extension)) = file.rsplit_once('.')
        && is(extension, EXTENSIONS)
        && name
            .split('/')
            .all(|part| !part.is_empty() && is_name(part))
    {
        return Some((2, format!("@{file}{tail}")));
    }
    let (extension, tail) = split_tail(word(3)?);
    (is_name(file) && tail_free(word(1)?) && is(word(2)?, DOT) && is(extension, EXTENSIONS))
        .then(|| (4, format!("@{file}.{}{tail}", extension.to_lowercase())))
}

fn tail_free(word: &str) -> bool {
    split_tail(word).1.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_a_leading_slash_command_and_file_mentions_with_known_extensions() {
        assert_eq!(apply("Slash compact."), "/compact");
        assert_eq!(
            apply("slash review this branch please"),
            "/review this branch please"
        );
        assert_eq!(
            apply("Explain at main dot rs and at src/lib.rs."),
            "Explain @main.rs and @src/lib.rs"
        );
        assert_eq!(
            apply("abre arroba package ponto JSON"),
            "abre @package.json"
        );
        // Not at the start, no known extension, or a word that only sounds like one.
        for said in [
            "use the slash command",
            "meet at noon dot",
            "look at the dot com site",
            "at home dot, rs",
        ] {
            assert_eq!(apply(said), said);
        }
    }
}
