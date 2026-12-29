use std::ops::Range;

use gpui::Context;

use super::{
    clipboard::text_for_range,
    document::{Document, NodeRef},
    pane::EditorPane,
    sequence::Measured,
};
use crate::views::find::Query;

/// What is looked for in the text and where it is.
#[derive(Default)]
pub(super) struct Found {
    query: Query,
    pub places: Vec<Range<usize>>,
    pub at: usize,
}

/// Where the text that shows has it. What a closed section hides doesn't count.
fn places(document: &Document, query: &Query) -> Vec<Range<usize>> {
    fn visit(
        document: &Document,
        node: &NodeRef,
        start: usize,
        query: &Query,
        places: &mut Vec<Range<usize>>,
    ) {
        let mut at = start + usize::from(node.kind() != "doc");
        if node.is_textblock() {
            // Whatever isn't text is one letter here, as it is one position.
            let Ok(text) = text_for_range(document, at..at + node.children.units()) else {
                return;
            };
            let (mut byte, mut position) = (0, at);
            for place in query.places(&text) {
                let start = position + text[byte..place.start].encode_utf16().count();
                let end = start + text[place.clone()].encode_utf16().count();
                places.push(start..end);
                (byte, position) = (place.end, end);
            }
        } else if node.known() && !node.is_atom() {
            for child in (0..node.open_children()).filter_map(|index| node.children.get(index)) {
                visit(document, child, at, query, places);
                at += child.units();
            }
        }
    }
    let mut found = Vec::new();
    if !query.is_empty() {
        visit(document, &document.root, 0, query, &mut found);
    }
    found
}

impl EditorPane {
    /// Marks what is looked for and goes to one of the places. How many there are.
    pub fn find(&mut self, query: Query, at: usize, cx: &mut Context<Self>) -> usize {
        let moved = (&self.found.query, self.found.at) != (&query, at);
        let places = match &self.model {
            Some(model) => places(&model.document, &query),
            None => Vec::new(),
        };
        let at = at.min(places.len().saturating_sub(1));
        if moved && let Some(place) = places.get(at) {
            self.reveal(place.start);
        }
        self.found = Found { query, places, at };
        cx.notify();
        self.found.places.len()
    }

    /// Writes something else in the place in use, or in all of them.
    pub fn replace_found(&mut self, with: &str, all: bool, cx: &mut Context<Self>) {
        let Some(model) = &mut self.model else {
            return;
        };
        // The text may have changed since it was looked through.
        let places = places(&model.document, &self.found.query);
        let places = if all {
            &places[..]
        } else {
            places
                .get(self.found.at)
                .map_or(&[][..], std::slice::from_ref)
        };
        let before = model.revision;
        let result = model.transaction(|model| {
            for place in places.iter().rev() {
                model.replace_written_alike(place.clone(), with)?;
            }
            Ok(())
        });
        self.changed(before, result, cx);
    }
}
