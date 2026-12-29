use chrono::Datelike as _;
use gpui::{Div, SharedString, Window, div, prelude::*, px};

use super::faint;
use crate::{
    i18n::{fill, long_date, number, short_month_name, tr, weekday_name},
    insights::Day,
    ui::{
        a11y::Accessible,
        components::TEXT_XS,
        theme::{Theme, radius, theme},
        tooltip::tooltip,
    },
};

const GAP: gpui::Pixels = px(3.);

fn shade(level: usize, colors: Theme) -> gpui::Hsla {
    match level {
        0 => colors.muted,
        level => colors.foreground.opacity(0.2 * level as f32),
    }
}

/// A year of days as a grid of weeks, each day drawn at its level, from 0 to 4.
/// `says` is what a day tells, with its `{date}` and `{count}`.
pub fn year(
    id: &'static str,
    label: SharedString,
    days: &[Day],
    level: impl Fn(usize) -> usize,
    says: SharedString,
    caption: SharedString,
    window: &Window,
) -> Div {
    let colors = theme(window);
    let weeks: Vec<_> = days.chunks(7).collect();
    let names = weeks.first().copied().unwrap_or_default();
    let columns = weeks.iter().enumerate().map(|(at, week)| {
        let month = week[0].date.month();
        let starts = at == 0 || weeks[at - 1][0].date.month() != month;
        let cells = week.iter().map(|day| {
            let said = fill(says.clone(), "date", &long_date(day.date));
            let said = fill(said, "count", &number(day.count as f64, 0));
            div()
                .id(SharedString::from(format!("{id}-{}", day.date)))
                .role(gpui::Role::ListItem)
                .aria_label(said.clone())
                .w_full()
                .aspect_ratio(1.)
                .rounded(radius::XS)
                .bg(shade(level(day.count), colors))
                .hover(|view| view.opacity(0.6))
                .tooltip(tooltip(said, None))
        });
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(GAP)
            .child(div().h(px(16.)).relative().children(starts.then(|| {
                div()
                    .absolute()
                    .whitespace_nowrap()
                    .child(short_month_name(week[0].date))
            })))
            .children(cells)
    });
    let rows = names.iter().enumerate().map(|(at, day)| {
        div()
            .flex_1()
            .flex()
            .items_center()
            .text_size(px(9.))
            .children((at % 2 == 1).then(|| weekday_name(day.date)))
    });
    let legend = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .child(tr("Less"))
        .children((0..5).map(|level| {
            div()
                .size(px(10.))
                .rounded(radius::XS)
                .bg(shade(level, colors))
        }))
        .child(tr("More"));
    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(
            div()
                .id(id)
                .a11y_group(gpui::Role::List, label)
                .flex()
                .gap_2()
                .text_size(px(10.))
                .line_height(px(12.))
                .text_color(colors.text_muted)
                .child(
                    div()
                        .w_8()
                        .flex_shrink_0()
                        .pt(px(19.))
                        .flex()
                        .flex_col()
                        .gap(GAP)
                        .children(rows),
                )
                .child(div().flex_1().min_w_0().flex().gap(GAP).children(columns)),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .text_size(TEXT_XS)
                .text_color(colors.text_muted)
                .child(faint(caption, colors))
                .child(legend),
        )
}
