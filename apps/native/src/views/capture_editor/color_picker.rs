use std::{cell::Cell, rc::Rc};

use anlg_capture_editor::Color;
use gpui::{
    App, Bounds, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, Hsla,
    MouseButton, MouseMoveEvent, MouseUpEvent, Pixels, Point, Render, Subscription, Window, canvas,
    div, fill, linear_color_stop, linear_gradient, point, prelude::*, px, size,
};

use super::panel::to_hsla;
use crate::{
    i18n::tr,
    ui::{
        a11y::Accessible,
        components::{TEXT, field, floating},
        input::{InputEvent, TextInput},
        theme::radius,
    },
};

const WIDTH: f32 = 184.;

/// `settled` is false while the pointer still moves.
type Changed = Rc<dyn Fn(Color, bool, &mut Window, &mut App)>;

#[derive(Clone, Copy, PartialEq)]
enum Part {
    Shade,
    Hue,
}

/// Any color, by its shade and hue or by its number.
pub(super) struct ColorPicker {
    /// Hue, saturation and value, 0 to 1.
    hsv: [f32; 3],
    hex: Entity<TextInput>,
    held: Option<Part>,
    shade: Rc<Cell<Bounds<Pixels>>>,
    hue: Rc<Cell<Bounds<Pixels>>>,
    changed: Changed,
    _typed: Subscription,
}

impl EventEmitter<DismissEvent> for ColorPicker {}

impl Focusable for ColorPicker {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.hex.focus_handle(cx)
    }
}

impl ColorPicker {
    pub fn new(
        color: Color,
        changed: impl Fn(Color, bool, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let hex = cx.new(|cx| {
            let mut input = TextInput::new("", cx)
                .inline()
                .text_size(TEXT)
                .label(tr("Color"));
            input.set_text(color.to_string(), cx);
            input.select_all(cx);
            input
        });
        let typed = cx.subscribe_in(&hex, window, |this, hex, event, window, cx| match event {
            InputEvent::Changed => {
                if let Some(color) = typed_color(&hex.read(cx).buffer.text) {
                    this.hsv = to_hsv(color);
                    (this.changed.clone())(color, true, window, cx);
                    cx.notify();
                }
            }
            InputEvent::Submitted => cx.emit(DismissEvent),
            InputEvent::Rejected => {}
        });
        Self {
            hsv: to_hsv(color),
            hex,
            held: None,
            shade: Rc::default(),
            hue: Rc::default(),
            changed: Rc::new(changed),
            _typed: typed,
        }
    }

    fn hold(&mut self, part: Part, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.held = Some(part);
        self.drag(at, false, window, cx);
    }

    fn drag(&mut self, at: Point<Pixels>, done: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(part) = self.held else {
            return;
        };
        let share = |bounds: Bounds<Pixels>| {
            let from = at - bounds.origin;
            let x = (from.x / bounds.size.width).clamp(0., 1.);
            (x, (from.y / bounds.size.height).clamp(0., 1.))
        };
        match part {
            Part::Shade => {
                let (x, y) = share(self.shade.get());
                (self.hsv[1], self.hsv[2]) = (x, 1. - y);
            }
            Part::Hue => self.hsv[0] = share(self.hue.get()).0,
        }
        if done {
            self.held = None;
        }
        let color = from_hsv(self.hsv);
        self.hex
            .update(cx, |hex, cx| hex.set_text(color.to_string(), cx));
        (self.changed.clone())(color, done, window, cx);
        cx.notify();
    }
}

fn typed_color(text: &str) -> Option<Color> {
    let text = text.trim();
    Color::parse(text).or_else(|| Color::parse(&format!("#{text}")))
}

fn to_hsv(color: Color) -> [f32; 3] {
    let [r, g, b] = color.rgb().map(|channel| f32::from(channel) / 255.);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let range = max - min;
    let hue = if range == 0. {
        0.
    } else if max == r {
        ((g - b) / range).rem_euclid(6.)
    } else if max == g {
        (b - r) / range + 2.
    } else {
        (r - g) / range + 4.
    };
    [hue / 6., if max == 0. { 0. } else { range / max }, max]
}

fn from_hsv([hue, saturation, value]: [f32; 3]) -> Color {
    let channel = |offset: f32| {
        let at = (offset + hue * 6.).rem_euclid(6.);
        let share = value - value * saturation * at.min(4. - at).clamp(0., 1.);
        (share * 255.).round() as u32
    };
    Color(channel(5.) << 16 | channel(3.) << 8 | channel(1.))
}

fn across(angle: f32, from: Hsla, to: Hsla) -> gpui::Background {
    linear_gradient(
        angle,
        linear_color_stop(from, 0.),
        linear_color_stop(to, 1.),
    )
}

/// A ring where the chosen value is.
fn knob(at: Point<Pixels>, color: Hsla) -> gpui::PaintQuad {
    let extent = px(12.);
    gpui::quad(
        Bounds::centered_at(at, size(extent, extent)),
        extent / 2.,
        color,
        px(2.),
        gpui::white(),
        gpui::BorderStyle::Solid,
    )
}

impl Render for ColorPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let [hue, saturation, value] = self.hsv;
        let pure = to_hsla(from_hsv([hue, 1., 1.]));
        let color = to_hsla(from_hsv(self.hsv));
        let (shade, bar) = (self.shade.clone(), self.hue.clone());
        let entity = cx.entity();
        let hold = |part| {
            cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                window.prevent_default();
                this.hold(part, event.position, window, cx);
            })
        };
        floating(window)
            .id("color-picker")
            .a11y_dialog(tr("Another color"))
            .p_2()
            .flex()
            .flex_col()
            .gap_2()
            .w(px(WIDTH + 18.))
            .child(
                div()
                    .id("color-shade")
                    .debug_selector(|| "color-shade".into())
                    .h(px(120.))
                    .on_mouse_down(MouseButton::Left, hold(Part::Shade))
                    .child(
                        canvas(
                            move |bounds, _, _| shade.set(bounds),
                            move |bounds, (), window, _| {
                                let clear = gpui::transparent_black();
                                let corner = radius::SM;
                                let pale = across(90., gpui::white(), pure);
                                window.paint_quad(fill(bounds, pale).corner_radii(corner));
                                let dark = across(180., clear, gpui::black());
                                window.paint_quad(fill(bounds, dark).corner_radii(corner));
                                let at = bounds.origin
                                    + point(
                                        bounds.size.width * saturation,
                                        bounds.size.height * (1. - value),
                                    );
                                window.paint_quad(knob(at, color));
                                drag_on(entity, window);
                            },
                        )
                        .size_full(),
                    ),
            )
            .child(
                div()
                    .id("color-hue")
                    .debug_selector(|| "color-hue".into())
                    .h_3()
                    .on_mouse_down(MouseButton::Left, hold(Part::Hue))
                    .child(
                        canvas(
                            move |bounds, _, _| bar.set(bounds),
                            move |bounds, (), window, _| {
                                let step = bounds.size.width / 6.;
                                for part in 0..6_u8 {
                                    let at = |part: u8| {
                                        to_hsla(from_hsv([f32::from(part) / 6., 1., 1.]))
                                    };
                                    let origin =
                                        bounds.origin + point(step * f32::from(part), px(0.));
                                    window.paint_quad(fill(
                                        Bounds::new(origin, size(step, bounds.size.height)),
                                        across(90., at(part), at(part + 1)),
                                    ));
                                }
                                let at = bounds.origin
                                    + point(bounds.size.width * hue, bounds.size.height / 2.);
                                window.paint_quad(knob(at, pure));
                            },
                        )
                        .size_full(),
                    ),
            )
            .child(field(self.hex.clone(), None, window))
    }
}

/// Follows the pointer also outside the picker.
fn drag_on(picker: Entity<ColorPicker>, window: &mut Window) {
    let moved = picker.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
        if phase.bubble() {
            moved.update(cx, |this, cx| this.drag(event.position, false, window, cx));
        }
    });
    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
        if phase.capture() {
            picker.update(cx, |this, cx| this.drag(event.position, true, window, cx));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_color_stays_the_same_through_its_hue_and_shade() {
        for color in [0x000000, 0xffffff, 0x6366f1, 0xec4899, 0x22c55e, 0x808080] {
            assert_eq!(from_hsv(to_hsv(Color(color))), Color(color));
        }
        assert_eq!(typed_color("6366f1"), Some(Color(0x6366f1)));
        assert_eq!(typed_color("#63"), None);
    }
}
