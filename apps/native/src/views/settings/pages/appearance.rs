use gpui::{AnyElement, Div, SharedString, Window, div, prelude::*, px, rgb, rgba};

use super::super::{
    Content,
    form::{Form, set},
    index,
};
use crate::{
    i18n::{has_24_hour_clock, tr},
    ui::{
        a11y::Accessible,
        components::{TEXT_XS, icon, raise},
        theme::{ACCENTS, MEDIUM, radius, theme},
    },
};

pub fn page(form: &mut Form) -> Content {
    let folders = form.switch(
        "sidebar-folders",
        tr("Folders"),
        "sidebar_show_folder",
        Some(tr("Show the folders above the title.")),
    );
    // Until it is chosen, it is as the language does.
    let clock = form.switch_row(
        "time-format",
        index::title("time-format"),
        Some(tr("Show meeting times as 14:00 instead of 2:00 PM.")),
        has_24_hour_clock(),
        true,
        |on, cx| set("use_24_hour_time", on, cx),
    );
    let body = vec![
        themes(form),
        accents(form),
        clock,
        form.section(
            tr("Notes list"),
            Some(tr("Choose extra fields to show on each note.")),
            vec![folders],
        ),
    ];
    Content::new(tr("Appearance"), body)
}

fn headed(title: SharedString, text: SharedString, content: Div, window: &Window) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(
            div()
                .child(
                    div()
                        .text_size(px(18.))
                        .line_height(px(28.))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(
                    div()
                        .mt_1()
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .text_color(theme(window).text_muted)
                        .child(text),
                ),
        )
        .child(content)
}

fn themes(form: &mut Form) -> AnyElement {
    let colors = theme(form.window);
    let value = form.settings.text("theme");
    let is_known = ["light", "dark"].contains(&&*value);
    let options = [
        ("light", tr("Light"), tr("Bright canvas")),
        ("dark", tr("Dark"), tr("Low-light canvas")),
        ("system", tr("System"), tr("Match your device")),
    ];
    let mut cards = div().w_full().flex().gap_3();
    for (name, label, description) in options {
        let is_chosen = value == name || (name == "system" && !is_known);
        cards = cards.child(
            raise(div(), form.window)
                .id(name)
                .debug_selector(|| format!("theme-{name}"))
                .a11y_radio(label.clone(), is_chosen)
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .rounded(radius::LG)
                .bg(colors.bg_base)
                .cursor_pointer()
                .on_click(move |_, _, cx| set("theme", name, cx))
                .child(preview(name))
                .child(
                    div()
                        .p_3()
                        .flex()
                        .items_center()
                        .gap_2()
                        .border_t_1()
                        .border_color(colors.border_muted)
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .child(
                                    div()
                                        .text_size(px(14.))
                                        .line_height(px(20.))
                                        .font_weight(MEDIUM)
                                        .child(label),
                                )
                                .child(
                                    div()
                                        .text_size(TEXT_XS)
                                        .line_height(px(16.))
                                        .text_color(colors.text_muted)
                                        .child(description),
                                ),
                        )
                        .children(is_chosen.then(|| {
                            div()
                                .size_5()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(radius::FULL)
                                .bg(colors.text_base)
                                .child(icon("CheckIcon", px(12.), colors.bg_base))
                        })),
                ),
        );
    }
    let view = headed(
        tr("Theme"),
        tr("Choose how Librelog looks on this device."),
        cards,
        form.window,
    );
    form.found("theme", view)
}

/// A small window as the theme draws it; half of each for the one of the
/// computer.
fn preview(name: &str) -> Div {
    let view = div().relative().h(px(112.)).flex().overflow_hidden();
    match name {
        "system" => view
            .child(
                div()
                    .relative()
                    .flex_1()
                    .overflow_hidden()
                    .child(canvas(false)),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .overflow_hidden()
                    .child(canvas(true)),
            ),
        name => view.child(canvas(name == "dark")),
    }
}

fn canvas(dark: bool) -> Div {
    let pick = |on_dark: u32, on_light: u32| rgb(if dark { on_dark } else { on_light });
    let faint = rgba(if dark { 0xaeaeae40 } else { 0x5c5c5c40 });
    let line = |share: f32| {
        div()
            .h_1()
            .w(gpui::relative(share))
            .rounded(radius::FULL)
            .bg(faint)
    };
    let dot = || {
        div()
            .size(px(6.))
            .rounded(radius::FULL)
            .bg(pick(0x2e2e2e, 0xdbdbdb))
    };
    div()
        .absolute()
        .inset_0()
        .p_2()
        .flex()
        .flex_col()
        .bg(pick(0x080808, 0xfafafa))
        .child(
            div()
                .mb_2()
                .px_1()
                .pt_1()
                .flex()
                .gap_1()
                .children([dot(), dot(), dot()]),
        )
        .child(
            div()
                .flex_1()
                .flex()
                .gap_2()
                .child(
                    div()
                        .w(gpui::relative(0.25))
                        .pt_1()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(
                            div()
                                .h_2()
                                .w_full()
                                .rounded(px(2.))
                                .bg(pick(0x2e2e2e, 0xf2f2f2)),
                        )
                        .child(line(0.75))
                        .child(line(0.66)),
                )
                .child(
                    div()
                        .flex_1()
                        .p_2()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .rounded(radius::MD)
                        .border_1()
                        .border_color(pick(0x282828, 0xdbdbdb))
                        .bg(pick(0x161616, 0xffffff))
                        .child(
                            div()
                                .h(px(6.))
                                .w_10()
                                .rounded(radius::FULL)
                                .bg(pick(0xfafafa, 0x161616)),
                        )
                        .child(line(0.8))
                        .child(line(0.6))
                        .child(line(0.66)),
                ),
        )
}

fn accents(form: &mut Form) -> AnyElement {
    let colors = theme(form.window);
    let value = form.settings.text("accent_color");
    let is_known = ACCENTS.iter().any(|(name, ..)| *name == value);
    let neutral = std::iter::once(("default", None));
    let named = ACCENTS.iter().map(|(name, color, _)| (*name, Some(*color)));
    let mut swatches = div().flex().flex_wrap().gap_3();
    for (name, color) in neutral.chain(named) {
        let is_chosen = name == value || (name == "default" && !is_known);
        let (fill, mark) = match color {
            Some(color) => (rgb(color).into(), gpui::white()),
            None => (colors.text_base, colors.bg_base),
        };
        swatches = swatches.child(
            div()
                .id(name)
                .debug_selector(|| format!("accent-{name}"))
                .a11y_radio(accent_name(name), is_chosen)
                .p(px(2.))
                .border_2()
                .border_color(if is_chosen {
                    colors.text_base
                } else {
                    gpui::transparent_black()
                })
                .rounded(radius::FULL)
                .cursor_pointer()
                .on_click(move |_, _, cx| set("accent_color", name, cx))
                .child(
                    div()
                        .size_8()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(radius::FULL)
                        .bg(fill)
                        .children(is_chosen.then(|| icon("CheckIcon", px(16.), mark))),
                ),
        );
    }
    let view = headed(
        tr("Accent color"),
        tr("Colors buttons, switches, and focus outlines across Librelog."),
        swatches,
        form.window,
    );
    form.found("accent-color", view)
}

fn accent_name(name: &str) -> SharedString {
    match name {
        "blue" => tr("Blue"),
        "violet" => tr("Violet"),
        "pink" => tr("Pink"),
        "red" => tr("Red"),
        "orange" => tr("Orange"),
        "green" => tr("Green"),
        "teal" => tr("Teal"),
        _ => tr("Neutral"),
    }
}
