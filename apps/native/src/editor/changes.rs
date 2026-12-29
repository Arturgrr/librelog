//! Marks what a change of the assistant brought into the text, wherever the text
//! still says it. What was written since is not part of the change.

use std::{collections::HashMap, ops::Range, sync::Arc};

use gpui::Context;
use unicode_segmentation::UnicodeSegmentation as _;

use super::{
    clipboard::text_for_range,
    document::{Document, NodeRef},
    pane::EditorPane,
    sequence::Measured,
};

/// Texts that are longer are not compared.
const MOST_ITEMS: usize = 4_000;

/// The parts of each line that are new, and where they are now.
#[derive(Default)]
pub(super) struct Changes {
    lines: HashMap<String, Vec<Range<usize>>>,
    pub places: Vec<Range<usize>>,
}

/// What both have in a row, then what each has until they agree again.
struct Step<'a> {
    kept: Vec<&'a str>,
    left: Vec<&'a str>,
    right: Vec<&'a str>,
}

fn steps<'a>(left: &[&'a str], right: &[&'a str]) -> Vec<Step<'a>> {
    let new = || Step {
        kept: Vec::new(),
        left: Vec::new(),
        right: Vec::new(),
    };
    let width = right.len() + 1;
    let mut lengths = vec![0_u32; (left.len() + 1) * width];
    for i in (0..left.len()).rev() {
        for j in (0..right.len()).rev() {
            lengths[i * width + j] = if left[i] == right[j] {
                lengths[(i + 1) * width + j + 1] + 1
            } else {
                lengths[(i + 1) * width + j].max(lengths[i * width + j + 1])
            };
        }
    }
    let mut steps = vec![new()];
    let (mut i, mut j) = (0, 0);
    while i < left.len() || j < right.len() {
        let agree = i < left.len() && j < right.len() && left[i] == right[j];
        if agree
            && steps
                .last()
                .is_some_and(|step| !(step.left.is_empty() && step.right.is_empty()))
        {
            steps.push(new());
        }
        let Some(step) = steps.last_mut() else { break };
        if agree {
            step.kept.push(left[i]);
            (i, j) = (i + 1, j + 1);
        } else if j >= right.len()
            || (i < left.len() && lengths[(i + 1) * width + j] >= lengths[i * width + j + 1])
        {
            step.left.push(left[i]);
            i += 1;
        } else {
            step.right.push(right[j]);
            j += 1;
        }
    }
    steps
}

/// The parts of `after` that `before` didn't say.
fn new_words(before: &str, after: &str) -> Vec<Range<usize>> {
    let whole = || std::iter::once(0..after.len()).collect();
    let (left, right): (Vec<_>, Vec<_>) = (
        before.split_word_bounds().collect(),
        after.split_word_bounds().collect(),
    );
    if left.len().max(right.len()) > MOST_ITEMS {
        return whole();
    }
    let mut ranges: Vec<Range<usize>> = Vec::new();
    let (mut at, mut common) = (0, 0);
    for step in steps(&left, &right) {
        let kept = step.kept.concat();
        at += kept.len();
        common += kept.trim().len();
        let new = step.right.concat();
        if !new.trim().is_empty() {
            match ranges.last_mut() {
                // Two changes with only a space between them read as one.
                Some(last) if at - last.end <= 1 => last.end = at + new.len(),
                _ => ranges.push(at..at + new.len()),
            }
        }
        at += new.len();
    }
    // Two sentences that share little are not an edit of one another.
    if common * 3 < after.trim().len() {
        whole()
    } else {
        ranges
    }
}

/// Each block of text, with where it starts.
fn lines(document: &Document) -> Vec<(String, usize)> {
    fn visit(document: &Document, node: &NodeRef, start: usize, lines: &mut Vec<(String, usize)>) {
        let mut at = start + usize::from(node.kind() != "doc");
        if node.is_textblock() {
            // Whatever isn't text is one letter here, as it is one position.
            if let Ok(text) = text_for_range(document, at..at + node.children.units()) {
                lines.push((text, at));
            }
        } else if node.known() && !node.is_atom() {
            for child in (0..node.open_children()).filter_map(|index| node.children.get(index)) {
                visit(document, child, at, lines);
                at += child.units();
            }
        }
    }
    let mut found = Vec::new();
    visit(document, &document.root, 0, &mut found);
    found
}

impl Changes {
    fn between(before: &Document, after: &Document) -> Self {
        let texts = |document| -> Vec<String> {
            lines(document).into_iter().map(|(text, _)| text).collect()
        };
        let (before, after) = (texts(before), texts(after));
        let mut found = HashMap::new();
        if before.len().max(after.len()) > MOST_ITEMS {
            return Self::default();
        }
        let left: Vec<_> = before.iter().map(String::as_str).collect();
        let right: Vec<_> = after.iter().map(String::as_str).collect();
        for step in steps(&left, &right) {
            let replaced = step.left.len() == step.right.len();
            for (index, text) in step.right.iter().enumerate() {
                if text.trim().is_empty() || left.contains(text) {
                    continue;
                }
                let parts = if replaced {
                    new_words(step.left[index], text)
                } else {
                    std::iter::once(0..text.len()).collect()
                };
                found.insert((*text).to_owned(), parts);
            }
        }
        Self {
            lines: found,
            places: Vec::new(),
        }
    }

    pub fn follow(&mut self, document: Option<&Document>) {
        self.places.clear();
        let Some(document) = document.filter(|_| !self.lines.is_empty()) else {
            return;
        };
        for (text, start) in lines(document) {
            for part in self.lines.get(&text).into_iter().flatten() {
                let mut at = part.start;
                // Each line of the block is drawn by itself.
                for piece in text[part.clone()].split_inclusive('\n') {
                    let said = piece.trim_end_matches('\n');
                    let from = start + text[..at].encode_utf16().count();
                    let to = from + said.encode_utf16().count();
                    if from < to {
                        self.places.push(from..to);
                    }
                    at += piece.len();
                }
            }
        }
    }
}

impl EditorPane {
    /// Marks what a change brought in, or nothing any more.
    pub fn show_changes(&mut self, change: Option<(Arc<str>, Arc<str>)>, cx: &mut Context<Self>) {
        let read = change.and_then(|(before, after)| {
            Some((Document::parse(before).ok()?, Document::parse(after).ok()?))
        });
        self.changes = read.map_or_else(Changes::default, |(before, after)| {
            Changes::between(&before, &after)
        });
        self.changes
            .follow(self.model.as_ref().map(|model| &model.document));
        cx.notify();
    }

    #[cfg(test)]
    pub fn marked_changes(&self) -> Vec<String> {
        let Some(model) = &self.model else {
            return Vec::new();
        };
        let text = |place: &Range<usize>| text_for_range(&model.document, place.clone()).unwrap();
        self.changes.places.iter().map(text).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::text_page;

    fn new_in(before: &str, after: &str, now: &str) -> Vec<String> {
        let read = |text: &str| Document::parse(text_page(text)).unwrap();
        let mut changes = Changes::between(&read(before), &read(after));
        let now = read(now);
        changes.follow(Some(&now));
        changes
            .places
            .iter()
            .map(|place| text_for_range(&now, place.clone()).unwrap())
            .collect()
    }

    #[test]
    fn only_the_new_words_of_a_line_are_marked() {
        let before = "# Plan\n\nWe start in May.\n\n- Budget";
        let after = "# Plan\n\nWe start in late June.\n\n- Budget\n- Ana é a dona 🎉";
        assert_eq!(
            new_in(before, after, after),
            ["late June", "Ana é a dona 🎉"]
        );
        // What was written since is not marked.
        let since = "# Plan\n\nWe start in late June, I think.\n\n- Budget\n- Ana é a dona 🎉";
        assert_eq!(new_in(before, after, since), ["Ana é a dona 🎉"]);
        assert_eq!(new_in(before, before, before), Vec::<String>::new());
    }

    #[test]
    fn another_sentence_is_marked_whole() {
        let after = "Nobody agreed on anything yet.";
        assert_eq!(new_in("We start in May.", after, after), [after]);
    }
}
