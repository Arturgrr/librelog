//! Selecting with the pointer from texts that are only shown, over several of
//! them, to copy a part.

use std::{cell::RefCell, ops::Range, rc::Rc};

use gpui::{
    ClipboardItem, Div, EntityId, FocusHandle, HighlightStyle, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, Pixels, Point, SharedString, Stateful, StyledText, TextLayout,
    Window, prelude::*, px,
};

use super::{text::TextBuffer, theme::text_selection};

struct Piece {
    id: SharedString,
    text: SharedString,
    layout: TextLayout,
    /// It is in the same line as the one before, as the cells of a table.
    beside: bool,
}

/// A place in one of the texts.
type Place = (SharedString, usize);

#[derive(Default)]
struct Inner {
    /// The texts of the last frame, in order.
    pieces: Vec<Piece>,
    /// Where the pointer went down, and where it is.
    from: Option<Place>,
    to: Option<Place>,
    drags: bool,
    /// How far the frame that is being drawn is through the selection.
    passing: Passing,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Passing {
    #[default]
    Before,
    Inside,
    After,
}

/// What is selected of the texts of one view.
#[derive(Clone, Default)]
pub struct Selection(Rc<RefCell<Inner>>);

impl Inner {
    fn at(&self, place: &Place) -> Option<usize> {
        self.pieces.iter().position(|piece| piece.id == place.0)
    }

    /// Both ends as they come in the texts.
    fn ends(&self) -> Option<((usize, usize), (usize, usize))> {
        let (from, to) = (self.from.as_ref()?, self.to.as_ref()?);
        let from = (self.at(from)?, from.1);
        let to = (self.at(to)?, to.1);
        (from != to).then(|| (from.min(to), from.max(to)))
    }

    /// The place that is closest to a point.
    fn place(&self, point: Point<Pixels>) -> Option<Place> {
        let away = |low: Pixels, high: Pixels, at: Pixels| (low - at).max(at - high).max(px(0.));
        let piece = self.pieces.iter().min_by_key(|piece| {
            let bounds = piece.layout.bounds();
            let distance = |pixels: Pixels| (f32::from(pixels) * 10.) as i64;
            (
                distance(away(bounds.top(), bounds.bottom(), point.y)),
                distance(away(bounds.left(), bounds.right(), point.x)),
            )
        })?;
        let at = if point.y > piece.layout.bounds().bottom() {
            piece.text.len()
        } else {
            match piece.layout.index_for_position(point) {
                Ok(at) | Err(at) => at,
            }
        };
        Some((piece.id.clone(), at.min(piece.text.len())))
    }

    fn text(&self) -> Option<String> {
        let (from, to) = self.ends()?;
        let mut out = String::new();
        for (at, piece) in self.pieces.iter().enumerate().take(to.0 + 1).skip(from.0) {
            if at > from.0 {
                out.push(if piece.beside { '\t' } else { '\n' });
            }
            let start = if at == from.0 { from.1 } else { 0 };
            let end = if at == to.0 { to.1 } else { piece.text.len() };
            out.push_str(piece.text.get(start..end)?);
        }
        Some(out)
    }
}

/// The nearest place where a letter starts.
fn whole(text: &str, mut at: usize) -> usize {
    at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

impl Selection {
    /// Called before the texts are drawn, which then come in order.
    pub fn begin(&self) {
        let inner = &mut *self.0.borrow_mut();
        // The answer that grows keeps its selection, and one that is gone doesn't.
        let known = |place: &Option<Place>| place.as_ref().is_none_or(|it| inner.at(it).is_some());
        if !(known(&inner.from) && known(&inner.to)) {
            inner.from = None;
            inner.to = None;
        }
        inner.pieces.clear();
        inner.passing = Passing::Before;
    }

    /// What is selected of the next text.
    fn part(&self, id: &SharedString, text: &str) -> Option<Range<usize>> {
        let inner = &mut *self.0.borrow_mut();
        let (Some(from), Some(to)) = (&inner.from, &inner.to) else {
            return None;
        };
        if from == to || inner.passing == Passing::After {
            return None;
        }
        let ends: Vec<_> = [from, to]
            .into_iter()
            .filter(|place| place.0 == *id)
            .map(|place| whole(text, place.1))
            .collect();
        let (start, end) = match (inner.passing, &ends[..]) {
            (_, [one, other]) => {
                inner.passing = Passing::After;
                (*one.min(other), *one.max(other))
            }
            (Passing::Inside, [at]) => {
                inner.passing = Passing::After;
                (0, *at)
            }
            (_, [at]) => {
                inner.passing = Passing::Inside;
                (*at, text.len())
            }
            (Passing::Inside, _) => (0, text.len()),
            _ => return None,
        };
        (start < end).then_some(start..end)
    }

    /// The text with what is selected of it marked.
    pub fn draw(
        &self,
        id: SharedString,
        text: SharedString,
        beside: bool,
        highlights: impl IntoIterator<Item = (Range<usize>, HighlightStyle)>,
        window: &Window,
    ) -> StyledText {
        let selected = self.part(&id, &text).map(|range| {
            let style = HighlightStyle {
                background_color: Some(text_selection(window)),
                ..HighlightStyle::default()
            };
            (range, style)
        });
        let styled = StyledText::new(text.clone())
            .with_highlights(gpui::combine_highlights(highlights, selected));
        self.0.borrow_mut().pieces.push(Piece {
            id,
            text,
            layout: styled.layout().clone(),
            beside,
        });
        styled
    }

    pub fn text(&self) -> Option<String> {
        self.0.borrow().text()
    }

    fn press(&self, event: &MouseDownEvent) {
        let inner = &mut *self.0.borrow_mut();
        let place = inner.place(event.position);
        inner.drags = event.click_count == 1;
        (inner.from, inner.to) = (place.clone(), None);
        let Some((id, at)) = place.filter(|_| event.click_count > 1) else {
            return;
        };
        let Some(piece) = inner.pieces.iter().find(|piece| piece.id == id) else {
            return;
        };
        let range = if event.click_count == 2 {
            TextBuffer::new(piece.text.to_string()).word_range(at)
        } else {
            0..piece.text.len()
        };
        inner.from = Some((id.clone(), range.start));
        inner.to = Some((id, range.end));
    }

    /// Whether it changed.
    fn drag(&self, event: &MouseMoveEvent) -> bool {
        let inner = &mut *self.0.borrow_mut();
        if !inner.drags {
            return false;
        }
        if event.pressed_button != Some(MouseButton::Left) {
            inner.drags = false;
            return false;
        }
        let place = inner.place(event.position);
        if inner.to == place || (inner.to.is_none() && inner.from == place) {
            return false;
        }
        inner.to = place;
        true
    }

    /// Lets the person select over the texts that are inside `area`, which belong
    /// to a view.
    pub fn over(&self, area: Stateful<Div>, focus: &FocusHandle, view: EntityId) -> Stateful<Div> {
        let (pressed, moved, copied) = (self.clone(), self.clone(), self.clone());
        let (taken, held) = (focus.clone(), focus.clone());
        area.track_focus(focus)
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                let had = pressed.text().is_some();
                pressed.press(event);
                // A press alone leaves the keyboard where it is.
                window.prevent_default();
                if pressed.text().is_some() {
                    window.focus(&taken, cx);
                } else if !had {
                    return;
                }
                cx.notify(view);
            })
            .on_mouse_move(move |event, window, cx| {
                if moved.drag(event) {
                    window.focus(&held, cx);
                    cx.notify(view);
                }
            })
            .on_key_down(move |event: &KeyDownEvent, _, cx| {
                let keys = &event.keystroke;
                if keys.modifiers.secondary(cx)
                    && keys.key == "c"
                    && let Some(text) = copied.text()
                {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    cx.stop_propagation();
                }
            })
    }
}
