/// A picture, video or annotation of the screen, whichever engine keeps it.
#[derive(Debug, Clone, PartialEq)]
pub enum LibraryItem<C, A> {
    Capture(C),
    Annotation(A),
}

/// Both together, newest first. `taken` and `made` say when, in milliseconds.
pub fn merge_captures<C, A>(
    captures: impl IntoIterator<Item = C>,
    annotations: impl IntoIterator<Item = A>,
    taken: impl Fn(&C) -> i64,
    made: impl Fn(&A) -> i64,
) -> Vec<LibraryItem<C, A>> {
    let captures = captures.into_iter().map(LibraryItem::Capture);
    let annotations = annotations.into_iter().map(LibraryItem::Annotation);
    let mut items: Vec<_> = captures.chain(annotations).collect();
    items.sort_by_key(|item| {
        std::cmp::Reverse(match item {
            LibraryItem::Capture(capture) => taken(capture),
            LibraryItem::Annotation(annotation) => made(annotation),
        })
    });
    items
}

#[cfg(test)]
mod tests {
    use super::{LibraryItem::*, merge_captures};

    #[test]
    fn lists_captures_and_annotations_together_newest_first() {
        let captures = [("old", 1), ("new", 3)];
        let items = merge_captures(captures, [("note", 2)], |c| c.1, |a| a.1);
        assert_eq!(
            items,
            [
                Capture(("new", 3)),
                Annotation(("note", 2)),
                Capture(("old", 1))
            ]
        );
    }
}
