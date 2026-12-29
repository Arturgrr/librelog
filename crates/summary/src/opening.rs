use std::sync::OnceLock;

use regex::Regex;

use crate::{collapse_js_whitespace, is_js_whitespace, levenshtein, trim_js};

/// Checks how a summary starts, skipping any preamble before its first
/// heading. The error is the feedback for the model's next attempt.
pub fn check_opening(
    text: &str,
    first_section: Option<&str>,
    free_format: bool,
) -> Result<(), String> {
    if free_format {
        return Ok(());
    }

    let start = text.find('#').unwrap_or(0);
    let opening = trim_js(&text[start..]);
    let Some(heading) = opening.strip_prefix("# ") else {
        return Err("Output must start with a markdown h1 heading (# Title).".to_owned());
    };
    let Some(title) = first_section else {
        return Ok(());
    };

    let expected = format!("# {title}");
    // The text may still be streaming, so a heading cut short is accepted.
    if expected.starts_with(opening) || opening.starts_with(&expected) {
        return Ok(());
    }

    let expected_title = normalize_for_comparison(title);
    let threshold = (expected_title.len() as f64 * 0.3).floor() as usize;
    if levenshtein(&expected_title, &normalize_for_comparison(heading)) <= threshold {
        return Ok(());
    }
    Err(format!(
        "Output must start with the first template section heading: \"{expected}\""
    ))
}

/// Turns `•` bullets at the start of a line into Markdown ones.
pub fn normalize_bullets(text: &str) -> String {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX
        .get_or_init(|| Regex::new(r"(?m)^([ \t]*)• ").expect("bullet regex is valid"))
        .replace_all(text, "${1}- ")
        .into_owned()
}

fn normalize_for_comparison(text: &str) -> String {
    let kept = text
        .to_lowercase()
        .replace('&', "and")
        .chars()
        .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || is_js_whitespace(*c))
        .collect::<String>();
    trim_js(&collapse_js_whitespace(&kept)).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECTION: Option<&str> = Some("Data File Status and Upload Testing");

    #[test]
    fn compares_titles_without_case_punctuation_or_spacing() {
        assert_eq!(
            normalize_for_comparison("Status & Upload"),
            "status and upload"
        );
        assert_eq!(
            normalize_for_comparison("  Hello,  World!  "),
            "hello world"
        );
    }

    #[test]
    fn accepts_the_first_section_whole_cut_short_reworded_or_after_a_preamble() {
        for text in [
            "# Data File Status and Upload Testing",
            "# Data File",
            "# data file status & upload testing",
            "Here is the summary:\n# Data File Status and Upload Testing",
        ] {
            assert_eq!(check_opening(text, SECTION, false), Ok(()), "{text}");
        }
    }

    #[test]
    fn tells_the_model_what_the_summary_should_start_with() {
        for text in ["Here is the summary", "## Data File Status"] {
            assert_eq!(
                check_opening(text, SECTION, false).unwrap_err(),
                "Output must start with a markdown h1 heading (# Title)."
            );
        }
        assert_eq!(
            check_opening("# Something Entirely Different", SECTION, false).unwrap_err(),
            "Output must start with the first template section heading: \"# Data File Status and Upload Testing\""
        );
    }

    #[test]
    fn accepts_any_heading_without_a_template() {
        assert_eq!(
            check_opening("Sure, here you go:\n# Any Heading", None, false),
            Ok(())
        );
        assert!(check_opening("No heading", None, false).is_err());
    }

    #[test]
    fn a_free_format_accepts_any_opening() {
        assert_eq!(check_opening("Decisions\n- Ship it", SECTION, true), Ok(()));
        assert_eq!(check_opening("# Custom Heading", SECTION, true), Ok(()));
    }

    #[test]
    fn normalizes_bullets_only_at_line_starts_and_before_a_space() {
        assert_eq!(
            normalize_bullets("• one\n  • two\n• three\n•no-space\na • b"),
            "- one\n  - two\n- three\n•no-space\na • b"
        );
    }
}
