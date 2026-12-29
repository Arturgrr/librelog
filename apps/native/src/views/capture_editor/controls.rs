use gpui::{Context, Div, ElementId, MouseButton, SharedString, Stateful, Window, prelude::*, px};

use super::CaptureEditor;
use crate::ui::{
    a11y::{Accessible, toggled},
    components::{TEXT, icon, raise},
    theme::{MEDIUM, radius, theme},
    tooltip::tooltip,
};

/// What a control of the editor does when it is pressed.
pub(super) type Press = fn(&mut CaptureEditor, &mut Window, &mut Context<CaptureEditor>);

/// A button that Tab reaches and a click leaves the focus where it was, so that
/// the text being typed goes on.
pub(in crate::views) fn pressable(
    id: impl Into<ElementId>,
    label: SharedString,
    enabled: bool,
    window: &Window,
) -> Stateful<Div> {
    let id = id.into();
    let ring = theme(window).ring;
    gpui::div()
        .debug_selector(|| id.to_string())
        .id(id)
        .a11y_button(label)
        .tab_index(0)
        .tab_stop(enabled)
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(radius::MD)
        .border_2()
        .border_color(gpui::transparent_black())
        .focus_visible(|view| view.border_color(ring))
        .text_size(TEXT)
        .font_weight(MEDIUM)
        .whitespace_nowrap()
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .map(|view| {
            if enabled {
                view.cursor_pointer()
            } else {
                view.opacity(0.5).a11y_disabled(true)
            }
        })
}

/// A button with no surface, as the `ghost` one of the current app.
pub(in crate::views) fn ghost(
    id: impl Into<ElementId>,
    label: SharedString,
    enabled: bool,
    window: &Window,
) -> Stateful<Div> {
    let colors = theme(window);
    pressable(id, label, enabled, window)
        .h_7()
        .when(enabled, |view| {
            view.hover(|view| view.bg(colors.overlay_hover))
                .active(|view| view.bg(colors.overlay_pressed))
        })
}

/// A small button with the raised surface of the neutral ones.
pub(in crate::views) fn small_raised(
    id: impl Into<ElementId>,
    label: SharedString,
    enabled: bool,
    window: &Window,
) -> Stateful<Div> {
    let colors = theme(window);
    raise(pressable(id, label, enabled, window), window)
        .focus_visible(|view| view.border_2().border_color(colors.ring))
        .h_6()
        .px(px(9.))
        .gap(px(6.))
        .rounded(radius::SM)
        .bg(colors.bg_button_neutral)
        .text_color(colors.text_base)
        .when(enabled, |view| view.hover(|view| view.opacity(0.85)))
}

pub(in crate::views) struct IconButton {
    pub id: &'static str,
    pub label: SharedString,
    pub keys: Option<SharedString>,
    pub icon: &'static str,
    /// For what stays on, whether it is.
    pub on: Option<bool>,
    pub enabled: bool,
}

impl IconButton {
    pub fn new(id: &'static str, label: SharedString, icon: &'static str) -> Self {
        Self {
            id,
            label,
            keys: None,
            icon,
            on: None,
            enabled: true,
        }
    }

    pub fn keys(mut self, keys: SharedString) -> Self {
        self.keys = Some(keys);
        self
    }

    pub fn on(mut self, on: bool) -> Self {
        self.on = Some(on);
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn build(self, window: &Window) -> Stateful<Div> {
        let colors = theme(window);
        let on = self.on == Some(true);
        let color = if on {
            colors.foreground
        } else {
            colors.icon_base
        };
        ghost(self.id, self.label.clone(), self.enabled, window)
            .w_7()
            .when_some(self.on, |view, on| view.aria_toggled(toggled(on)))
            .when(on, |view| view.bg(colors.overlay_pressed))
            .tooltip(tooltip(self.label, self.keys))
            .child(icon(self.icon, px(16.), color))
    }
}
