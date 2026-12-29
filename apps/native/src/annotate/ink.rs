//! What the person draws over the recorded screen, equal to
//! `apps/desktop/src/annotate/linux/ink.tsx`. The engine owns the mode and keeps
//! the strokes for the summary; this draws what the pointer does meanwhile.

use std::time::{Duration, Instant};

use anlg_annotate_engine::{AnnotateSurface, InkMode, overlay::Overlay};
use anlg_annotate_runtime::{ScrollUnit, wheel_clicks};
use gpui::{
    Context, Hsla, LineCap, LineJoin, MouseButton, MouseDownEvent, MouseExitEvent, MouseMoveEvent,
    MouseUpEvent, PathBuilder, PathStyle, Pixels, Point, Rgba, ScrollDelta, ScrollEvent,
    StrokeOptions, Window, canvas, point, prelude::*, px,
};

/// Does something with the overlay of the engine, away from the main thread,
/// which the overlay itself may wait for.
pub type Tell = std::rc::Rc<dyn Fn(Box<dyn FnOnce(&Overlay) + Send>)>;

const LINE_WIDTH: f32 = 4.5;
/// How long a lifted stroke stays, and then how long it takes to go.
const HOLD: Duration = Duration::from_millis(650);
const FADE: Duration = Duration::from_millis(650);

struct Stroke {
    points: Vec<Point<Pixels>>,
    lifted: Option<Instant>,
}

fn opacity(lifted_for: Duration) -> f32 {
    let fading = lifted_for.saturating_sub(HOLD);
    let left = 1. - (fading.as_secs_f32() / FADE.as_secs_f32()).min(1.);
    left * left
}

impl Stroke {
    fn opacity(&self) -> f32 {
        self.lifted.map_or(1., |lifted| opacity(lifted.elapsed()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pointer {
    Move,
    Down,
    Up,
    Leave,
}

impl Pointer {
    fn name(self) -> &'static str {
        match self {
            Self::Move => "move",
            Self::Down => "down",
            Self::Up => "up",
            Self::Leave => "leave",
        }
    }
}

pub struct Ink {
    tell: Tell,
    mode: InkMode,
    color: Hsla,
    /// The last one is being drawn while it is not lifted.
    strokes: Vec<Stroke>,
    /// The part of a wheel's click that was scrolled so far.
    wheel: (f64, f64),
}

impl Ink {
    pub fn new(tell: Tell) -> Self {
        Self {
            tell,
            mode: InkMode::Off,
            color: color(None),
            strokes: Vec::new(),
            wheel: (0., 0.),
        }
    }

    pub fn follow(&mut self, surface: &AnnotateSurface, cx: &mut Context<Self>) {
        self.color = color(surface.ink_color.as_deref());
        if surface.ink != self.mode {
            self.lift();
            self.mode = surface.ink;
        }
        cx.notify();
    }

    pub fn pointer(&mut self, kind: Pointer, at: Point<Pixels>, cx: &mut Context<Self>) {
        let (x, y) = (at.x.into(), at.y.into());
        (self.tell)(Box::new(move |overlay| overlay.pointer(kind.name(), x, y)));
        match (self.mode, kind) {
            (InkMode::Hover, Pointer::Move) => {
                if !self.extend(at) {
                    self.begin(at);
                }
            }
            (InkMode::Hover, Pointer::Leave) => self.lift(),
            (InkMode::Drag, Pointer::Down) => self.begin(at),
            (InkMode::Drag, Pointer::Move) => {
                self.extend(at);
            }
            (InkMode::Drag, Pointer::Up) => {
                self.extend(at);
                self.lift();
            }
            _ => return,
        }
        cx.notify();
    }

    fn live(&mut self) -> Option<&mut Stroke> {
        self.strokes
            .last_mut()
            .filter(|stroke| stroke.lifted.is_none())
    }

    fn begin(&mut self, at: Point<Pixels>) {
        self.lift();
        self.strokes.push(Stroke {
            points: vec![at],
            lifted: None,
        });
    }

    fn extend(&mut self, at: Point<Pixels>) -> bool {
        let live = self.live();
        let draws = live.is_some();
        if let Some(stroke) = live {
            stroke.points.push(at);
        }
        draws
    }

    fn lift(&mut self) {
        if let Some(stroke) = self.live() {
            stroke.lifted = Some(Instant::now());
        }
    }

    /// The engine lets a scroll through to the app underneath, and does again
    /// the whole clicks of the wheel that it adds up to.
    fn scroll(&mut self, delta: ScrollDelta) {
        let (unit, x, y) = match delta {
            ScrollDelta::Lines(lines) => (ScrollUnit::Lines, lines.x, lines.y),
            ScrollDelta::Pixels(pixels) => (ScrollUnit::Pixels, pixels.x.into(), pixels.y.into()),
        };
        let delta = (-f64::from(x), -f64::from(y));
        let (clicks, rest) = wheel_clicks(self.wheel, delta, unit);
        self.wheel = rest;
        (self.tell)(Box::new(move |overlay| {
            overlay.scroll(clicks.0.into(), clicks.1.into());
        }));
    }

    fn listen(this: gpui::Entity<Self>, window: &mut Window) {
        let ink = this.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
            if phase.bubble() {
                ink.update(cx, |ink, cx| ink.pointer(Pointer::Move, event.position, cx));
            }
        });
        let ink = this.clone();
        window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
            if !phase.bubble() {
                return;
            }
            ink.update(cx, |ink, cx| match event.button {
                MouseButton::Left => ink.pointer(Pointer::Down, event.position, cx),
                MouseButton::Right => (ink.tell)(Box::new(|overlay| overlay.escape())),
                _ => {}
            });
        });
        let ink = this.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
            if phase.bubble() && event.button == MouseButton::Left {
                ink.update(cx, |ink, cx| ink.pointer(Pointer::Up, event.position, cx));
            }
        });
        let ink = this.clone();
        window.on_mouse_event(move |event: &MouseExitEvent, phase, _, cx| {
            if phase.bubble() {
                ink.update(cx, |ink, cx| {
                    ink.pointer(Pointer::Leave, event.position, cx);
                });
            }
        });
        window.on_mouse_event(move |event: &ScrollEvent, phase, _, cx| {
            if phase.bubble() {
                this.update(cx, |ink, _| ink.scroll(event.delta));
            }
        });
    }
}

fn color(hex: Option<&str>) -> Hsla {
    let hex = anlg_annotate_runtime::ink_color(hex.unwrap_or_default());
    Rgba::try_from(hex).unwrap_or(gpui::rgb(0xff3b30)).into()
}

/// A line through the middles between the points, which pull it: smooth, and on
/// the pointer's path.
fn draw(points: &[Point<Pixels>], color: Hsla, window: &mut Window) {
    let (Some(&first), Some(&last)) = (points.first(), points.last()) else {
        return;
    };
    let round = StrokeOptions {
        line_width: LINE_WIDTH,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Default::default()
    };
    let mut path = PathBuilder::stroke(px(LINE_WIDTH)).with_style(PathStyle::Stroke(round));
    path.move_to(first);
    for pair in points.windows(2).skip(1) {
        path.curve_to((pair[0] + pair[1]) / 2., pair[0]);
    }
    if points.iter().all(|at| *at == first) {
        // A line without a length has no ends to draw.
        path.line_to(first + point(px(0.01), px(0.)));
    } else {
        path.line_to(last);
    }
    match path.build() {
        Ok(path) => window.paint_path(path, color),
        Err(error) => tracing::debug!(%error, "a stroke"),
    }
}

impl Render for Ink {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.strokes.retain(|stroke| stroke.opacity() > 0.);
        if self.strokes.iter().any(|stroke| stroke.lifted.is_some()) {
            window.request_animation_frame();
        }
        let this = cx.entity();
        canvas(
            |_, _, _| {},
            move |_, _, window, cx| {
                let ink = this.read(cx);
                let strokes: Vec<_> = ink
                    .strokes
                    .iter()
                    .map(|stroke| (stroke.points.clone(), ink.color.opacity(stroke.opacity())))
                    .collect();
                for (points, color) in strokes {
                    draw(&points, color, window);
                }
                Self::listen(this.clone(), window);
            },
        )
        .size_full()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lifted_stroke_stays_and_then_fades_away() {
        assert_eq!(opacity(Duration::ZERO), 1.);
        assert_eq!(opacity(HOLD), 1.);
        assert_eq!(opacity(HOLD + FADE / 2), 0.25);
        assert_eq!(opacity(HOLD + FADE), 0.);
    }

    #[gpui::test]
    fn draws_as_the_mode_says(cx: &mut gpui::TestAppContext) {
        let ink = cx.new(|_| Ink::new(std::rc::Rc::new(|_| {})));
        let at = |x: f32| point(px(x), px(5.));
        let strokes = |cx: &gpui::TestAppContext| {
            ink.read_with(cx, |ink, _| {
                let strokes = ink.strokes.iter();
                strokes
                    .map(|stroke| (stroke.points.len(), stroke.lifted.is_some()))
                    .collect::<Vec<_>>()
            })
        };
        let set = |cx: &mut gpui::TestAppContext, mode| {
            let surface = AnnotateSurface {
                ink: mode,
                ..Default::default()
            };
            ink.update(cx, |ink, cx| ink.follow(&surface, cx));
        };
        let draw = |cx: &mut gpui::TestAppContext, kinds: &[Pointer]| {
            ink.update(cx, |ink, cx| {
                for (x, kind) in kinds.iter().enumerate() {
                    ink.pointer(*kind, at(x as f32), cx);
                }
            });
        };
        use Pointer::{Down, Leave, Move, Up};

        draw(cx, &[Move, Down, Move, Up]);
        assert_eq!(strokes(cx), []);
        set(cx, InkMode::Hover);
        draw(cx, &[Move, Down, Up, Move, Leave, Move]);
        assert_eq!(strokes(cx), [(2, true), (1, false)]);
        set(cx, InkMode::Drag);
        draw(cx, &[Move, Down, Move, Up, Move]);
        assert_eq!(strokes(cx), [(2, true), (1, true), (3, true)]);
    }
}
