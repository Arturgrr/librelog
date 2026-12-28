use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::{Backdrop, COLORS, Color};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    pub fn shifted(self, dx: f64, dy: f64) -> Self {
        Self::new(self.x + dx, self.y + dy)
    }

    pub fn distance(self, other: Self) -> f64 {
        (self.x - other.x).hypot(self.y - other.y)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Size {
    S,
    #[default]
    M,
    L,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    pub color: Color,
    pub size: Size,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            color: COLORS[0].0,
            size: Size::M,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    #[default]
    Select,
    Arrow,
    Line,
    Rect,
    Ellipse,
    Pen,
    Highlighter,
    Text,
    Pixelate,
    Counter,
    Crop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SegmentKind {
    Arrow,
    Line,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoxKind {
    Rect,
    Ellipse,
    Pixelate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StrokeKind {
    Pen,
    Highlighter,
}

/// In the picture's pixels.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Segment {
        kind: SegmentKind,
        from: Point,
        to: Point,
    },
    Box {
        kind: BoxKind,
        from: Point,
        to: Point,
    },
    Stroke {
        kind: StrokeKind,
        points: Vec<Point>,
    },
    Text {
        at: Point,
        text: String,
    },
    Counter {
        at: Point,
        value: u32,
    },
}

pub type MarkId = u64;

#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub id: MarkId,
    pub style: Style,
    pub shape: Shape,
}

const HIGHLIGHTER_FACTOR: f64 = 5.0;

pub const MIN_DRAG_PT: f64 = 4.0;
pub const HIT_SLOP_PT: f64 = 6.0;
pub const HANDLE_PT: f64 = 8.0;

pub fn text_px(size: Size, scale: f64) -> f64 {
    scale
        * match size {
            Size::S => 16.0,
            Size::M => 22.0,
            Size::L => 32.0,
        }
}

pub fn counter_radius(size: Size, scale: f64) -> f64 {
    scale
        * match size {
            Size::S => 11.0,
            Size::M => 14.0,
            Size::L => 19.0,
        }
}

impl Mark {
    pub fn new(style: Style, shape: Shape) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            style,
            shape,
        }
    }

    pub fn line_width(&self, scale: f64) -> f64 {
        let width = scale
            * match self.style.size {
                Size::S => 2.0,
                Size::M => 4.0,
                Size::L => 7.0,
            };
        match self.shape {
            Shape::Stroke {
                kind: StrokeKind::Highlighter,
                ..
            } => width * HIGHLIGHTER_FACTOR,
            _ => width,
        }
    }

    pub fn is_pixelate(&self) -> bool {
        matches!(
            self.shape,
            Shape::Box {
                kind: BoxKind::Pixelate,
                ..
            }
        )
    }

    pub fn translated(&self, dx: f64, dy: f64) -> Self {
        let mut mark = self.clone();
        let shift = |p: &mut Point| *p = p.shifted(dx, dy);
        match &mut mark.shape {
            Shape::Segment { from, to, .. } | Shape::Box { from, to, .. } => {
                shift(from);
                shift(to);
            }
            Shape::Stroke { points, .. } => points.iter_mut().for_each(shift),
            Shape::Text { at, .. } | Shape::Counter { at, .. } => shift(at),
        }
        mark
    }

    /// Smaller than this, a drag was a click.
    pub fn is_big_enough(&self, scale: f64) -> bool {
        let min = MIN_DRAG_PT * scale;
        match &self.shape {
            Shape::Segment { from, to, .. } => from.distance(*to) >= min,
            Shape::Box { from, to, .. } => {
                (to.x - from.x).abs() >= min && (to.y - from.y).abs() >= min
            }
            Shape::Stroke { points, .. } => !points.is_empty(),
            Shape::Text { text, .. } => !text.trim().is_empty(),
            Shape::Counter { .. } => true,
        }
    }
}

/// A picture's marks, crop and background. What changes it returns the changed
/// document, or `None` when there is nothing to change.
#[derive(Clone, Debug, PartialEq)]
pub struct Doc {
    pub width: f64,
    pub height: f64,
    /// Pixels per point of the screen it was taken on.
    pub scale: f64,
    pub marks: Vec<Arc<Mark>>,
    pub crop: Option<Rect>,
    pub backdrop: Backdrop,
    /// The shape of the picture with its background: `auto`, `16:9`…
    pub aspect: String,
}

impl Doc {
    pub fn new(width: u32, height: u32, scale: f64) -> Self {
        Self {
            width: width.into(),
            height: height.into(),
            scale,
            marks: Vec::new(),
            crop: None,
            backdrop: Backdrop::default(),
            aspect: "auto".into(),
        }
    }

    pub fn bounds(&self) -> Rect {
        Rect::new(0.0, 0.0, self.width, self.height)
    }

    pub fn mark(&self, id: MarkId) -> Option<&Arc<Mark>> {
        self.marks.iter().find(|mark| mark.id == id)
    }

    #[must_use]
    pub fn with_mark(&self, mark: Mark) -> Self {
        let mut doc = self.clone();
        doc.marks.push(Arc::new(mark));
        doc
    }

    #[must_use]
    pub fn with_replaced(&self, mark: Mark) -> Self {
        let mut doc = self.clone();
        if let Some(current) = doc.marks.iter_mut().find(|current| current.id == mark.id) {
            *current = Arc::new(mark);
        }
        doc
    }

    pub fn without_mark(&self, id: MarkId) -> Option<Self> {
        self.mark(id)?;
        let mut doc = self.clone();
        doc.marks.retain(|mark| mark.id != id);
        Some(doc)
    }

    pub fn with_crop(&self, crop: Option<Rect>) -> Option<Self> {
        (crop != self.crop).then(|| Self {
            crop,
            ..self.clone()
        })
    }

    pub fn with_moved(&self, id: MarkId, dx: f64, dy: f64) -> Option<Self> {
        let mark = self.mark(id)?;
        (dx != 0.0 || dy != 0.0).then(|| self.with_replaced(mark.translated(dx, dy)))
    }

    pub fn with_style(&self, id: MarkId, style: Style) -> Option<Self> {
        let mark = self.mark(id)?;
        (mark.style != style).then(|| {
            self.with_replaced(Mark {
                style,
                ..Mark::clone(mark)
            })
        })
    }

    pub fn with_text(&self, edit: &TextEdit) -> Option<Self> {
        let empty = edit.text.trim().is_empty();
        if let Some(mark) = edit.id.and_then(|id| self.mark(id))
            && let Shape::Text { at, text } = &mark.shape
        {
            if empty {
                return self.without_mark(mark.id);
            }
            return (*text != edit.text || mark.style != edit.style).then(|| {
                self.with_replaced(Mark {
                    id: mark.id,
                    style: edit.style,
                    shape: Shape::Text {
                        at: *at,
                        text: edit.text.clone(),
                    },
                })
            });
        }
        (!empty).then(|| {
            self.with_mark(Mark::new(
                edit.style,
                Shape::Text {
                    at: edit.at,
                    text: edit.text.clone(),
                },
            ))
        })
    }

    pub fn next_counter_value(&self) -> u32 {
        self.marks
            .iter()
            .filter_map(|mark| match mark.shape {
                Shape::Counter { value, .. } => Some(value),
                _ => None,
            })
            .max()
            .unwrap_or(0)
            + 1
    }
}

/// Text being typed; `id` is the mark it changes.
#[derive(Clone, Debug, PartialEq)]
pub struct TextEdit {
    pub id: Option<MarkId>,
    pub at: Point,
    pub text: String,
    pub style: Style,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(shape: Shape) -> Mark {
        Mark::new(Style::default(), shape)
    }

    fn points(mark: &Mark) -> Vec<Point> {
        match &mark.shape {
            Shape::Segment { from, to, .. } | Shape::Box { from, to, .. } => vec![*from, *to],
            Shape::Stroke { points, .. } => points.clone(),
            Shape::Text { at, .. } | Shape::Counter { at, .. } => vec![*at],
        }
    }

    #[test]
    fn moves_every_kind_as_a_whole() {
        let (from, to) = (Point::new(0.0, 0.0), Point::new(10.0, 10.0));
        let shapes = [
            Shape::Segment {
                kind: SegmentKind::Arrow,
                from,
                to,
            },
            Shape::Box {
                kind: BoxKind::Ellipse,
                from,
                to,
            },
            Shape::Stroke {
                kind: StrokeKind::Pen,
                points: vec![from, to],
            },
            Shape::Text {
                at: from,
                text: "hi".into(),
            },
            Shape::Counter { at: from, value: 1 },
        ];
        let doc = shapes
            .into_iter()
            .fold(Doc::new(100, 100, 1.0), |doc, shape| {
                doc.with_mark(mark(shape))
            });
        for mark in &doc.marks {
            let moved = doc.with_moved(mark.id, 5.0, -3.0).unwrap();
            let before = points(mark);
            assert_eq!(
                points(moved.mark(mark.id).unwrap()),
                before
                    .iter()
                    .map(|p| p.shifted(5.0, -3.0))
                    .collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn keeps_the_other_numbers_when_a_counter_is_deleted() {
        let mut doc = Doc::new(100, 100, 1.0);
        for _ in 0..3 {
            let value = doc.next_counter_value();
            doc = doc.with_mark(mark(Shape::Counter {
                at: Point::default(),
                value,
            }));
        }
        let doc = doc.without_mark(doc.marks[1].id).unwrap();
        let values: Vec<_> = doc
            .marks
            .iter()
            .map(|mark| match mark.shape {
                Shape::Counter { value, .. } => value,
                _ => 0,
            })
            .collect();
        assert_eq!(values, [1, 3]);
        assert_eq!(doc.next_counter_value(), 4);
    }

    #[test]
    fn commits_new_changed_and_emptied_text() {
        let empty = Doc::new(100, 100, 1.0);
        let edit = |id, text: &str| TextEdit {
            id,
            at: Point::new(1.0, 2.0),
            text: text.into(),
            style: Style::default(),
        };
        assert!(empty.with_text(&edit(None, "  \n ")).is_none());
        let doc = empty.with_text(&edit(None, "Hello")).unwrap();
        assert_eq!(doc.marks.len(), 1);
        let id = Some(doc.marks[0].id);
        let changed = doc.with_text(&edit(id, "Bye")).unwrap();
        assert_eq!(
            changed.marks[0].shape,
            Shape::Text {
                at: Point::new(1.0, 2.0),
                text: "Bye".into()
            }
        );
        assert!(doc.with_text(&edit(id, "")).unwrap().marks.is_empty());
        assert!(doc.with_text(&edit(id, "Hello")).is_none());
    }

    #[test]
    fn drops_drags_shorter_than_the_minimum_as_clicks() {
        let drag = |to| {
            mark(Shape::Box {
                kind: BoxKind::Rect,
                from: Point::default(),
                to: Point::new(to, to),
            })
        };
        assert!(!drag(7.0).is_big_enough(2.0));
        assert!(drag(8.0).is_big_enough(2.0));
    }
}
