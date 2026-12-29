use std::f64::consts::FRAC_PI_4;
use std::sync::Arc;

use crate::{
    BoxKind, Doc, Mark, MarkId, Point, Rect, SegmentKind, Shape, Size, counter_radius, text_px,
};

/// The width of a line of text in the marks' font, at a size in pixels.
pub type Measure<'a> = &'a dyn Fn(&str, f64) -> f64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    Nw,
    N,
    Ne,
    E,
    Se,
    S,
    Sw,
    W,
    From,
    To,
}

impl Handle {
    fn west(self) -> bool {
        matches!(self, Self::Nw | Self::W | Self::Sw)
    }

    fn east(self) -> bool {
        matches!(self, Self::Ne | Self::E | Self::Se)
    }

    fn north(self) -> bool {
        matches!(self, Self::Nw | Self::N | Self::Ne)
    }

    fn south(self) -> bool {
        matches!(self, Self::Sw | Self::S | Self::Se)
    }
}

const HEAD_ANGLE: f64 = 0.5;
const HEAD_LENGTH: f64 = 4.0;
const LINE_HEIGHT: f64 = 1.2;
const MIN_CROP_PT: f64 = 8.0;

/// Halves go up, also below zero, as in JavaScript.
pub(crate) fn round(value: f64) -> f64 {
    (value + 0.5).floor()
}

/// The two ends of an arrow's head; its tip is `to`.
pub fn arrow_head(from: Point, to: Point, width: f64) -> [Point; 2] {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    let length = dx.hypot(dy).max(f64::EPSILON);
    let head = (HEAD_LENGTH * width).min(length * 0.5);
    let (ux, uy) = (dx / length, dy / length);
    [HEAD_ANGLE, -HEAD_ANGLE].map(|turn| {
        let (sin, cos) = turn.sin_cos();
        to.shifted((-ux * cos + uy * sin) * head, (-ux * sin - uy * cos) * head)
    })
}

/// `to`, turned to the nearest 45° around `from`.
pub fn constrain_angle(from: Point, to: Point) -> Point {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    let angle = round(dy.atan2(dx) / FRAC_PI_4) * FRAC_PI_4;
    let length = dx.hypot(dy);
    let snap = |value: f64| if value.abs() < 1e-9 { 0.0 } else { value };
    from.shifted(snap(angle.cos() * length), snap(angle.sin() * length))
}

pub fn constrain_square(from: Point, to: Point) -> Point {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    let side = dx.abs().max(dy.abs());
    from.shifted(
        if dx < 0.0 { -side } else { side },
        if dy < 0.0 { -side } else { side },
    )
}

pub fn distance_to_segment(p: Point, a: Point, b: Point) -> f64 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let length_sq = dx * dx + dy * dy;
    let t = if length_sq == 0.0 {
        0.0
    } else {
        (((p.x - a.x) * dx + (p.y - a.y) * dy) / length_sq).clamp(0.0, 1.0)
    };
    p.distance(a.shifted(t * dx, t * dy))
}

impl Rect {
    pub fn between(a: Point, b: Point) -> Self {
        Self::new(
            a.x.min(b.x),
            a.y.min(b.y),
            (b.x - a.x).abs(),
            (b.y - a.y).abs(),
        )
    }

    pub fn right(self) -> f64 {
        self.x + self.width
    }

    pub fn bottom(self) -> f64 {
        self.y + self.height
    }

    pub fn inflated(self, by: f64) -> Self {
        Self::new(
            self.x - by,
            self.y - by,
            self.width + by * 2.0,
            self.height + by * 2.0,
        )
    }

    pub fn contains(self, p: Point) -> bool {
        p.x >= self.x && p.y >= self.y && p.x <= self.right() && p.y <= self.bottom()
    }

    pub fn intersects(self, other: Self) -> bool {
        self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }

    pub fn corners(self) -> [Point; 4] {
        [
            Point::new(self.x, self.y),
            Point::new(self.right(), self.y),
            Point::new(self.right(), self.bottom()),
            Point::new(self.x, self.bottom()),
        ]
    }

    pub fn corner_handles(self) -> Vec<(Handle, Point)> {
        [Handle::Nw, Handle::Ne, Handle::Se, Handle::Sw]
            .into_iter()
            .zip(self.corners())
            .collect()
    }

    /// The corners and the middle of the sides.
    pub fn handles(self) -> Vec<(Handle, Point)> {
        let (x, y) = (self.x + self.width / 2.0, self.y + self.height / 2.0);
        let mut handles = self.corner_handles();
        handles.extend([
            (Handle::N, Point::new(x, self.y)),
            (Handle::E, Point::new(self.right(), y)),
            (Handle::S, Point::new(x, self.bottom())),
            (Handle::W, Point::new(self.x, y)),
        ]);
        handles
    }

    pub fn resized(self, handle: Handle, p: Point) -> Self {
        let (mut left, mut top) = (self.x, self.y);
        let (mut right, mut bottom) = (self.right(), self.bottom());
        if handle.west() {
            left = p.x;
        }
        if handle.east() {
            right = p.x;
        }
        if handle.north() {
            top = p.y;
        }
        if handle.south() {
            bottom = p.y;
        }
        Self::between(Point::new(left, top), Point::new(right, bottom))
    }

    /// The part inside a picture, in whole pixels.
    pub fn clamped(self, width: f64, height: f64) -> Self {
        let within = |value: f64, max: f64| round(value.min(max).max(0.0));
        let (x0, y0) = (within(self.x, width), within(self.y, height));
        let (x1, y1) = (within(self.right(), width), within(self.bottom(), height));
        Self::new(x0, y0, x1 - x0, y1 - y0)
    }

    pub fn moved_within(self, dx: f64, dy: f64, width: f64, height: f64) -> Self {
        Self {
            x: round((self.x + dx).min(width - self.width).max(0.0)),
            y: round((self.y + dy).min(height - self.height).max(0.0)),
            ..self
        }
    }
}

pub fn handle_at(handles: &[(Handle, Point)], p: Point, radius: f64) -> Option<Handle> {
    handles
        .iter()
        .rev()
        .find(|(_, point)| (p.x - point.x).abs() <= radius && (p.y - point.y).abs() <= radius)
        .map(|(handle, _)| *handle)
}

/// Cuts the corners off a hand-drawn line, twice.
pub fn smooth_points(points: &[Point]) -> Vec<Point> {
    let mut current = points.to_vec();
    for _ in 0..2 {
        let [first, .., last] = current[..] else {
            break;
        };
        if current.len() < 3 {
            break;
        }
        let mut next = vec![first];
        for pair in current.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            next.extend([
                Point::new(a.x * 0.75 + b.x * 0.25, a.y * 0.75 + b.y * 0.25),
                Point::new(a.x * 0.25 + b.x * 0.75, a.y * 0.25 + b.y * 0.75),
            ]);
        }
        next.push(last);
        current = next;
    }
    current
}

pub fn text_line_height(px: f64) -> f64 {
    px * LINE_HEIGHT
}

pub fn text_bounds(at: Point, text: &str, size: Size, scale: f64, measure: Measure) -> Rect {
    let px = text_px(size, scale);
    let width = text
        .split('\n')
        .map(|line| measure(line, px))
        .fold(px * 0.3, f64::max);
    let lines = text.split('\n').count() as f64;
    Rect::new(at.x, at.y, width, lines * text_line_height(px))
}

fn distance_to_ellipse(p: Point, rect: Rect) -> f64 {
    let (rx, ry) = (rect.width / 2.0, rect.height / 2.0);
    if rx == 0.0 || ry == 0.0 {
        let [start, _, end, _] = rect.corners();
        return distance_to_segment(p, start, end);
    }
    let (dx, dy) = (p.x - (rect.x + rx), p.y - (rect.y + ry));
    let k = (dx / rx).hypot(dy / ry);
    if k == 0.0 {
        return rx.min(ry);
    }
    let r = dx.hypot(dy);
    (r - r / k).abs()
}

impl Mark {
    pub fn bounds(&self, scale: f64, measure: Measure) -> Rect {
        let width = self.line_width(scale);
        match &self.shape {
            Shape::Segment { kind, from, to } => {
                let head = match kind {
                    SegmentKind::Arrow => width * HEAD_LENGTH,
                    SegmentKind::Line => 0.0,
                };
                Rect::between(*from, *to).inflated(head + width)
            }
            Shape::Box { kind, from, to } => {
                let pad = if *kind == BoxKind::Pixelate {
                    0.0
                } else {
                    width
                };
                Rect::between(*from, *to).inflated(pad)
            }
            Shape::Stroke { points, .. } => {
                let first = points.first().copied().unwrap_or_default();
                let (min, max) = points.iter().fold((first, first), |(min, max), p| {
                    (
                        Point::new(min.x.min(p.x), min.y.min(p.y)),
                        Point::new(max.x.max(p.x), max.y.max(p.y)),
                    )
                });
                Rect::between(min, max).inflated(width)
            }
            Shape::Text { at, text } => {
                text_bounds(*at, text, self.style.size, scale, measure).inflated(scale * 2.0)
            }
            Shape::Counter { at, .. } => {
                let r = counter_radius(self.style.size, scale);
                Rect::new(at.x - r, at.y - r, r * 2.0, r * 2.0)
            }
        }
    }

    pub fn is_hit(&self, p: Point, slop: f64, scale: f64, measure: Measure) -> bool {
        let width = self.line_width(scale);
        let reach = width / 2.0 + slop;
        match &self.shape {
            Shape::Segment { kind, from, to } => {
                distance_to_segment(p, *from, *to) <= reach
                    || *kind == SegmentKind::Arrow
                        && arrow_head(*from, *to, width)
                            .iter()
                            .any(|side| distance_to_segment(p, *to, *side) <= reach)
            }
            Shape::Box { kind, from, to } => {
                let rect = Rect::between(*from, *to);
                match kind {
                    BoxKind::Pixelate => rect.inflated(slop).contains(p),
                    BoxKind::Ellipse => distance_to_ellipse(p, rect) <= reach,
                    BoxKind::Rect => {
                        let corners = rect.corners();
                        (0..4).any(|i| {
                            distance_to_segment(p, corners[i], corners[(i + 1) % 4]) <= reach
                        })
                    }
                }
            }
            Shape::Stroke { points, .. } => match points[..] {
                [point] => p.distance(point) <= reach,
                _ => points
                    .windows(2)
                    .any(|pair| distance_to_segment(p, pair[0], pair[1]) <= reach),
            },
            Shape::Text { at, text } => text_bounds(*at, text, self.style.size, scale, measure)
                .inflated(slop)
                .contains(p),
            Shape::Counter { at, .. } => {
                p.distance(*at) <= counter_radius(self.style.size, scale) + slop
            }
        }
    }

    pub fn handles(&self) -> Vec<(Handle, Point)> {
        match &self.shape {
            Shape::Segment { from, to, .. } => vec![(Handle::From, *from), (Handle::To, *to)],
            Shape::Box { from, to, .. } => Rect::between(*from, *to).corner_handles(),
            _ => Vec::new(),
        }
    }

    pub fn resized(&self, handle: Handle, p: Point, constrain: bool) -> Self {
        let mut mark = self.clone();
        match &mut mark.shape {
            Shape::Segment { from, to, .. } => {
                let end = |other| {
                    if constrain {
                        constrain_angle(other, p)
                    } else {
                        p
                    }
                };
                match handle {
                    Handle::From => *from = end(*to),
                    Handle::To => *to = end(*from),
                    _ => {}
                }
            }
            Shape::Box { from, to, .. } => {
                let rect = Rect::between(*from, *to);
                *from = Point::new(
                    if handle.west() { rect.right() } else { rect.x },
                    if handle.north() {
                        rect.bottom()
                    } else {
                        rect.y
                    },
                );
                *to = if constrain {
                    constrain_square(*from, p)
                } else {
                    p
                };
            }
            _ => {}
        }
        mark
    }
}

pub fn crop_is_big_enough(rect: Rect, scale: f64) -> bool {
    let min = MIN_CROP_PT * scale;
    rect.width >= min && rect.height >= min
}

/// The side of the squares that hide `rect`.
pub fn pixel_block(rect: Rect) -> f64 {
    round(rect.width.min(rect.height) / 12.0).max(8.0)
}

impl Doc {
    /// The top-most mark at `p`.
    pub fn hit(&self, p: Point, slop: f64, measure: Measure) -> Option<MarkId> {
        self.marks
            .iter()
            .rev()
            .find(|mark| mark.is_hit(p, slop, self.scale, measure))
            .map(|mark| mark.id)
    }

    /// The part of the picture that is kept.
    pub fn kept(&self) -> Rect {
        self.crop.unwrap_or(self.bounds())
    }

    pub fn marks_in(&self, rect: Rect, measure: Measure) -> impl Iterator<Item = &Arc<Mark>> {
        self.marks
            .iter()
            .filter(move |mark| mark.bounds(self.scale, measure).intersects(rect))
    }
}

#[cfg(test)]
pub(crate) fn approximate_measure(text: &str, px: f64) -> f64 {
    text.encode_utf16().count() as f64 * px * 0.6
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Style;

    fn assert_close(a: f64, b: f64) {
        assert!((a - b).abs() < 0.005, "{a} is not {b}");
    }

    fn boxed(kind: BoxKind, from: Point, to: Point) -> Mark {
        Mark::new(Style::default(), Shape::Box { kind, from, to })
    }

    const ORIGIN: Point = Point::new(0.0, 0.0);

    #[test]
    fn opens_the_head_half_a_radian_either_side_four_line_widths_long() {
        let [left, right] = arrow_head(ORIGIN, Point::new(100.0, 0.0), 4.0);
        assert_close(left.x, 100.0 - 16.0 * 0.5_f64.cos());
        assert_close(right.x, 100.0 - 16.0 * 0.5_f64.cos());
        assert_close(left.y.abs(), 16.0 * 0.5_f64.sin());
        assert_close(left.y, -right.y);
    }

    #[test]
    fn caps_the_head_at_half_a_short_arrow() {
        let tip = Point::new(20.0, 0.0);
        let [left, _] = arrow_head(ORIGIN, tip, 4.0);
        assert_close(left.distance(tip), 10.0);
    }

    #[test]
    fn snaps_lines_to_45_degrees_and_keeps_their_length() {
        let flat = constrain_angle(ORIGIN, Point::new(100.0, 30.0));
        assert_eq!(flat.y, 0.0);
        assert_close(flat.x, 100.0_f64.hypot(30.0));
        let diagonal = constrain_angle(ORIGIN, Point::new(100.0, 90.0));
        assert_close(diagonal.x, diagonal.y);
    }

    #[test]
    fn makes_boxes_square_in_the_drags_direction() {
        assert_eq!(
            constrain_square(Point::new(10.0, 10.0), Point::new(60.0, -10.0)),
            Point::new(60.0, -40.0)
        );
    }

    #[test]
    fn hits_the_top_most_mark_within_the_slop() {
        let square = || boxed(BoxKind::Rect, ORIGIN, Point::new(100.0, 100.0));
        let doc = Doc::new(500, 500, 2.0)
            .with_mark(square())
            .with_mark(square());
        let hit = |x| doc.hit(Point::new(x, 50.0), 12.0, &approximate_measure);
        let above = Some(doc.marks[1].id);
        assert_eq!(hit(0.0), above);
        assert_eq!(hit(-14.0), above);
        assert_eq!(hit(-30.0), None);
        assert_eq!(hit(50.0), None);
    }

    #[test]
    fn moves_a_box_corner_and_keeps_the_opposite_one() {
        let mark = boxed(
            BoxKind::Pixelate,
            Point::new(10.0, 10.0),
            Point::new(110.0, 60.0),
        );
        let resized = mark.resized(Handle::Nw, Point::new(0.0, 30.0), false);
        assert_eq!(
            resized.bounds(1.0, &approximate_measure),
            Rect::new(0.0, 30.0, 110.0, 30.0)
        );
    }

    #[test]
    fn moves_one_end_of_a_line_constrained_with_shift() {
        let line = Mark::new(
            Style::default(),
            Shape::Segment {
                kind: SegmentKind::Arrow,
                from: ORIGIN,
                to: Point::new(50.0, 0.0),
            },
        );
        let resized = line.resized(Handle::To, Point::new(100.0, 10.0), true);
        let Shape::Segment { from, to, .. } = resized.shape else {
            panic!("still a line");
        };
        assert_eq!(from, ORIGIN);
        assert_eq!(to.y, 0.0);
        assert_close(to.x, 100.0_f64.hypot(10.0));
    }

    #[test]
    fn pixelates_by_a_twelfth_of_the_shorter_side_never_under_8_px() {
        assert_eq!(pixel_block(Rect::new(0.0, 0.0, 60.0, 40.0)), 8.0);
        assert_eq!(pixel_block(Rect::new(0.0, 0.0, 600.0, 240.0)), 20.0);
    }

    #[test]
    fn keeps_the_crops_size_and_leaves_marks_outside_it_out() {
        let counter = |at, value| Mark::new(Style::default(), Shape::Counter { at, value });
        let crop = Rect::new(100.0, 100.0, 80.0, 60.0);
        let doc = Doc::new(500, 500, 1.0)
            .with_mark(counter(Point::new(120.0, 120.0), 1))
            .with_mark(counter(Point::new(400.0, 400.0), 2))
            .with_crop(Some(crop))
            .unwrap();
        assert_eq!(doc.kept(), crop);
        let ids: Vec<_> = doc
            .marks_in(crop, &approximate_measure)
            .map(|mark| mark.id)
            .collect();
        assert_eq!(ids, [doc.marks[0].id]);
    }

    #[test]
    fn keeps_a_crop_inside_the_picture() {
        let crop = Rect::new(10.0, 10.0, 50.0, 40.0);
        assert_eq!(
            crop.resized(Handle::E, Point::new(140.6, 5.0))
                .clamped(100.0, 100.0),
            Rect::new(10.0, 10.0, 90.0, 40.0)
        );
        assert_eq!(
            crop.moved_within(500.0, -500.0, 100.0, 100.0),
            Rect::new(50.0, 0.0, 50.0, 40.0)
        );
    }
}
