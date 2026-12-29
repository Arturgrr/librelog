use gpui::{
    App, BoxShadow, ClickEvent, Div, ElementId, Entity, Hsla, Pixels, SharedString, Stateful, Svg,
    Window, div, point, prelude::*, px, svg,
};

use super::{
    a11y::{Accessible, toggled},
    input::TextInput,
    theme::{MEDIUM, MONO, Theme, is_dark, radius, theme},
};
use crate::i18n::tr;

pub const TEXT: Pixels = px(13.);
pub const TEXT_XS: Pixels = px(12.);
pub const TEXT_SMALL: Pixels = px(11.);

pub fn icon(name: &'static str, size: Pixels, color: Hsla) -> Svg {
    svg()
        .path(SharedString::from(format!("icons/{name}.svg")))
        .size(size)
        .flex_shrink_0()
        .text_color(color)
}

/// The edge of a raised neutral control, as `--elevation-button-neutral`. It is a
/// border because a shadow would show through the see-through dark surface.
pub fn raise<E: Styled>(view: E, window: &Window) -> E {
    let dark = is_dark(window);
    let view =
        view.border(px(0.5))
            .border_color(gpui::rgba(if dark { 0xffffff33 } else { 0x00000024 }));
    if dark {
        return view;
    }
    view.shadow(vec![BoxShadow {
        color: gpui::rgba(0x0000001a).into(),
        offset: point(px(0.), px(1.)),
        blur_radius: px(1.5),
        spread_radius: px(0.),
        inset: false,
    }])
}

pub fn button(
    id: impl Into<ElementId>,
    label: SharedString,
    icon_name: &'static str,
    window: &Window,
) -> Stateful<Div> {
    let colors = theme(window);
    div()
        .id(id)
        .a11y_button(label.clone())
        .h_7()
        .px(px(11.))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .rounded(radius::MD)
        .bg(colors.bg_button_neutral)
        .map(|view| raise(view, window))
        .text_size(TEXT)
        .font_weight(MEDIUM)
        .text_color(colors.text_base)
        .cursor_pointer()
        .hover(|view| view.opacity(0.85))
        .child(icon(icon_name, px(15.), colors.text_base))
        .child(div().min_w_0().truncate().child(label))
}

fn plain_button(id: impl Into<ElementId>, label: SharedString) -> Stateful<Div> {
    let id = id.into();
    div()
        .debug_selector(|| id.to_string())
        .id(id)
        .a11y_button(label.clone())
        .h_7()
        .px(px(11.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius::MD)
        .text_size(TEXT)
        .font_weight(MEDIUM)
        .cursor_pointer()
        .hover(|view| view.opacity(0.85))
        .child(div().min_w_0().truncate().child(label))
}

pub fn text_button(
    id: impl Into<ElementId>,
    label: SharedString,
    window: &Window,
) -> Stateful<Div> {
    let colors = theme(window);
    raise(plain_button(id, label), window)
        .bg(colors.bg_button_neutral)
        .text_color(colors.text_base)
}

pub fn danger_button(
    id: impl Into<ElementId>,
    label: SharedString,
    window: &Window,
) -> Stateful<Div> {
    text_button(id, label, window).text_color(theme(window).danger)
}

/// The one action a form or a dialog is for.
pub fn primary_button(
    id: impl Into<ElementId>,
    label: SharedString,
    window: &Window,
) -> Stateful<Div> {
    let colors = theme(window);
    plain_button(id, label)
        .bg(colors.bg_contrast)
        .text_color(colors.text_contrast)
}

pub fn primary_icon_button(
    id: impl Into<ElementId>,
    label: SharedString,
    icon_name: &'static str,
    window: &Window,
) -> Stateful<Div> {
    let colors = theme(window);
    let id = id.into();
    div()
        .debug_selector(|| id.to_string())
        .id(id)
        .a11y_button(label)
        .size_7()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius::MD)
        .bg(colors.bg_contrast)
        .cursor_pointer()
        .hover(|view| view.opacity(0.85))
        .child(icon(icon_name, px(15.), colors.text_contrast))
}

/// The surface of what floats over the window: menus, lists and dialogs.
pub fn floating(window: &Window) -> Div {
    let colors = theme(window);
    div()
        .rounded(radius::MD)
        .bg(colors.popover)
        .border_1()
        .border_color(colors.border_base)
        .text_color(colors.text_base)
        .shadow(vec![BoxShadow {
            color: gpui::rgba(0x00000040).into(),
            offset: point(px(0.), px(8.)),
            blur_radius: px(24.),
            spread_radius: px(-4.),
            inset: false,
        }])
}

pub fn icon_button(
    id: impl Into<ElementId>,
    label: SharedString,
    icon_name: &'static str,
    window: &Window,
) -> Stateful<Div> {
    let colors = theme(window);
    let id = id.into();
    div()
        .debug_selector(|| id.to_string())
        .id(id)
        .a11y_button(label)
        .size_7()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius::MD)
        .cursor_pointer()
        .hover(|view| view.bg(colors.overlay_hover))
        .active(|view| view.bg(colors.overlay_pressed))
        .child(icon(icon_name, px(16.), colors.icon_muted))
}

pub struct NavRow {
    pub id: ElementId,
    pub label: SharedString,
    pub icon: &'static str,
    pub indent: usize,
    pub active: bool,
    pub rail: bool,
}

/// A row of the main sidebar. `aside` goes at its end.
pub fn nav_row(
    row: NavRow,
    aside: Option<gpui::AnyElement>,
    window: &Window,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let colors = theme(window);
    let color = if row.active {
        colors.icon_base
    } else {
        colors.icon_muted
    };
    let mark = icon(row.icon, px(16.), color).into_any_element();
    marked_nav_row(row, mark, aside, window, on_click)
}

/// The same row, with something else in the place of its icon.
pub fn marked_nav_row(
    row: NavRow,
    mark: gpui::AnyElement,
    aside: Option<gpui::AnyElement>,
    window: &Window,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let colors = theme(window);
    div()
        .debug_selector(|| row.id.to_string())
        .id(row.id)
        .map(super::focus::stop)
        .role(gpui::Role::Link)
        .aria_label(row.label.clone())
        .aria_selected(row.active)
        .h_7()
        .w_full()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap_2()
        .pr(px(6.))
        .pl(px(6.
            + if row.rail {
                0.
            } else {
                14. * row.indent as f32
            }))
        .when(row.rail, |view| view.justify_center())
        .rounded(radius::SM)
        .text_size(TEXT)
        .cursor_pointer()
        .map(|view| {
            if row.active {
                view.bg(colors.layer_2).text_color(colors.text_base)
            } else {
                view.text_color(colors.text_muted)
                    .hover(|view| view.bg(colors.overlay_hover).text_color(colors.text_base))
            }
        })
        .on_click(on_click)
        .child(mark)
        .when(!row.rail, |view| {
            view.child(div().min_w_0().flex_1().truncate().child(row.label))
                .children(aside)
        })
}

pub fn small_label(text: SharedString, window: &Window) -> Div {
    div()
        .h_6()
        .flex_shrink_0()
        .flex()
        .items_center()
        .pl(px(6.))
        .text_size(TEXT_SMALL)
        .font_weight(MEDIUM)
        .text_color(theme(window).text_faint)
        .child(text)
}

pub fn count(value: usize, colors: Theme) -> Div {
    div()
        .text_size(TEXT_SMALL)
        .text_color(colors.text_faint)
        .child(value.to_string())
}

pub fn field(input: Entity<TextInput>, icon_name: Option<&'static str>, window: &Window) -> Div {
    let colors = theme(window);
    div()
        .h_7()
        .w_full()
        .min_w_0()
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .rounded(radius::MD)
        .bg(colors.bg_base)
        .map(|view| raise(view, window))
        .children(icon_name.map(|name| icon(name, px(16.), colors.icon_muted)))
        .child(div().min_w_0().flex_1().child(input))
}

pub fn checkbox(
    id: impl Into<ElementId>,
    label: SharedString,
    on: bool,
    window: &Window,
) -> Stateful<Div> {
    let colors = theme(window);
    div()
        .id(id)
        .a11y_checkbox(label, on)
        .size(px(14.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius::SM)
        .cursor_pointer()
        .map(|view| raise(view, window))
        .bg(if on {
            colors.bg_contrast
        } else {
            colors.bg_button_neutral
        })
        .when(on, |view| {
            view.child(icon("TaskCheck", px(12.), colors.text_contrast))
        })
}

pub fn chip(
    id: impl Into<ElementId>,
    label: SharedString,
    on: bool,
    window: &Window,
) -> Stateful<Div> {
    let colors = theme(window);
    div()
        .id(id)
        .a11y_button(label.clone())
        .aria_toggled(toggled(on))
        .h(px(26.))
        .px(px(10.))
        .flex()
        .items_center()
        .rounded(radius::FULL)
        .text_size(TEXT_XS)
        .font_weight(MEDIUM)
        .cursor_pointer()
        .map(|view| {
            if on {
                view.bg(colors.text_base).text_color(colors.bg_base)
            } else {
                view.border_1()
                    .border_color(colors.border_base)
                    .text_color(colors.text_muted)
                    .hover(|view| view.text_color(colors.text_base))
            }
        })
        .child(label)
}

/// A choice between a few values, the chosen one raised.
pub fn segment(
    id: impl Into<ElementId>,
    label: SharedString,
    on: bool,
    window: &Window,
) -> Stateful<Div> {
    let colors = theme(window);
    let id = id.into();
    div()
        .debug_selector(|| id.to_string())
        .id(id)
        .a11y_button(label.clone())
        .aria_toggled(toggled(on))
        .px_3()
        .py_1()
        .max_w(px(200.))
        .rounded(radius::SM)
        .text_size(TEXT)
        .line_height(px(20.))
        .cursor_pointer()
        .map(|view| {
            if on {
                raise(view.bg(colors.bg_button_neutral), window).text_color(colors.text_base)
            } else {
                view.text_color(colors.text_muted)
                    .hover(|view| view.text_color(colors.text_base))
            }
        })
        .child(div().truncate().child(label))
}

pub fn segments(label: SharedString, window: &Window) -> Stateful<Div> {
    div()
        .id(label.clone())
        .a11y_group(gpui::Role::Group, label)
        .flex()
        .flex_shrink_0()
        .p(px(2.))
        .rounded(radius::MD)
        .bg(theme(window).surface_raised_base)
}

pub fn empty_state(
    icon_name: &'static str,
    title: SharedString,
    description: Option<SharedString>,
    window: &Window,
) -> Div {
    let colors = theme(window);
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap_1()
        .px_4()
        .py(px(56.))
        .text_size(TEXT)
        .line_height(px(20.))
        .child(icon(icon_name, px(22.), colors.icon_muted).mb_2())
        .child(div().font_weight(MEDIUM).child(title))
        .children(description.map(|text| {
            div()
                .max_w(px(384.))
                .text_center()
                .text_color(colors.text_muted)
                .child(text)
        }))
}

/// Where something is, as `Work / Clients`.
pub fn folder_line(folders: &[String], colors: Theme) -> Option<Div> {
    let text = folders
        .iter()
        .map(|path| path.replace('/', " / "))
        .collect::<Vec<_>>()
        .join(", ");
    (!text.is_empty()).then(|| {
        div()
            .truncate()
            .text_size(TEXT_SMALL)
            .line_height(px(14.))
            .text_color(colors.text_faint)
            .child(text)
    })
}

pub fn title_or_untitled(title: &str) -> SharedString {
    if title.trim().is_empty() {
        tr("Untitled")
    } else {
        SharedString::from(title.to_owned())
    }
}

pub fn mono(text: impl Into<SharedString>) -> Div {
    mono_style().child(text.into())
}

pub fn mono_style() -> Div {
    div().font_family(MONO).text_size(TEXT_XS)
}
