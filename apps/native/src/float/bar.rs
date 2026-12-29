use std::{f32::consts::TAU, time::Duration};

use gpui::{
    Animation, AnimationExt as _, BoxShadow, Context, DispatchPhase, Div, Entity, Hsla,
    IntoElement, MouseButton, MouseMoveEvent, MouseUpEvent, Render, ScrollHandle, SharedString,
    Stateful, Window, black, canvas, div, fill, point, prelude::*, px, rgb, size, svg, white,
};

use super::{
    Bubble, Floating,
    place::{
        BAR, BUTTON, EXPANDED, HANDLE, HANDLE_ABOVE, HANDLE_ROOM, INSET, controls_width, stop_width,
    },
};
use crate::{
    i18n::{fill as filled, tr},
    preferences::preferences,
    recorder::recorder,
    ui::{
        a11y::Accessible,
        theme::{MEDIUM, SANS, is_dark},
    },
};

const DEFAULT_OPACITY: f32 = 0.78;
const ENTERS: Duration = Duration::from_millis(160);
/// How far from the end still counts as the end.
const NEAR_END: f32 = 20.;
const STICKS: usize = 5;
const STICK_HEIGHT: f32 = 20.;

/// The indicator of dictation's plate, rim, shadow and ink. Red is the only hue,
/// for recording and errors, which tells this bar from that one.
struct Colors {
    surface: Hsla,
    hovered: Hsla,
    rim: Hsla,
    shadow: Hsla,
    content: Hsla,
    muted: Hsla,
    handle: Hsla,
    control: Hsla,
    bubble: Hsla,
    own_bubble: Hsla,
    overlap: Hsla,
    chip: Hsla,
    danger: Hsla,
    danger_fill: Hsla,
}

impl Colors {
    fn new(dark: bool, opacity: f32) -> Self {
        let pick = |on_dark: f32, on_light: f32| if dark { on_dark } else { on_light };
        let color = |hex: u32| Hsla::from(rgb(hex));
        let plate = color(if dark { 0x191919 } else { 0xffffff });
        let ink = color(if dark { 0xfafafa } else { 0x161616 });
        let danger = color(if dark { 0xf17471 } else { 0xb82d35 });
        let edge = if dark { white() } else { black() };
        let surface = (opacity.clamp(0.35, 0.95) / DEFAULT_OPACITY * pick(0.94, 0.96)).min(0.98);
        Self {
            surface: plate.opacity(surface),
            hovered: plate.opacity((surface + 0.04).min(0.98)),
            rim: edge.opacity(pick(0.16, 0.12)),
            shadow: black().opacity(pick(0.45, 0.12)),
            content: ink,
            muted: color(0x808080),
            handle: ink.opacity(pick(0.48, 0.36)),
            control: ink.opacity(pick(0.08, 0.07)),
            bubble: ink.opacity(pick(0.07, 0.045)),
            own_bubble: ink.opacity(pick(0.12, 0.08)),
            overlap: ink.opacity(pick(0.26, 0.2)),
            chip: color(if dark { 0x232323 } else { 0xf3f3f3 }),
            danger,
            danger_fill: danger.opacity(pick(0.18, 0.14)),
        }
    }
}

pub struct Bar {
    floating: Entity<Floating>,
    hovered: bool,
    over_stop: bool,
    dragging: bool,
    scroll: ScrollHandle,
    /// The end of the transcript stays in sight.
    follows: bool,
}

impl Bar {
    pub fn new(floating: Entity<Floating>, cx: &mut Context<Self>) -> Self {
        cx.observe(&floating, |_, _, cx| cx.notify()).detach();
        Self {
            floating,
            hovered: false,
            over_stop: false,
            dragging: false,
            scroll: ScrollHandle::new(),
            follows: true,
        }
    }

    fn button(
        &self,
        id: &'static str,
        label: SharedString,
        icon: &'static str,
        color: Hsla,
        colors: &Colors,
    ) -> Stateful<Div> {
        let fill = colors.control;
        div()
            .id(id)
            .debug_selector(|| id.into())
            .a11y_button(label)
            .size(px(BUTTON))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .cursor_pointer()
            .hover(move |view| view.bg(fill))
            .child(svg().path(icon).size(px(14.)).text_color(color))
    }

    fn stop(
        &self,
        pins: bool,
        trouble: Option<SharedString>,
        colors: &Colors,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let recorder = recorder(cx).read(cx);
        let label = match &trouble {
            Some(trouble) => filled(tr("{notice}; stop listening"), "notice", trouble),
            None => tr("Stop listening"),
        };
        let inside = if self.over_stop {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(13.))
                .font_weight(MEDIUM)
                .text_color(colors.danger)
                .child(
                    svg()
                        .path("icons/SquareIcon.svg")
                        .size(px(9.))
                        .text_color(colors.danger),
                )
                .child(tr("Stop"))
                .into_any_element()
        } else if trouble.is_some() {
            svg()
                .path("icons/AlertCircleIcon.svg")
                .size(px(20.))
                .text_color(colors.danger)
                .into_any_element()
        } else {
            let (microphone, computer) = recorder.sides();
            let loud = if recorder.paused() {
                0.
            } else {
                microphone.hypot(computer).min(1.)
            };
            sticks(loud, colors.danger, cx.reduce_motion())
        };
        let danger_fill = colors.danger_fill;
        div()
            .id("float-stop")
            .debug_selector(|| "float-stop".into())
            .a11y_button(label)
            .w(px(stop_width(pins)))
            .h(px(BUTTON))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .cursor_pointer()
            .hover(move |view| view.bg(danger_fill))
            .on_hover(cx.listener(|this, over, _, cx| {
                this.over_stop = *over;
                cx.notify();
            }))
            .on_click(|_, _, cx| {
                crate::recorder::recorder(cx).update(cx, |it, cx| it.stop(cx));
            })
            .child(inside)
    }

    fn controls(&self, pins: bool, colors: &Colors, cx: &Context<Self>) -> Div {
        let recorder = recorder(cx);
        let (paused, muted, by_you, trouble) = {
            let it = recorder.read(cx);
            (it.paused(), it.is_silent(), it.muted(), it.warning())
        };
        let pinned = self.floating.read(cx).pinned(cx);
        let ink = |bad: bool| if bad { colors.danger } else { colors.content };
        let (pause_label, pause_icon) = if paused {
            (tr("Resume recording"), "icons/PlayIcon.svg")
        } else {
            (tr("Pause recording"), "icons/PauseIcon.svg")
        };
        let mute_label = match (by_you, muted) {
            (true, _) => tr("Unmute your microphone"),
            (false, true) => tr("Keep your microphone muted"),
            (false, false) => tr("Mute your microphone"),
        };
        let mute_icon = if muted {
            "icons/MicOff01Icon.svg"
        } else {
            "icons/Mic01Icon.svg"
        };
        let of = self.floating.clone();
        let hides = self.floating.clone();
        div()
            .w(px(controls_width(pins)))
            .h(px(BAR))
            .flex()
            .items_center()
            .child(self.stop(pins, trouble, colors, cx))
            .child(
                self.button("float-pause", pause_label, pause_icon, ink(paused), colors)
                    .on_click(|_, _, cx| {
                        crate::recorder::recorder(cx).update(cx, |it, cx| it.toggle_pause(cx));
                    }),
            )
            .child(
                self.button("float-mute", mute_label, mute_icon, ink(muted), colors)
                    .on_click(|_, _, cx| {
                        crate::recorder::recorder(cx).update(cx, |it, cx| it.toggle_mute(cx));
                    }),
            )
            .when(pins, |view| {
                let (label, icon) = if pinned {
                    (tr("Unpin live transcript"), "icons/PinOffIcon.svg")
                } else {
                    (tr("Keep live transcript open"), "icons/PinIcon.svg")
                };
                view.child(
                    self.button("float-pin", label, icon, colors.content, colors)
                        .on_click(move |_, _, cx| of.update(cx, |it, cx| it.pin(!pinned, cx))),
                )
            })
            .child(
                self.button(
                    "float-hide",
                    tr("Hide floating bar"),
                    "icons/XIcon.svg",
                    colors.muted,
                    colors,
                )
                .on_click(move |_, _, cx| hides.update(cx, |it, cx| it.hide(cx))),
            )
    }

    /// What moves the window.
    fn handle(&self, colors: &Colors, cx: &Context<Self>) -> Stateful<Div> {
        let color = colors.handle;
        let dots = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let columns = (f32::from(bounds.size.width) / 5.) as usize;
                let rows = (f32::from(bounds.size.height) / 7.).ceil() as usize;
                for (row, column) in (0..rows).flat_map(|row| (0..columns).map(move |it| (row, it)))
                {
                    let at = bounds.origin
                        + point(px(column as f32 * 5. + 1.7), px(row as f32 * 7. + 2.7));
                    let dot = gpui::Bounds::new(at, size(px(1.6), px(1.6)));
                    window.paint_quad(fill(dot, color).corner_radii(px(0.8)));
                }
            },
        );
        self.takes_hold(div().id("float-handle"), cx)
            .debug_selector(|| "float-handle".into())
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px(HANDLE_ROOM))
            .pt(px(HANDLE_ABOVE))
            .px(px(8.))
            .child(dots.w_full().h(px(HANDLE)))
    }

    fn takes_hold(&self, view: Stateful<Div>, cx: &Context<Self>) -> Stateful<Div> {
        view.on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, window, cx| {
                this.dragging = true;
                this.floating.update(cx, |it, _| it.take(window));
                cx.notify();
            }),
        )
    }

    /// The pointer is not always over the window that it drags.
    fn follow_pointer(cx: &Context<Self>) -> impl IntoElement + use<> {
        let this = cx.weak_entity();
        canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let moves = this.clone();
                window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        let _ = moves.update(cx, |this, cx| {
                            this.floating.update(cx, |it, cx| it.drag(window, cx));
                        });
                    }
                });
                window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        let _ = this.update(cx, |this, cx| {
                            this.dragging = false;
                            this.floating.update(cx, |it, _| it.let_go(window));
                            cx.notify();
                        });
                    }
                });
            },
        )
    }

    fn transcript(&self, notice: Option<SharedString>, colors: &Colors, cx: &Context<Self>) -> Div {
        let bubbles = self.floating.read(cx).bubbles();
        if self.follows {
            self.scroll.scroll_to_bottom();
        }
        let shown = bubbles.iter().enumerate().map(|(at, bubble)| {
            let before = at.checked_sub(1).map(|at| &bubbles[at]);
            let names = before
                .is_none_or(|it| it.speaker != bubble.speaker || it.is_self != bubble.is_self);
            render_bubble(bubble, names, colors)
        });
        let has_some = !bubbles.is_empty();
        let list = div()
            .id("float-transcript")
            .debug_selector(|| "float-transcript".into())
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .on_scroll(cx.listener(|_, _, _, cx| {
                // Once the list moved.
                let this = cx.weak_entity();
                cx.defer(move |cx| {
                    let _ = this.update(cx, |this, cx| {
                        let left = this.scroll.max_offset().y + this.scroll.offset().y;
                        this.follows = left < px(NEAR_END);
                        cx.notify();
                    });
                });
            }))
            .child(
                div()
                    .min_h_full()
                    .flex()
                    .flex_col()
                    .justify_end()
                    .gap_2()
                    .children(shown)
                    .children(notice.map(|notice| {
                        div()
                            .px_3()
                            .py(px(6.))
                            .text_center()
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .text_color(colors.muted)
                            .child(notice)
                    })),
            );
        let to_end = (!self.follows && has_some).then(|| {
            div()
                .absolute()
                .bottom_3()
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(
                    div()
                        .id("float-end")
                        .debug_selector(|| "float-end".into())
                        .a11y_button(tr("Scroll transcript to bottom"))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .rounded_full()
                        .px_3()
                        .py(px(6.))
                        .text_size(px(11.))
                        .font_weight(MEDIUM)
                        .cursor_pointer()
                        .bg(colors.chip)
                        .border(px(0.5))
                        .border_color(colors.rim)
                        .text_color(colors.content)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.follows = true;
                            cx.notify();
                        }))
                        .child(
                            svg()
                                .path("icons/ArrowDown01Icon.svg")
                                .size(px(10.))
                                .text_color(colors.content),
                        )
                        .child(tr("Go to bottom")),
                )
        });
        div()
            .relative()
            .size_full()
            .p_3()
            .child(list)
            .children(to_end)
    }
}

fn render_bubble(bubble: &Bubble, names: bool, colors: &Colors) -> Div {
    let text = div()
        .rounded(px(11.))
        .px(px(10.))
        .py_2()
        .text_size(px(13.))
        .line_height(px(20.))
        .border_1()
        .border_color(if bubble.overlaps {
            colors.overlap
        } else {
            gpui::transparent_black()
        })
        .bg(if bubble.is_self {
            colors.own_bubble
        } else {
            colors.bubble
        })
        .child(bubble.text.clone());
    div()
        .flex()
        .when(bubble.is_self, |view| view.justify_end())
        .child(
            div()
                .max_w(px(EXPANDED.0 - 24. - 40.))
                .when(names, |view| {
                    view.child(
                        div()
                            .mb_1()
                            .text_size(px(10.))
                            .line_height(px(15.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(bubble.speaker.clone()),
                    )
                })
                .child(text),
        )
}

/// Bars that dance as loud as it is, and a line when nothing is heard.
fn sticks(loud: f32, color: Hsla, still: bool) -> gpui::AnyElement {
    let area = div().w(px(26.)).h(px(STICK_HEIGHT));
    if loud == 0. {
        return area
            .flex()
            .items_center()
            .child(div().w_full().h(px(1.)).rounded_full().bg(color))
            .into_any_element();
    }
    let draw = move |time: f32| {
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let left = bounds.center().x - px((STICKS * 5 - 2) as f32 / 2.);
                for stick in 0..STICKS {
                    let far = (stick as f32 - 2.).abs() / 2.;
                    let (speed, phase) = (4. + (stick as f32 * 1.7) % 3., stick as f32 * 2.4);
                    let dance = if still {
                        1.
                    } else {
                        0.6 + 0.4 * (time * speed + phase).sin()
                    };
                    let height =
                        STICK_HEIGHT * (0.2 + 0.8 * loud) * (0.5 + 0.5 * (1. - far)) * dance;
                    let height = px(height.max(3.));
                    let at = point(
                        left + px(stick as f32 * 5.),
                        bounds.center().y - height / 2.,
                    );
                    let stick = gpui::Bounds::new(at, size(px(3.), height));
                    window.paint_quad(fill(stick, color).corner_radii(px(1.5)));
                }
            },
        )
        .size_full()
    };
    if still {
        return area.child(draw(0.)).into_any_element();
    }
    // Speeds in tenths of a turn come back together after so long.
    let around = Duration::from_secs_f32(TAU * 10.);
    area.with_animation(
        "float-sticks",
        Animation::new(around).repeat(),
        move |view, at| view.child(draw(at * around.as_secs_f32())),
    )
    .into_any_element()
}

impl Render for Bar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = preferences(cx).read(cx).settings();
        let opacity = settings.number("floating_bar_opacity") as f32;
        let colors = Colors::new(is_dark(window), opacity);
        let floating = self.floating.read(cx);
        let shape = floating.shape(cx);
        let placed = floating.placed();
        let upward = placed.is_some_and(|it| it.upward);
        let width = shape.size().0;
        let middle = placed.map_or(width / 2., |it| it.controls);
        let handle = (self.hovered || self.dragging) && !shape.expanded;
        let notice = {
            let recorder = recorder(cx).read(cx);
            recorder.warning().or(recorder.hindrance().cloned())
        };
        let controls = div()
            .absolute()
            .left(px(middle - INSET - controls_width(shape.pins) / 2.))
            .when(upward, |view| view.bottom_0())
            .when(!upward, |view| view.top_0())
            .child(self.controls(shape.pins, &colors, cx));
        let transcript = shape.expanded.then(|| {
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(px(if upward { 0. } else { BAR }))
                .bottom(px(if upward { BAR } else { 0. }))
                .child(self.transcript(notice, &colors, cx))
        });
        let plate = div()
            .absolute()
            .left(px(INSET))
            .right(px(INSET))
            .bottom(px(INSET))
            .top(px(INSET + if handle { 0. } else { HANDLE_ROOM }))
            .rounded(px(if shape.expanded { 21. } else { BAR / 2. }))
            .overflow_hidden()
            .bg(if handle {
                colors.hovered
            } else {
                colors.surface
            })
            .shadow(vec![BoxShadow {
                color: colors.shadow,
                offset: point(px(0.), px(1.)),
                blur_radius: px(2.),
                spread_radius: px(0.),
                inset: false,
            }])
            .when(handle, |view| view.child(self.handle(&colors, cx)))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .top(px(if handle { HANDLE_ROOM } else { 0. }))
                    .children(transcript)
                    .child(controls),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(px(if shape.expanded { 21. } else { BAR / 2. }))
                    .border(px(0.5))
                    .border_color(colors.rim),
            );
        let note = recorder(cx).read(cx).note().unwrap_or_default().to_owned();
        let plate = if cx.reduce_motion() {
            plate.into_any_element()
        } else {
            plate
                .with_animation(
                    SharedString::from(format!("float-{note}")),
                    Animation::new(ENTERS),
                    |view, at| view.opacity(at),
                )
                .into_any_element()
        };
        div()
            .id("float")
            .debug_selector(|| "float".into())
            .relative()
            .size_full()
            .font_family(SANS)
            .text_color(colors.content)
            // Before the pointer moves, a new window may think that it is in its
            // corner, and one that comes back under it isn't told.
            .on_hover(cx.listener(|this, over: &bool, _, cx| {
                if !over {
                    this.hovered = false;
                    this.floating.update(cx, |it, cx| it.hover(false, cx));
                    cx.notify();
                }
            }))
            .on_mouse_move(cx.listener(|this, _, _, cx| {
                if this.dragging {
                    return;
                }
                if !this.hovered {
                    this.hovered = true;
                    cx.notify();
                }
                this.floating.update(cx, |it, cx| it.hover(true, cx));
            }))
            .children(self.dragging.then(|| Self::follow_pointer(cx)))
            .child(plate)
            .when(shape.expanded, |view| {
                view.child(
                    self.takes_hold(div().id("float-top"), cx)
                        .absolute()
                        .left_0()
                        .right_0()
                        .top_0()
                        .h(px(INSET + HANDLE_ROOM)),
                )
            })
    }
}
