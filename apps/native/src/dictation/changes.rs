//! What was changed from the words that were heard to the ones that were typed,
//! in one line.

use gpui::SharedString;

use crate::i18n::{fill, tr};

const MOST_EDITS: usize = 4;
const MOST_WORDS: usize = 600;

/// Its letters and digits, for "So," and "so" to be the same.
fn bare(word: &str) -> String {
    let letters: String = word
        .to_lowercase()
        .chars()
        .filter(|letter| letter.is_alphanumeric())
        .collect();
    if letters.is_empty() {
        word.to_owned()
    } else {
        letters
    }
}

/// Each run of words that was removed, with the ones that took its place.
fn edits(from: &[&str], to: &[&str]) -> Vec<(String, String)> {
    let a: Vec<_> = from.iter().map(|word| bare(word)).collect();
    let b: Vec<_> = to.iter().map(|word| bare(word)).collect();
    let width = b.len() + 1;
    let mut kept = vec![0_u16; (a.len() + 1) * width];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            kept[i * width + j] = if a[i] == b[j] {
                kept[(i + 1) * width + j + 1] + 1
            } else {
                kept[(i + 1) * width + j].max(kept[i * width + j + 1])
            };
        }
    }
    let mut edits = Vec::new();
    let (mut i, mut j) = (0, 0);
    let (mut removed, mut added) = (Vec::new(), Vec::new());
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            edits.push((std::mem::take(&mut removed), std::mem::take(&mut added)));
            (i, j) = (i + 1, j + 1);
        } else if j == b.len()
            || (i < a.len() && kept[(i + 1) * width + j] >= kept[i * width + j + 1])
        {
            removed.push(from[i]);
            i += 1;
        } else {
            added.push(to[j]);
            j += 1;
        }
    }
    edits.push((removed, added));
    edits
        .into_iter()
        .filter(|(removed, added)| !removed.is_empty() || !added.is_empty())
        .map(|(removed, added)| (removed.join(" "), added.join(" ")))
        .collect()
}

/// Nothing when it was typed as it was heard, or is too long to compare.
pub fn told(heard: &str, typed: &str) -> Option<SharedString> {
    let words = |text| -> Vec<_> { str::split_whitespace(text).collect() };
    let (from, to) = (words(heard), words(typed));
    if heard.trim() == typed.trim() || from.len().max(to.len()) > MOST_WORDS {
        return None;
    }
    let edits = edits(&from, &to);
    if edits.is_empty() {
        return Some(tr("Fixed punctuation and capitalization."));
    }
    let mut told: Vec<String> = edits
        .iter()
        .take(MOST_EDITS)
        .map(|edit| match (&*edit.0, &*edit.1) {
            (removed, "") => format!("− “{removed}”"),
            ("", added) => format!("+ “{added}”"),
            (removed, added) => format!("“{removed}” → “{added}”"),
        })
        .collect();
    let more = edits.len().saturating_sub(MOST_EDITS);
    if more > 0 {
        told.push(fill(tr("and {more} more"), "more", &more.to_string()).into());
    }
    Some(told.join(" · ").into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_the_words_that_changed() {
        assert_eq!(told("hello there", "hello there "), None);
        let edits = told("um send it to jon now", "Send it to John now, please.");
        assert_eq!(
            edits.as_deref(),
            Some("− “um” · “jon” → “John” · + “please.”")
        );
        assert!(told("hello there", "Hello, there.").is_some());
    }
}
