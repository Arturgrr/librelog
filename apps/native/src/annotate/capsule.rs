//! The small plate that says that the screen is being recorded, and then how the
//! annotation came out, equal to `apps/desktop/src/annotate/linux/capsule.tsx`.
//! The engine owns what it shows and closes it; this one only tells it what was
//! pressed.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use anlg_annotate_engine::{AnnotateSurface, CapsuleLabels, CapsuleStage};
use gpui::{
    AnyElement, BoxShadow, Context, Div, FontFeatures, FontWeight, Hsla, SharedString, Stateful,
    Task, Window, black, div, point, prelude::*, px, relative, rgb, svg, white,
};

use super::ink::Tell;
use crate::{
    dictation::hud::spring::{REDUCED_FADE, Spring, SpringSpec},
    i18n::tr,
    ui::{
        a11y::Accessible as _,
        theme::{MEDIUM, SANS, is_dark, radius},
    },
};

const HEIGHT: f32 = 26.;
const BUTTON: f32 = 22.;
const RECORDING: f32 = 200.;
const ASKING: f32 = 204.;
const COMPACT: f32 = 76.;
const RED: u32 = 0xff3b30;
/// How it comes and how it changes its width.
const MOVES: SpringSpec = SpringSpec {
    duration: 0.3,
    bounce: 0.15,
};
/// How the check and the warning come.
const GLYPH: SpringSpec = SpringSpec {
    duration: 0.16,
    bounce: 0.3,
};
const TICK: Duration = Duration::from_millis(250);
/// The light of the trace: how wide it is, its way and how long it takes.
const LIGHT: (f32, f32, f64) = (16., 44., 1.1);

pub struct Capsule {
    tell: Tell,
    surface: AnnotateSurface,
    level: f32,
    shows: Spring,
    width: Spring,
    glyph: Spring,
    /// How long the annotation is being prepared, in seconds.
    prepares: f64,
    advanced: Instant,
    _ticks: Task<()>,
}

impl Capsule {
    pub fn new(tell: Tell, cx: &mut Context<Self>) -> Self {
        Self {
            tell,
            surface: AnnotateSurface::default(),
            level: 0.,
            shows: Spring::new(0.),
            width: Spring::new(RECORDING.into()),
            glyph: Spring::new(0.05),
            prepares: 0.,
            advanced: Instant::now(),
            _ticks: cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(TICK).await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        return;
                    }
                }
            }),
        }
    }

    pub fn follow(&mut self, surface: &AnnotateSurface, cx: &mut Context<Self>) {
        if self.surface.stage != surface.stage {
            self.glyph.jump(0.05);
            self.prepares = 0.;
        }
        self.surface = surface.clone();
        cx.notify();
    }

    /// How loud the narration is, from 0 to 1.
    pub fn hear(&mut self, level: f32, cx: &mut Context<Self>) {
        self.level = level.clamp(0., 1.);
        cx.notify();
    }

    /// It comes on the screen now.
    pub fn appear(&mut self, cx: &mut Context<Self>) {
        self.shows.jump(0.);
        self.advanced = Instant::now();
        cx.notify();
    }

    /// Advances by `time` seconds. True while something still moves.
    pub fn advance(&mut self, time: f64, still: bool) -> bool {
        let width = match self.surface.stage {
            CapsuleStage::Recording if self.surface.asking => ASKING,
            CapsuleStage::Recording => RECORDING,
            _ => COMPACT,
        };
        if still {
            self.width.jump(width.into());
            self.glyph.jump(1.);
            self.shows.step_to(1., REDUCED_FADE, time);
        } else {
            self.width.step_to(width.into(), MOVES, time);
            self.glyph.step_to(1., GLYPH, time);
            self.shows.step_to(1., MOVES, time);
            self.prepares += time;
        }
        let moves = |spring: &Spring, near: f64| {
            (spring.x - spring.target).abs() > near || spring.v.abs() > near
        };
        moves(&self.shows, 0.005)
            || moves(&self.width, 0.1)
            || match self.surface.stage {
                CapsuleStage::Recording => false,
                CapsuleStage::Processing => !still,
                _ => moves(&self.glyph, 0.005),
            }
    }

    fn press(&self, target: &'static str) {
        (self.tell)(Box::new(move |overlay| overlay.press(target)));
    }

    fn button(
        &self,
        target: &'static str,
        label: SharedString,
        on: bool,
        dark: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(target)
            .a11y_button(label)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(BUTTON))
            .rounded(radius::FULL)
            .when(!on, |it| it.hover(|it| it.bg(touched(dark))))
            .when(on, |it| it.bg(rgb(RED)))
            .on_click(cx.listener(move |this, _, _, _| this.press(target)))
    }

    fn recording(&self, dark: bool, text: Hsla, cx: &mut Context<Self>) -> AnyElement {
        let labels = words(&self.surface.labels);
        let pen_on = self.surface.pen_on;
        let row = div().flex().items_center().w_full().pl(px(10.)).pr(px(2.));
        row.gap(px(2.))
            .child(self.dot(&labels.unheard, text))
            .child(div().flex_1().min_w_0().pl(px(6.)).child(clock(
                chrono::Utc::now().timestamp_millis() - self.started(),
            )))
            .when(self.surface.drawable, |it| {
                it.child(
                    self.button("pen", labels.draw, pen_on, dark, cx)
                        .aria_toggled(if pen_on {
                            gpui::Toggled::True
                        } else {
                            gpui::Toggled::False
                        })
                        .child(glyph(
                            "PencilEdit01Icon",
                            14.,
                            if pen_on { white() } else { text },
                        )),
                )
            })
            .child(
                div()
                    .mx(px(4.))
                    .w(px(1.))
                    .h(px(14.))
                    .flex_none()
                    .bg(text.opacity(0.2)),
            )
            .child(
                self.button("stop", labels.stop, false, dark, cx)
                    .child(div().size(px(8.)).rounded(px(2.)).bg(text)),
            )
            .child(
                self.button("discard", labels.discard, false, dark, cx)
                    .child(glyph("XIcon", 14., text)),
            )
            .into_any_element()
    }

    fn started(&self) -> i64 {
        match self.surface.started_wall_ms {
            0 => chrono::Utc::now().timestamp_millis(),
            started => started,
        }
    }

    /// Ringed by the level of the narration, for the person to see that they
    /// are heard; a crossed-out microphone while nothing records it.
    fn dot(&self, label: &SharedString, text: Hsla) -> AnyElement {
        if self.surface.unheard {
            return bold_glyph("MicOff01Icon", 14., text)
                .id("unheard")
                .role(gpui::Role::Image)
                .aria_label(label.clone())
                .into_any_element();
        }
        let ring = 12. * (2. + 4. * self.level) / 3.;
        let circle = |size: f32| {
            let at = px((12. - size) / 2.);
            let circle = div().absolute().top(at).left(at).size(px(size));
            circle.rounded(radius::FULL)
        };
        div()
            .relative()
            .flex_none()
            .size(px(12.))
            .child(circle(ring).bg(Hsla::from(rgb(RED)).opacity(0.3)))
            .child(circle(8.).bg(rgb(RED)))
            .into_any_element()
    }

    fn asking(&self, dark: bool, cx: &mut Context<Self>) -> AnyElement {
        let labels = words(&self.surface.labels);
        let choice = |target: &'static str, label: SharedString| {
            div()
                .id(target)
                .a11y_button(label.clone())
                .flex()
                .flex_none()
                .items_center()
                .h(px(BUTTON))
                .px(px(10.))
                .rounded(radius::FULL)
                .font_weight(MEDIUM)
                .on_click(cx.listener(move |this, _, _, _| this.press(target)))
                .child(label)
        };
        div()
            .flex()
            .items_center()
            .w_full()
            .gap(px(4.))
            .pl(px(12.))
            .pr(px(2.))
            .child(div().flex_1().min_w_0().truncate().child(labels.question))
            .child(
                choice("confirm_discard", labels.discard)
                    .bg(rgb(RED))
                    .text_color(white()),
            )
            .child(choice("keep", labels.keep).bg(if dark {
                white().opacity(0.12)
            } else {
                black().opacity(0.06)
            }))
            .into_any_element()
    }

    /// Light that passes along a faint trace.
    fn preparing(&self, text: Hsla, still: bool) -> AnyElement {
        let (light, way, time) = LIGHT;
        let at = if still {
            (way - light) / 2.
        } else {
            let t = (self.prepares / time).fract() as f32;
            gpui::ease_in_out(t) * (way + light) - light
        };
        div()
            .relative()
            .mx_auto()
            .w(px(way))
            .h(px(2.))
            .overflow_hidden()
            .rounded(radius::FULL)
            .bg(text.opacity(0.25))
            .child(
                div()
                    .absolute()
                    .left(px(at))
                    .w(px(light))
                    .h_full()
                    .rounded(radius::FULL)
                    .bg(text),
            )
            .into_any_element()
    }

    fn outcome(&self, name: &'static str, color: Hsla) -> AnyElement {
        let size = 16. * self.glyph.x.max(0.) as f32;
        div()
            .mx_auto()
            .child(bold_glyph(name, size, color))
            .into_any_element()
    }
}

struct Words {
    question: SharedString,
    discard: SharedString,
    keep: SharedString,
    draw: SharedString,
    stop: SharedString,
    unheard: SharedString,
}

fn words(labels: &CapsuleLabels) -> Words {
    let word = |own: &Option<String>, usual: SharedString| own.clone().map_or(usual, Into::into);
    Words {
        question: word(&labels.discard_question, tr("Discard?")),
        discard: word(&labels.discard, tr("Discard")),
        keep: word(&labels.keep, tr("Keep")),
        draw: word(&labels.draw, tr("Draw")),
        stop: word(&labels.stop, tr("Stop")),
        unheard: word(&labels.unheard, tr("The narration isn't being recorded")),
    }
}

/// `m:ss`, and the hours past an hour.
fn clock(ms: i64) -> String {
    let seconds = ms.max(0) / 1_000;
    let (hours, minutes, seconds) = (seconds / 3_600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

fn touched(dark: bool) -> Hsla {
    if dark {
        white().opacity(0.12)
    } else {
        black().opacity(0.08)
    }
}

fn glyph(name: &'static str, size: f32, color: Hsla) -> gpui::Svg {
    svg()
        .path(format!("icons/{name}.svg"))
        .flex_none()
        .size(px(size))
        .text_color(color)
}

/// The icons have one weight: a second one half a pixel beside makes it bold.
fn bold_glyph(name: &'static str, size: f32, color: Hsla) -> Div {
    let over = |x: f32| glyph(name, size, color).absolute().top_0().left(px(x));
    div()
        .relative()
        .flex_none()
        .size(px(size))
        .child(over(-0.25))
        .child(over(0.25))
}

impl Render for Capsule {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let still = cx.reduce_motion();
        let now = Instant::now();
        let time = now.duration_since(self.advanced).as_secs_f64();
        self.advanced = now;
        if self.advance(time, still) {
            window.request_animation_frame();
        }
        let dark = is_dark(window);
        let (plate, text, rim, shadow) = if dark {
            (rgb(0x191919), rgb(0xfafafa), white().opacity(0.16), 0.45)
        } else {
            (rgb(0xffffff), rgb(0x161616), black().opacity(0.12), 0.12)
        };
        let text = Hsla::from(text);
        let inside = match self.surface.stage {
            CapsuleStage::Recording if self.surface.asking => self.asking(dark, cx),
            CapsuleStage::Recording => self.recording(dark, text, cx),
            CapsuleStage::Processing => self.preparing(text, still),
            CapsuleStage::Ready => self.outcome("CheckIcon", text),
            CapsuleStage::Failed => {
                let danger = if dark { 0xf17471 } else { 0xb82d35 };
                self.outcome("AlertCircleIcon", rgb(danger).into())
            }
        };
        let shows = self.shows.x as f32;
        let scale = if still { 1. } else { 0.9 + 0.1 * shows };
        div()
            .flex()
            .size_full()
            .items_center()
            .justify_center()
            .font_family(SANS)
            .text_size(px(13.))
            .line_height(relative(1.))
            .font_weight(FontWeight::NORMAL)
            .font_features(FontFeatures(Arc::new(vec![("tnum".into(), 1)])))
            .text_color(text)
            .child(
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .w(px(self.width.x as f32 * scale))
                    .h(px(HEIGHT * scale))
                    .rounded(radius::FULL)
                    .bg(plate)
                    .shadow(vec![BoxShadow {
                        color: black().opacity(shadow),
                        offset: point(px(0.), px(4.)),
                        blur_radius: px(7.),
                        spread_radius: px(0.),
                        inset: false,
                    }])
                    .opacity(shows.clamp(0., 1.))
                    .child(inside)
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded(radius::FULL)
                            .border_1()
                            .border_color(rim),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_has_hours_only_past_one() {
        assert_eq!(clock(-5), "0:00");
        assert_eq!(clock(67_900), "1:07");
        assert_eq!(clock(3_600_000), "1:00:00");
    }
}
