//! The controls of the settings: a switch, a slider and the button of a list.

use std::{cell::Cell, rc::Rc};

use gpui::{
    App, Bounds, Div, ElementId, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, Role, SharedString, Stateful, Window, canvas, div, prelude::*, px,
};

use super::{
    a11y::{Accessible, toggled},
    components::{TEXT, icon, raise},
    theme::{radius, theme},
};

pub fn switch(
    id: impl Into<ElementId>,
    label: SharedString,
    on: bool,
    enabled: bool,
    window: &Window,
) -> Stateful<Div> {
    let colors = theme(window);
    let id = id.into();
    div()
        .debug_selector(|| id.to_string())
        .id(id)
        .when(enabled, super::focus::stop)
        .role(Role::Switch)
        .aria_label(label)
        .aria_toggled(toggled(on))
        .a11y_disabled(!enabled)
        .relative()
        .flex_shrink_0()
        .w(px(36.))
        .h(px(16.))
        .rounded(radius::FULL)
        .bg(if on {
            colors.bg_contrast
        } else {
            colors.layer_4
        })
        .map(|view| {
            if enabled {
                view.cursor_pointer()
            } else {
                view.opacity(0.5)
            }
        })
        .child(
            div()
                .absolute()
                .top(px(1.))
                .map(|view| {
                    if on {
                        view.right(px(1.)).bg(colors.switch_knob_on)
                    } else {
                        view.left(px(1.)).bg(colors.switch_knob)
                    }
                })
                .w(px(21.))
                .h(px(14.))
                .rounded(radius::FULL),
        )
}

/// The closed list of a choice, with what is chosen.
pub fn select_button(
    id: impl Into<ElementId>,
    label: SharedString,
    value: SharedString,
    faint: bool,
    window: &Window,
) -> Stateful<Div> {
    let colors = theme(window);
    let id = id.into();
    div()
        .debug_selector(|| id.to_string())
        .id(id)
        .map(super::focus::stop)
        .role(Role::ComboBox)
        .aria_label(label)
        .aria_value(value.clone())
        .relative()
        .h_7()
        .w_full()
        .min_w_0()
        .pl_2()
        .pr(px(6.))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(6.))
        .rounded(radius::MD)
        .bg(colors.bg_base)
        .map(|view| raise(view, window))
        .text_size(TEXT)
        .text_color(if faint {
            colors.text_faint
        } else {
            colors.text_base
        })
        .cursor_pointer()
        .child(div().min_w_0().truncate().child(value))
        .child(icon("ArrowDown01Icon", px(16.), colors.icon_muted))
}

/// Where a slider is drawn, and whether the pointer holds it.
#[derive(Clone, Default)]
pub struct SliderState {
    area: Rc<Cell<Bounds<Pixels>>>,
    held: Rc<Cell<bool>>,
}

#[derive(Clone, Copy)]
pub struct Scale {
    pub min: f64,
    pub max: f64,
    pub step: f64,
}

impl Scale {
    fn at(self, share: f64) -> f64 {
        let value = self.min + share.clamp(0., 1.) * (self.max - self.min);
        let steps = ((value - self.min) / self.step).round();
        (self.min + steps * self.step).min(self.max)
    }

    fn share(self, value: f64) -> f32 {
        ((value - self.min) / (self.max - self.min)).clamp(0., 1.) as f32
    }
}

const KNOB: f32 = 14.;

pub fn slider(
    id: impl Into<ElementId>,
    label: SharedString,
    value: f64,
    scale: Scale,
    state: SliderState,
    changed: impl Fn(f64, &mut Window, &mut App) + 'static,
    window: &Window,
) -> Stateful<Div> {
    let colors = theme(window);
    let tones = (colors.layer_4, colors.bg_contrast);
    toned_slider(id, label, value, scale, state, changed, tones)
}

/// A slider in the colors of its line and of the part before its knob.
pub fn toned_slider(
    id: impl Into<ElementId>,
    label: SharedString,
    value: f64,
    scale: Scale,
    state: SliderState,
    changed: impl Fn(f64, &mut Window, &mut App) + 'static,
    (line, filled): (Hsla, Hsla),
) -> Stateful<Div> {
    let id = id.into();
    let share = scale.share(value);
    let changed = Rc::new(changed);
    let pick = {
        let area = state.area.clone();
        move |x: Pixels, window: &mut Window, cx: &mut App| {
            let area = area.get();
            let run = area.size.width - px(KNOB);
            let share = (x - area.origin.x - px(KNOB / 2.)) / run;
            changed(scale.at(f64::from(share)), window, cx);
        }
    };
    let (press, drag) = (pick.clone(), pick);
    let (area, held, down) = (state.area.clone(), state.held.clone(), state.held);
    div()
        .debug_selector(|| id.to_string())
        .id(id)
        .role(Role::Slider)
        .aria_label(label)
        .aria_numeric_value(value)
        .aria_min_numeric_value(scale.min)
        .aria_max_numeric_value(scale.max)
        .relative()
        .h_5()
        .flex_1()
        .min_w_0()
        .flex()
        .items_center()
        .cursor_pointer()
        .on_mouse_down(
            MouseButton::Left,
            move |event: &MouseDownEvent, window, cx| {
                down.set(true);
                press(event.position.x, window, cx);
            },
        )
        .child(
            canvas(
                move |bounds, _, _| area.set(bounds),
                move |_, _, window, _| {
                    let moved = held.clone();
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                        if phase.bubble() && moved.get() {
                            if event.pressed_button == Some(MouseButton::Left) {
                                drag(event.position.x, window, cx);
                            } else {
                                moved.set(false);
                            }
                        }
                    });
                    window.on_mouse_event(move |_: &MouseUpEvent, _, _, _| held.set(false));
                },
            )
            .absolute()
            .inset_0(),
        )
        .child(
            div()
                .h(px(4.))
                .w_full()
                .rounded(radius::FULL)
                .bg(line)
                .child(
                    div()
                        .h_full()
                        .w(gpui::relative(share))
                        .rounded(radius::FULL)
                        .bg(filled),
                ),
        )
        .child(
            div().absolute().inset_0().pr(px(KNOB)).child(
                div().relative().size_full().flex().items_center().child(
                    div()
                        .absolute()
                        .left(gpui::relative(share))
                        .size(px(KNOB))
                        .rounded(radius::FULL)
                        .bg(filled),
                ),
            ),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slider_stops_at_its_steps() {
        let scale = Scale {
            min: 30.,
            max: 100.,
            step: 5.,
        };
        assert_eq!(scale.at(0.), 30.);
        assert_eq!(scale.at(0.51), 65.);
        assert_eq!(scale.at(2.), 100.);
        assert_eq!(scale.share(65.), 0.5);
    }
}
