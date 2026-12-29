use std::sync::LazyLock;

use regex::Regex;

use crate::assistant::citations;

fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("a pattern")
}

/// Where a sentence or a line ends, so that what comes before can be read.
static END: LazyLock<Regex> = LazyLock::new(|| pattern(r#"[.!?…]["'”’)\]*_]*\s+|\n+"#));
static FENCE: LazyLock<Regex> = LazyLock::new(|| pattern("```|~~~"));
static CODE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"```[\s\S]*?(?:```|$)|~~~[\s\S]*?(?:~~~|$)"));
static PICTURE: LazyLock<Regex> = LazyLock::new(|| pattern(r"!\[[^\]]*\]\([^)]*\)"));
static LINK: LazyLock<Regex> = LazyLock::new(|| pattern(r"\[([^\]]+)\]\([^)]*\)"));
static ADDRESS: LazyLock<Regex> = LazyLock::new(|| pattern(r"<https?://[^>]*>|https?://\S+"));
static RULE: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?m)^[ \t]*\|?[ \t:|-]*-{3,}[ \t:|-]*$"));
static ROW: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?m)^[ \t]*\|(.*)\|[ \t]*$"));
static START: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?m)^[ \t]*(?:#{1,6}|>|[-*+]|\d+[.)])[ \t]+(?:\[[ xX]\][ \t]+)?"));
/// Marks of emphasis touch what they are for.
static BEFORE: LazyLock<Regex> = LazyLock::new(|| pattern(r"[*_~`]{1,3}(\S)"));
static AFTER: LazyLock<Regex> = LazyLock::new(|| pattern(r"(\S)[*_~`]{1,3}"));
static SPACES: LazyLock<Regex> = LazyLock::new(|| pattern(r"[ \t]+"));

/// The Markdown of an answer as it should sound.
fn speakable(markdown: &str) -> String {
    let text = citations::strip(markdown);
    let text = CODE.replace_all(&text, " ");
    let text = PICTURE.replace_all(&text, " ");
    let text = LINK.replace_all(&text, "$1");
    let text = ADDRESS.replace_all(&text, " ");
    let text = RULE.replace_all(&text, " ");
    let text = ROW.replace_all(&text, |row: &regex::Captures| {
        row[1].split('|').collect::<Vec<_>>().join(", ")
    });
    let text = START.replace_all(&text, "");
    let text = BEFORE.replace_all(&text, "$1");
    let text = AFTER.replace_all(&text, "$1");
    SPACES.replace_all(&text, " ").trim().to_owned()
}

/// The sentences after `from` that can be read already, and where they end. A
/// block of code is left until it closes; `done` takes the rest.
pub fn take_sentences(text: &str, from: usize, done: bool) -> (Vec<String>, usize) {
    let Some(rest) = text.get(from..) else {
        return (Vec::new(), from);
    };
    let mut end = rest.len();
    if !done {
        end = END.find_iter(rest).last().map_or(0, |found| found.end());
        let fences: Vec<_> = FENCE.find_iter(&rest[..end]).collect();
        if let Some(open) = fences.last().filter(|_| fences.len() % 2 == 1) {
            end = open.start();
        }
    }
    let spoken = speakable(&rest[..end]);
    let mut sentences = Vec::new();
    let mut start = 0;
    for found in END.find_iter(&spoken) {
        sentences.push(&spoken[start..found.end()]);
        start = found.end();
    }
    sentences.push(&spoken[start..]);
    let sentences = sentences
        .into_iter()
        .map(|sentence| sentence.trim().to_owned())
        .filter(|sentence| sentence.contains(char::is_alphanumeric))
        .collect();
    (sentences, from + end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_read_without_its_marks() {
        let answer = "## Plan\n\n- [x] **Call** _Ana_ [m:note@01:02] about [the site](https://a.b)\n\n| Who | When |\n| --- | --- |\n| Bruno | today |\n\n```rust\nfn main() {}\n```\nSee https://a.b/c now.";
        assert_eq!(
            take_sentences(answer, 0, true).0,
            [
                "Plan",
                "Call Ana about the site",
                "Who , When",
                "Bruno , today",
                "See now."
            ]
        );
    }

    #[test]
    fn a_sentence_is_read_once_it_ends() {
        let text = "One. Two is not";
        let (sentences, end) = take_sentences(text, 0, false);
        assert_eq!((sentences, end), (vec!["One.".to_owned()], 5));
        assert_eq!(take_sentences(text, end, false), (vec![], 5));
        let whole = "One. Two is not here yet";
        assert_eq!(
            take_sentences(whole, end, true),
            (vec!["Two is not here yet".to_owned()], whole.len())
        );
    }

    #[test]
    fn code_waits_until_it_closes() {
        let open = "Look:\n```\nlet a = 1;\n";
        assert_eq!(
            take_sentences(open, 0, false),
            (vec!["Look:".to_owned()], 6)
        );
        let closed = format!("{open}```\nDone. ");
        assert_eq!(take_sentences(&closed, 6, false).0, ["Done."]);
    }
}
