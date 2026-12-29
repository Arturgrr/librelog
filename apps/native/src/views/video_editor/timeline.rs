use std::sync::Arc;

use anlg_capture_engine::{CameraPlace, VideoEdit};
use gpui::{
    Context, Hsla, MouseButton, MouseDownEvent, Pixels, Point, SharedString, Window, canvas, div,
    prelude::*, px, relative, rgb,
};

use super::{
    VideoEditor,
    layout::Part,
    state::{Selection, State},
};
use crate::{
    i18n::{fill, tr},
    ui::{
        a11y::{Accessible, toggled},
        components::{TEXT_XS, icon},
        theme::{MONO, radius, theme},
    },
};

/// Its line, its margins, the ruler and the two tracks.
pub const HEIGHT: f32 = 1. + 8. + 16. + 6. + 44. + 6. + 32. + 16.;

const CLIP: u32 = 0x3b82f6;
const ZOOM: u32 = 0x8b5cf6;
const HEAD: u32 = 0xef4444;

/// What the pointer holds.
#[derive(Clone)]
pub enum Grab {
    Scrub,
    Span {
        base: Arc<VideoEdit>,
        which: Selection,
        part: Part,
        /// The time under the pointer when it was pressed.
        from: f64,
    },
    Aim,
    Camera {
        place: CameraPlace,
        from: Point<Pixels>,
        resizes: bool,
    },
}

pub fn clock(ms: f64) -> String {
    let tenths = (ms.max(0.) / 100.) as u64;
    let seconds = tenths / 10;
    format!("{}:{:02}.{}", seconds / 60, seconds % 60, tenths % 10)
}

/// A round step that leaves at most about ten marks.
fn ruler_step(duration: f64) -> f64 {
    let steps = [1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 1800, 3600];
    let wanted = duration / 10_000.;
    let step = steps.into_iter().find(|step| f64::from(*step) >= wanted);
    f64::from(step.unwrap_or(7200)) * 1000.
}

fn tone(color: u32) -> Hsla {
    rgb(color).into()
}

impl VideoEditor {
    /// The recording's time under a place of the window.
    pub(super) fn time_at(&self, x: Pixels) -> f64 {
        let tracks = self.tracks.get();
        if tracks.size.width <= px(0.) {
            return 0.;
        }
        let share = ((x - tracks.left()) / tracks.size.width).clamp(0., 1.);
        f64::from(share) * self.state.duration()
    }

    fn grab_span(
        &mut self,
        which: Selection,
        part: Part,
        (start, end): (f64, f64),
        x: Pixels,
        cx: &mut Context<Self>,
    ) {
        self.select(Some(which), cx);
        let from = self.time_at(x);
        if matches!((which, part), (Selection::Clip(_), Part::All)) {
            self.seek(from, cx);
            return;
        }
        self.pause(cx);
        // What it closes in on shows, to aim it.
        let time = self.state.time;
        if matches!(which, Selection::Zoom(_)) && (time <= start || time >= end) {
            self.seek((start + end) / 2., cx);
        }
        self.grab = Some(Grab::Span {
            base: Arc::new(self.state.edit().clone()),
            which,
            part,
            from,
        });
    }

    fn span(
        &self,
        which: Selection,
        ends: (f64, f64),
        label: SharedString,
        text: String,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let duration = self.state.duration();
        let share = |ms: f64| relative((ms / duration) as f32);
        let chosen = self.state.selection == Some(which);
        let (name, at, color, faint) = match which {
            Selection::Clip(at) => ("clip", at, tone(CLIP), 0.25),
            Selection::Zoom(at) => ("zoom", at, tone(ZOOM), 0.35),
        };
        let foreground = theme(window).foreground;
        let press = move |part: Part| {
            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                window.focus(&this.focus, cx);
                window.prevent_default();
                cx.stop_propagation();
                this.grab_span(which, part, ends, event.position.x, cx);
            })
        };
        let edge = |part: Part| {
            let ending = if part == Part::Start { "start" } else { "end" };
            div()
                .debug_selector(move || format!("{name}-{at}-{ending}"))
                .absolute()
                .top_0()
                .bottom_0()
                .w_2()
                .map(|view| {
                    if part == Part::Start {
                        view.left_0()
                    } else {
                        view.right_0()
                    }
                })
                .flex()
                .items_center()
                .justify_center()
                .bg(color.opacity(0.6))
                .cursor_ew_resize()
                .on_mouse_down(MouseButton::Left, press(part))
                .child(div().w_px().h_3().bg(gpui::white().opacity(0.9)))
        };
        div()
            .id((name, at))
            .debug_selector(move || format!("{name}-{at}"))
            .a11y_button(label)
            .aria_toggled(toggled(chosen))
            .tab_index(0)
            .absolute()
            .top_0()
            .bottom_0()
            .left(share(ends.0))
            .w(share(ends.1 - ends.0))
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .rounded(radius::MD)
            .bg(color.opacity(faint))
            .border_2()
            .border_color(gpui::transparent_black())
            .focus_visible(|view| view.border_color(color))
            .when(chosen, |view| view.border_color(color))
            .when(name == "zoom", Styled::cursor_grab)
            .text_size(TEXT_XS)
            .line_height(px(16.))
            .on_mouse_down(MouseButton::Left, press(Part::All))
            // For the keyboard: the pointer already chose it.
            .on_click(cx.listener(move |this, _, _, cx| this.select(Some(which), cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_3()
                    .truncate()
                    .when(name == "zoom", |view| {
                        view.child(icon("ZoomInIcon", px(12.), foreground))
                    })
                    .child(text),
            )
            .child(edge(Part::Start))
            .child(edge(Part::End))
    }

    /// The whole recording from left to right: the parts that stay, what was
    /// cut between them, and the zooms.
    pub(super) fn render_timeline(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = theme(window);
        let State { time, .. } = self.state;
        let edit = self.state.edit();
        let duration = self.state.duration();
        let outer = div()
            .h(px(HEIGHT))
            .flex_shrink_0()
            .border_t_1()
            .border_color(colors.border)
            .bg(colors.layer_1)
            .px_5()
            .pt_2()
            .pb_4();
        if duration <= 0. {
            return outer;
        }
        let share = |ms: f64| relative((ms / duration) as f32);
        let step = ruler_step(duration);
        // One at the very end would stick out.
        let marks = (0..)
            .map(|at| f64::from(at) * step)
            .take_while(|ms| *ms <= duration * 0.96)
            .map(|ms| {
                let text = clock(ms);
                let text = text.split_once('.').map_or("", |(text, _)| text).to_owned();
                div().absolute().top_0().left(share(ms)).child(text)
            });
        let numbered = |text, at: usize| fill(text, "0", &(at + 1).to_string());
        let clips = edit.clips.iter().enumerate().map(|(at, clip)| {
            self.span(
                Selection::Clip(at),
                (clip.start_ms, clip.end_ms),
                numbered(tr("Part {0}"), at),
                clock(clip.end_ms - clip.start_ms),
                window,
                cx,
            )
        });
        let zooms = edit.zooms.iter().enumerate().map(|(at, zoom)| {
            self.span(
                Selection::Zoom(at),
                (zoom.start_ms, zoom.end_ms),
                numbered(tr("Zoom {0}"), at),
                format!("{:.1}×", zoom.scale),
                window,
                cx,
            )
        });
        let clicks = self.state.project.clicks.iter().map(|click| {
            div()
                .absolute()
                .top(px(14.))
                .left(share(click.t_ms.into()))
                .ml(px(-2.))
                .size_1()
                .rounded_full()
                .bg(colors.muted_foreground.opacity(0.5))
        });
        let track = || div().relative().rounded(radius::MD).bg(colors.layer_3);
        let tracks = self.tracks.clone();
        outer.child(
            div()
                .debug_selector(|| "timeline".into())
                .relative()
                .flex()
                .flex_col()
                .gap(px(6.))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, window, cx| {
                        window.focus(&this.focus, cx);
                        window.prevent_default();
                        this.select(None, cx);
                        this.pause(cx);
                        this.grab = Some(Grab::Scrub);
                        this.seek(this.time_at(event.position.x), cx);
                    }),
                )
                .child(
                    canvas(move |bounds, _, _| tracks.set(bounds), |_, (), _, _| {})
                        .absolute()
                        .size_full(),
                )
                .child(
                    div()
                        .relative()
                        .h_4()
                        .font_family(MONO)
                        .text_size(px(10.))
                        .line_height(px(16.))
                        .text_color(colors.muted_foreground)
                        .children(marks),
                )
                .child(track().h(px(44.)).children(clips))
                .child(track().h(px(32.)).children(clicks).children(zooms))
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(share(time))
                        .w_px()
                        .bg(tone(HEAD))
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .left(px(-4.5))
                                .size(px(10.))
                                .rounded_full()
                                .bg(tone(HEAD)),
                        ),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ruler_has_about_ten_marks_at_round_times() {
        assert_eq!(
            [4_000., 60_000., 3_700_000.].map(ruler_step),
            [1_000., 10_000., 600_000.]
        );
        assert_eq!(
            [0., 9_960., 61_250.].map(clock),
            ["0:00.0", "0:09.9", "1:01.2"]
        );
    }
}
