use std::ops::Range;

use gpui::{
    HighlightStyle, IntoElement, ParentElement as _, SharedString, StrikethroughStyle, Styled as _,
    StyledText, Window, div, px, rgba,
};

use crate::{
    i18n::tr,
    ui::{
        components::{TEXT, TEXT_XS},
        theme::{is_dark, radius, theme},
    },
};

/// With more words than this, one text just takes the place of the other.
const MOST_WORDS: usize = 2_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    Same,
    Added,
    Removed,
}

/// What changed between two texts, as one text with the changes in it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Diff {
    text: SharedString,
    changes: Vec<(Range<usize>, Change)>,
}

impl Diff {
    /// Word by word: the longest run of words that both have stays, and the rest
    /// was removed or added.
    pub fn new(before: &str, after: &str) -> Self {
        let (a, b) = (words(before), words(after));
        let mut text = String::new();
        let mut changes: Vec<(Range<usize>, Change)> = Vec::new();
        let mut push = |part: &str, change| {
            if part.is_empty() {
                return;
            }
            let start = text.len();
            text.push_str(part);
            match changes.last_mut() {
                Some((range, last)) if *last == change => range.end = text.len(),
                _ => changes.push((start..text.len(), change)),
            }
        };
        if a.len() > MOST_WORDS || b.len() > MOST_WORDS {
            push(before, Change::Removed);
            push(after, Change::Added);
        } else {
            let same = |i: usize, j: usize| a[i].trim_end() == b[j].trim_end();
            // The longest run of words that `a` from i and `b` from j share.
            let width = b.len() + 1;
            let mut runs = vec![0_u16; (a.len() + 1) * width];
            for i in (0..a.len()).rev() {
                for j in (0..b.len()).rev() {
                    runs[i * width + j] = if same(i, j) {
                        runs[(i + 1) * width + j + 1] + 1
                    } else {
                        runs[(i + 1) * width + j].max(runs[i * width + j + 1])
                    };
                }
            }
            let (mut i, mut j) = (0, 0);
            while i < a.len() || j < b.len() {
                if i < a.len() && j < b.len() && same(i, j) {
                    // As the later text spaces it.
                    push(b[j], Change::Same);
                    (i, j) = (i + 1, j + 1);
                } else if j == b.len()
                    || (i < a.len() && runs[(i + 1) * width + j] >= runs[i * width + j + 1])
                {
                    push(a[i], Change::Removed);
                    i += 1;
                } else {
                    push(b[j], Change::Added);
                    j += 1;
                }
            }
        }
        Self {
            text: text.into(),
            changes,
        }
    }

    fn is_empty(&self) -> bool {
        self.changes
            .iter()
            .all(|(_, change)| *change == Change::Same)
    }
}

/// Each word with the space after it.
fn words(text: &str) -> Vec<&str> {
    let mut words = Vec::new();
    let mut start = 0;
    let mut spaced = false;
    for (at, letter) in text.char_indices() {
        if spaced && !letter.is_whitespace() {
            words.push(&text[start..at]);
            start = at;
        }
        spaced = letter.is_whitespace();
    }
    if start < text.len() {
        words.push(&text[start..]);
    }
    words
}

pub fn render_diff(diff: &Diff, window: &Window) -> impl IntoElement + use<> {
    let colors = theme(window);
    if diff.is_empty() {
        return div()
            .text_size(TEXT_XS)
            .text_color(colors.text_muted)
            .child(tr("The two texts are the same."));
    }
    // The one color here that the design system doesn't have.
    let added = rgba(if is_dark(window) {
        0x6ee7b7ff
    } else {
        0x047857ff
    });
    let styles: Vec<_> = diff
        .changes
        .iter()
        .filter_map(|(range, change)| {
            let style = match change {
                Change::Same => return None,
                Change::Added => HighlightStyle {
                    color: Some(added.into()),
                    background_color: Some(rgba(0x10b98126).into()),
                    ..Default::default()
                },
                Change::Removed => HighlightStyle {
                    color: Some(colors.danger),
                    background_color: Some(colors.danger.opacity(0.15)),
                    strikethrough: Some(StrikethroughStyle {
                        thickness: px(1.),
                        color: Some(colors.danger),
                    }),
                    ..Default::default()
                },
            };
            Some((range.clone(), style))
        })
        .collect();
    div()
        .p_2()
        .rounded(radius::MD)
        .bg(colors.layer_2.opacity(0.6))
        .text_size(TEXT)
        .line_height(px(21.))
        .child(StyledText::new(diff.text.clone()).with_highlights(styles))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn changes(before: &str, after: &str) -> String {
        let diff = Diff::new(before, after);
        diff.changes
            .iter()
            .map(|(range, change)| {
                let text = &diff.text[range.clone()];
                match change {
                    Change::Same => text.to_owned(),
                    Change::Added => format!("[+{text}]"),
                    Change::Removed => format!("[-{text}]"),
                }
            })
            .collect()
    }

    #[test]
    fn the_words_that_change_are_marked() {
        assert_eq!(
            changes("um so let's meet tuesday", "So let's meet on Tuesday."),
            "[-um so ][+So ]let's meet [-tuesday][+on Tuesday.]"
        );
        assert_eq!(changes("a  b c", "a b c"), "a b c");
        assert_eq!(changes("", "new text"), "[+new text]");
        assert_eq!(changes("old", ""), "[-old]");
        let long = "word ".repeat(MOST_WORDS + 1);
        assert_eq!(changes(&long, "x"), format!("[-{long}][+x]"));
    }
}
