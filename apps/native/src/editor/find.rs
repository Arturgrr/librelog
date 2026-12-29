use std::ops::Range;

use gpui::Context;

use super::{
    clipboard::text_for_range,
    document::{Document, NodeId, NodeRef},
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
    /// The closed sections that are open to show the place in use.
    shown: Vec<NodeId>,
}

/// Where the text has it, also in the sections that are closed.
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
            for child in (0..node.children.len()).filter_map(|index| node.children.get(index)) {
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

/// The closed sections that hide a position.
fn hiding(document: &Document, position: usize) -> Vec<NodeId> {
    let Ok(resolved) = document.resolve(position) else {
        return Vec::new();
    };
    let above = 1..resolved.path.len();
    above
        .filter_map(|depth| {
            let node = document.node(&resolved.path[..depth])?;
            (node.is_closed() && resolved.path[depth] > 0).then_some(node.id)
        })
        .collect()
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
        let place = places.get(at).map(|place| place.start);
        let mut shown = std::mem::take(&mut self.found.shown);
        if moved {
            shown = self.show_place(place, shown);
        }
        self.found = Found {
            query,
            places,
            at,
            shown,
        };
        cx.notify();
        self.found.places.len()
    }

    /// Goes to a place, opening what hides it, and closes what was open for the
    /// one before. The person's own text stays as it was stored.
    fn show_place(&mut self, place: Option<usize>, shown: Vec<NodeId>) -> Vec<NodeId> {
        let Some(model) = &mut self.model else {
            return Vec::new();
        };
        let writing = model.document.resolve(model.selection.head);
        let writing = writing.map_or_else(|_| Vec::new(), |it| it.path);
        let left: Vec<_> = shown
            .iter()
            .copied()
            .filter(|id| {
                let path = model.document.path_of(*id);
                path.is_some_and(|path| place.is_some() || !writing.starts_with(&path))
            })
            .collect();
        model.show_sections(&left, false);
        let hidden = place.map_or_else(Vec::new, |place| hiding(&model.document, place));
        model.show_sections(&hidden, true);
        if !(left.is_empty() && hidden.is_empty()) {
            self.sections_changed();
        }
        if let Some(place) = place {
            self.reveal(place);
        }
        hidden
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
