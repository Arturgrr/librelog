use std::sync::Arc;

const LIMIT: usize = 200;

#[derive(Clone, Debug)]
pub struct History<T> {
    past: Vec<Arc<T>>,
    present: Arc<T>,
    /// The next one to redo is the last.
    future: Vec<Arc<T>>,
}

impl<T> History<T> {
    pub fn new(present: T) -> Self {
        Self {
            past: Vec::new(),
            present: Arc::new(present),
            future: Vec::new(),
        }
    }

    pub fn present(&self) -> &Arc<T> {
        &self.present
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    pub fn commit(&mut self, next: T) {
        self.past
            .push(std::mem::replace(&mut self.present, Arc::new(next)));
        self.past.drain(..self.past.len().saturating_sub(LIMIT));
        self.future.clear();
    }

    pub fn undo(&mut self) {
        if let Some(previous) = self.past.pop() {
            self.future
                .push(std::mem::replace(&mut self.present, previous));
        }
    }

    pub fn redo(&mut self) {
        if let Some(next) = self.future.pop() {
            self.past.push(std::mem::replace(&mut self.present, next));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BoxKind, Color, Doc, Mark, Point, Rect, Shape, Style};

    #[test]
    fn undoes_and_redoes_adds_moves_restyles_crops_and_deletes_in_order() {
        let mark = Mark::new(
            Style::default(),
            Shape::Box {
                kind: BoxKind::Rect,
                from: Point::default(),
                to: Point::new(20.0, 20.0),
            },
        );
        let id = mark.id;
        let black = Style {
            color: Color::BLACK,
            ..Style::default()
        };
        let mut history = History::new(Doc::new(100, 100, 1.0));
        let mut docs = vec![history.present().clone()];
        let crop = Some(Rect::new(0.0, 0.0, 50.0, 50.0));
        type Step<'a> = &'a dyn Fn(&Doc) -> Option<Doc>;
        let steps: [Step; 5] = [
            &|doc| Some(doc.with_mark(mark.clone())),
            &|doc| doc.with_moved(id, 10.0, 0.0),
            &|doc| doc.with_style(id, black),
            &|doc| doc.with_crop(crop),
            &|doc| doc.without_mark(id),
        ];
        for step in steps {
            history.commit(step(history.present()).unwrap());
            docs.push(history.present().clone());
        }
        for doc in docs.iter().rev().skip(1) {
            history.undo();
            assert!(Arc::ptr_eq(history.present(), doc));
        }
        history.undo();
        assert!(Arc::ptr_eq(history.present(), &docs[0]));
        for doc in &docs[1..] {
            history.redo();
            assert!(Arc::ptr_eq(history.present(), doc));
        }
        assert_eq!(docs[3].marks[0].style, black);
        assert_eq!(
            docs[3].marks[0].shape,
            Shape::Box {
                kind: BoxKind::Rect,
                from: Point::new(10.0, 0.0),
                to: Point::new(30.0, 20.0),
            }
        );
    }

    #[test]
    fn drops_what_could_be_redone_after_a_new_change() {
        let mut history = History::new(0);
        history.commit(1);
        history.undo();
        assert!(history.can_redo());
        history.commit(2);
        assert!(!history.can_redo());
        for value in 0..250 {
            history.commit(value);
        }
        while history.can_undo() {
            history.undo();
        }
        assert_eq!(**history.present(), 49);
    }
}
