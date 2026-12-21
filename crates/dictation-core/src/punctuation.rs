//! Punctuation habits learned from how the person corrected their own dictations: a final period
//! they always take off or always add, and a comma they always add or remove after one word
//! ("yes, I agree"). Only a correction that changed nothing but punctuation teaches anything,
//! a habit applies only once it was seen [`LEARN_AFTER`] times, and seeing the opposite
//! correction once forgets it.

use std::collections::BTreeMap;

const LEARN_AFTER: u32 = 3;
// A correction that touched more marks than this is a rewrite, not a habit.
const MAX_EDITS: usize = 3;
// The most habits remembered; the least seen go first.
const MAX_HABITS: usize = 100;
const MAX_WORD_CHARS: usize = 30;

const FINAL_PERIOD_DROP: &str = "final-period:drop";
const FINAL_PERIOD_ADD: &str = "final-period:add";
const COMMA_AFTER: &str = "comma-after:";

/// The corrections seen so far, by habit, as stored in the settings.
type Counts = BTreeMap<String, u32>;

fn parse(stored: Option<&str>) -> Counts {
    stored
        .and_then(|stored| serde_json::from_str(stored).ok())
        .unwrap_or_default()
}

fn core(word: &str) -> String {
    word.trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase()
}

fn opposite(habit: &str) -> String {
    match habit.rsplit_once(':') {
        Some((stem, "add")) => format!("{stem}:drop"),
        Some((stem, _)) => format!("{stem}:add"),
        None => habit.to_owned(),
    }
}

/// The habits a correction of `inserted` into `kept` shows, or none when it changed words too.
pub fn punctuation_edits(inserted: &str, kept: &str) -> Vec<String> {
    let before: Vec<&str> = inserted.split_whitespace().collect();
    let after: Vec<&str> = kept.split_whitespace().collect();
    if before.is_empty()
        || before.len() != after.len()
        || before.iter().zip(&after).any(|(a, b)| core(a) != core(b))
    {
        return Vec::new();
    }
    let mut edits = Vec::new();
    let last = before.len() - 1;
    for (index, (a, b)) in before.iter().zip(&after).enumerate() {
        if a == b {
            continue;
        }
        if index == last {
            match (a.strip_suffix('.'), b.strip_suffix('.')) {
                (Some(stripped), None) if stripped == *b && !b.ends_with('.') => {
                    edits.push(FINAL_PERIOD_DROP.to_owned())
                }
                (None, Some(stripped)) if stripped == *a && !a.ends_with('.') => {
                    edits.push(FINAL_PERIOD_ADD.to_owned())
                }
                _ => {}
            }
            continue;
        }
        let word = core(a);
        if word.is_empty() || word.chars().count() > MAX_WORD_CHARS {
            continue;
        }
        match (a.strip_suffix(','), b.strip_suffix(',')) {
            (Some(stripped), None) if stripped == *b => {
                edits.push(format!("{COMMA_AFTER}{word}:drop"))
            }
            (None, Some(stripped)) if stripped == *a => {
                edits.push(format!("{COMMA_AFTER}{word}:add"))
            }
            _ => {}
        }
    }
    if edits.len() > MAX_EDITS {
        return Vec::new();
    }
    edits
}

/// `stored` with the corrections of `inserted` into `kept` counted, or `None` when the
/// correction teaches nothing.
pub fn learn_punctuation(inserted: &str, kept: &str, stored: Option<&str>) -> Option<String> {
    let edits = punctuation_edits(inserted, kept);
    if edits.is_empty() {
        return None;
    }
    let mut counts = parse(stored);
    for edit in edits {
        counts.remove(&opposite(&edit));
        *counts.entry(edit).or_default() += 1;
    }
    while counts.len() > MAX_HABITS {
        let rarest = counts
            .iter()
            .min_by_key(|(_, count)| **count)
            .map(|(habit, _)| habit.clone());
        match rarest {
            Some(habit) => counts.remove(&habit),
            None => break,
        };
    }
    serde_json::to_string(&counts).ok()
}

/// `text` with the habits learned in `stored` applied.
pub fn apply_punctuation_habits(text: &str, stored: Option<&str>) -> String {
    let learned: Vec<String> = parse(stored)
        .into_iter()
        .filter(|(_, count)| *count >= LEARN_AFTER)
        .map(|(habit, _)| habit)
        .collect();
    if learned.is_empty() || text.trim().is_empty() {
        return text.to_owned();
    }
    let has = |habit: &str| learned.iter().any(|learned| learned == habit);
    let comma = |word: &str, change: &str| has(&format!("{COMMA_AFTER}{word}:{change}"));
    // Words keep their own spacing: only the characters of a word change.
    let mut out = String::with_capacity(text.len() + 8);
    let mut rest = text;
    while let Some(start) = rest.find(|c: char| !c.is_whitespace()) {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let word = &rest[..end];
        rest = &rest[end..];
        let followed = !rest.trim().is_empty();
        let key = core(word);
        if followed && !key.is_empty() {
            if word.ends_with(',') && comma(&key, "drop") {
                out.push_str(&word[..word.len() - 1]);
                continue;
            }
            if word.ends_with(|c: char| c.is_alphanumeric()) && comma(&key, "add") {
                out.push_str(word);
                out.push(',');
                continue;
            }
        }
        out.push_str(word);
    }
    out.push_str(rest);
    let trimmed = out.trim_end();
    if has(FINAL_PERIOD_DROP) && trimmed.ends_with('.') && !trimmed.ends_with("..") {
        let cut = trimmed.len() - 1;
        return format!("{}{}", &out[..cut], &out[trimmed.len()..]);
    }
    if has(FINAL_PERIOD_ADD) && trimmed.ends_with(|c: char| c.is_alphanumeric()) {
        return format!("{trimmed}.{}", &out[trimmed.len()..]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn learned(pairs: &[(&str, &str)]) -> Option<String> {
        pairs.iter().fold(None, |stored, (inserted, kept)| {
            learn_punctuation(inserted, kept, stored.as_deref()).or(stored)
        })
    }

    #[test]
    fn only_punctuation_corrections_teach() {
        assert_eq!(
            punctuation_edits("Yes I agree.", "Yes, I agree"),
            ["comma-after:yes:add", "final-period:drop"]
        );
        assert!(punctuation_edits("Yes I agree.", "No, I agree").is_empty());
        assert!(punctuation_edits("Yes I agree.", "Yes I agree.").is_empty());
        assert!(punctuation_edits("one two", "one two three").is_empty());
    }

    #[test]
    fn a_habit_applies_after_three_corrections_and_the_opposite_forgets_it() {
        let three = [("See you soon.", "See you soon"); 3];
        let stored = learned(&three);
        assert_eq!(
            apply_punctuation_habits("Thanks a lot.", stored.as_deref()),
            "Thanks a lot"
        );
        let two = learned(&three[..2]);
        assert_eq!(
            apply_punctuation_habits("Thanks a lot.", two.as_deref()),
            "Thanks a lot."
        );
        let forgot = learn_punctuation("Ok", "Ok.", stored.as_deref());
        assert_eq!(
            apply_punctuation_habits("Thanks a lot.", forgot.as_deref()),
            "Thanks a lot."
        );
    }

    #[test]
    fn commas_follow_the_word_and_keep_the_spacing() {
        let stored = learned(&[("yes we can", "yes, we can"); 3]);
        assert_eq!(
            apply_punctuation_habits("Yes  we\ncan. yes", stored.as_deref()),
            "Yes,  we\ncan. yes"
        );
        let dropped = learned(&[("Well, maybe", "Well maybe"); 3]);
        assert_eq!(
            apply_punctuation_habits("well, sure", dropped.as_deref()),
            "well sure"
        );
    }

    #[test]
    fn nothing_stored_changes_nothing() {
        assert_eq!(apply_punctuation_habits("Hi.", None), "Hi.");
        assert_eq!(apply_punctuation_habits("Hi.", Some("not json")), "Hi.");
    }
}
