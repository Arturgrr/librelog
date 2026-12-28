use std::sync::OnceLock;

use regex::Regex;

use crate::{collapse_js_whitespace, trim_js, utf16_len};

const MAX_LENGTH: usize = 160;
const WRAPPERS: [&str; 5] = ["**", "__", "\"", "'", "`"];

/// The title in a model's answer: its last line, without labels, list markers
/// or quotes. None when the answer holds no usable title.
pub fn generated_title(text: &str) -> Option<String> {
    let last_line = text
        .split('\n')
        .map(trim_js)
        .rfind(|line| !line.is_empty())?;
    let mut title = collapse_js_whitespace(last_line);
    loop {
        let unwrapped = unwrap_once(&title);
        if unwrapped == title {
            break;
        }
        title = unwrapped;
    }

    let usable = !title.is_empty() && title != "<EMPTY>" && utf16_len(&title) <= MAX_LENGTH;
    usable.then_some(title)
}

fn unwrap_once(title: &str) -> String {
    let unlabelled = label_regex().replace(title, "");
    let bare = marker_regex().replace(&unlabelled, "");
    let bare = trim_js(&bare);
    let inner = WRAPPERS
        .iter()
        .find_map(|wrapper| bare.strip_prefix(wrapper)?.strip_suffix(wrapper))
        .unwrap_or(bare);
    trim_js(inner).to_owned()
}

fn label_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new(r"(?i-u)^(?:(?:final +)?title|final answer) *: *")
            .expect("title label regex is valid")
    })
}

fn marker_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new(r"^(?:[0-9]+[.)]|[-*]|#+) +").expect("title marker regex is valid")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_the_last_line_when_reasoning_leaks_into_the_answer() {
        assert_eq!(
            generated_title("We need a concise title.\n\n  Bore Pit   Compliance \r\n\n")
                .as_deref(),
            Some("Bore Pit Compliance")
        );
    }

    #[test]
    fn removes_labels_list_markers_and_quotes_in_any_nesting() {
        for answer in [
            "Final title: **\"Weekly Design Review\"**",
            "\"**Weekly Design Review**\"",
            "\"Final title: Weekly Design Review\"",
            "1. `Weekly Design Review`",
            "## FINAL ANSWER : Weekly Design Review",
        ] {
            assert_eq!(
                generated_title(answer).as_deref(),
                Some("Weekly Design Review"),
                "{answer}"
            );
        }
    }

    #[test]
    fn keeps_markers_that_do_not_wrap_the_whole_title() {
        for title in [
            "__init__ design review",
            "Review \"quoted\" results",
            "Discuss **urgent** follow-up",
        ] {
            assert_eq!(
                generated_title(&format!("Final title: {title}")).as_deref(),
                Some(title)
            );
        }
    }

    #[test]
    fn rejects_empty_placeholder_and_oversized_answers() {
        for answer in ["", "   ", "\"\"", "<EMPTY>", "\"<EMPTY>\""] {
            assert_eq!(generated_title(answer), None, "{answer}");
        }
        assert!(generated_title(&"x".repeat(160)).is_some());
        assert_eq!(generated_title(&"x".repeat(161)), None);
        assert_eq!(generated_title(&"😀".repeat(81)), None);
    }
}
