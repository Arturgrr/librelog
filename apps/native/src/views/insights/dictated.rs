use chrono::NaiveTime;
use gpui::{Context, Div, SharedString, Window, div, prelude::*, px};

use super::{InsightsPage, calendar, card, count, faint, figures, heading, said, summary_of};
use crate::{
    i18n::{fill, has_24_hour_clock, language, number, plural, time_text, tr},
    insights::{Dictated, TYPING_SPEEDS, level, typing_speed},
    preferences::preferences,
    ui::{
        components::TEXT_XS,
        controls::select_button,
        theme::{MEDIUM, radius, theme},
    },
    views::menu::MenuItem,
};

/// `2h 5m`, `45m` or `30s`.
pub fn duration(ms: f64) -> String {
    let minute = if language() == "en" { "m" } else { "min" };
    let minutes = (ms / 60_000.).round() as u64;
    match (minutes / 60, minutes % 60) {
        (0, 0) => format!("{}s", (ms / 1_000.).round()),
        (0, rest) => format!("{rest}{minute}"),
        (hours, 0) => format!("{hours}h"),
        (hours, rest) => format!("{hours}h {rest}{minute}"),
    }
}

/// `9 AM` or `09:00`.
fn hour(at: usize) -> String {
    let time = NaiveTime::from_hms_opt(at as u32, 0, 0).expect("an hour of the day");
    if has_24_hour_clock() {
        time_text(time)
    } else {
        time.format("%-I %p").to_string()
    }
}

fn headline(stats: &Dictated) -> [(SharedString, String); 6] {
    let none = || "—".to_owned();
    [
        (tr("Dictations"), count(stats.dictations)),
        (tr("Words"), count(stats.words)),
        (tr("Time saved"), duration(stats.saved_ms)),
        (
            tr("Words per minute"),
            stats
                .words_per_minute
                .map_or_else(none, |speed| number(speed.into(), 0)),
        ),
        (tr("Day streak"), count(stats.streak)),
        (
            tr("Busiest hour"),
            stats.busiest_hour.map_or_else(none, hour),
        ),
    ]
}

/// The main figures in one line, for the history.
pub fn strip(stats: &Dictated, window: &Window) -> Div {
    let colors = theme(window);
    card(window)
        .w_full()
        .px_4()
        .py_3()
        .flex()
        .gap_4()
        .children(headline(stats).map(|(label, value)| {
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .font_weight(MEDIUM)
                        .child(value),
                )
                .child(
                    div()
                        .mt(px(2.))
                        .truncate()
                        .text_size(px(11.))
                        .line_height(px(16.))
                        .text_color(colors.text_muted)
                        .child(label),
                )
        }))
}

impl InsightsPage {
    fn typing(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let settings = preferences(cx).read(cx).settings();
        let speed = typing_speed(settings.number("dictation_typing_wpm"));
        let name = |speed: u32| {
            fill(
                tr("Typing {words} words per minute"),
                "words",
                &speed.to_string(),
            )
        };
        let items: Vec<_> = TYPING_SPEEDS
            .into_iter()
            .map(|option| {
                MenuItem::choice(name(option), option == speed, move |_, cx| {
                    preferences(cx).update(cx, |it, cx| {
                        it.set([("dictation_typing_wpm", option.into())], cx);
                    });
                })
            })
            .collect();
        let (overlays, anchor) = (self.overlays.clone(), self.typing.clone());
        let button = select_button(
            "typing-speed",
            tr("Typing speed"),
            name(speed),
            false,
            window,
        )
        .child(anchor.track())
        .on_click(move |_, window, cx| {
            let (items, at) = (items.clone(), anchor.below());
            overlays.update(cx, |overlays, cx| {
                overlays.open_menu(items, at, window, cx);
            });
        });
        div().w(px(232.)).flex_shrink_0().child(button)
    }

    pub(super) fn render_dictations(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let colors = theme(window);
        let view = div()
            .flex()
            .flex_col()
            .gap_5()
            .child(heading(tr("Dictation")));
        let history = self.live.as_ref().and_then(|live| {
            let history = live.history.read(cx);
            history.loaded().then(|| history.value())
        });
        let Some(history) = history else {
            return view.child(said(tr("Loading your dictation statistics…"), colors));
        };
        let off = history.kept_for == "off";
        if history.rows.is_empty() {
            let text = if off {
                tr(
                    "Dictation history is off. Turn it on in Settings > Dictation history to see statistics here.",
                )
            } else {
                tr("No saved dictations yet. Statistics appear here once you dictate.")
            };
            return view.child(said(text, colors));
        }
        let stats = summary_of(&history, cx);
        let [a, b, c, d, e, f] = headline(&stats);
        let covers = match history.kept_for.as_str() {
            "off" => tr(
                "These figures cover only the dictations still saved. Dictation history is off, so new dictations are not counted.",
            ),
            "day" => tr(
                "These figures cover only the dictations Librelog keeps: those from the last day.",
            ),
            "week" => tr(
                "These figures cover only the dictations Librelog keeps: those from the last 7 days.",
            ),
            "month" => tr(
                "These figures cover only the dictations Librelog keeps: those from the last 30 days.",
            ),
            _ => tr("These figures cover every dictation Librelog keeps, until you delete it."),
        };
        let peak = stats.days.iter().map(|day| day.count).max().unwrap_or(0);
        view.child(
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(figures([a, b, c], window))
                .child(figures([d, e, f], window)),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    faint(
                        tr("Time saved compares typing your words at this speed with the time you spent speaking them."),
                        colors,
                    )
                    .min_w_0()
                    .flex_1(),
                )
                .child(self.typing(window, cx)),
        )
        .children(stats.busiest_hour.map(|busiest| by_hour(&stats, busiest, window)))
        .child(
            div()
                .flex()
                .flex_col()
                .gap_4()
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .justify_between()
                        .gap_2()
                        .child(faint(tr("Dictations over the past year"), colors))
                        .child(faint(
                            fill(
                                tr("Days with dictations: {activeDays}"),
                                "activeDays",
                                &count(stats.active_days),
                            ),
                            colors,
                        )),
                )
                .child(calendar::year(
                    "dictations",
                    tr("Daily dictations"),
                    &stats.days,
                    |count| level(count, peak),
                    tr("{date}. Dictations: {count}"),
                    tr("Darker days are your busiest."),
                    window,
                )),
        )
        .when(!stats.top_apps.is_empty(), |view| {
            view.child(top_apps(&stats, window))
        })
        .child(faint(covers, colors))
    }
}

fn by_hour(stats: &Dictated, busiest: usize, window: &Window) -> Div {
    let colors = theme(window);
    let peak = stats.hours[busiest] as f32;
    let label = fill(
        tr("Dictations by hour: busiest at {busiestHour}"),
        "busiestHour",
        &hour(busiest),
    );
    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(faint(tr("When you dictate"), colors))
        .child(
            div()
                .id("dictations-by-hour")
                .role(gpui::Role::Image)
                .aria_label(label)
                .h(px(64.))
                .flex()
                .items_end()
                .gap(px(3.))
                .children(stats.hours.iter().enumerate().map(|(at, count)| {
                    let strong = at == busiest;
                    div()
                        .flex_1()
                        .min_h(px(1.))
                        .h(gpui::relative(*count as f32 / peak))
                        .rounded(radius::XS)
                        .bg(colors.foreground.opacity(if strong { 0.7 } else { 0.2 }))
                })),
        )
        .child(
            div()
                .flex()
                .text_size(px(10.))
                .line_height(px(12.))
                .text_color(colors.text_muted)
                .children([0, 6, 12, 18].map(|at| div().flex_1().child(hour(at)))),
        )
}

fn top_apps(stats: &Dictated, window: &Window) -> Div {
    let colors = theme(window);
    let rows = stats
        .top_apps
        .iter()
        .enumerate()
        .map(|(at, (name, times))| {
            let times = plural(
                tr("{0, plural, one {# dictation} other {# dictations}}"),
                *times,
            );
            div()
                .px_4()
                .py(px(10.))
                .flex()
                .items_center()
                .gap_3()
                .text_size(px(14.))
                .line_height(px(20.))
                .when(at > 0, |view| {
                    view.border_t_1().border_color(colors.border_base)
                })
                .child(
                    div()
                        .w_4()
                        .text_color(colors.text_muted)
                        .child(count(at + 1)),
                )
                .child(div().flex_1().min_w_0().truncate().child(name.clone()))
                .child(div().text_color(colors.text_muted).child(times))
        });
    div()
        .flex()
        .flex_col()
        .gap_3()
        .text_size(TEXT_XS)
        .child(faint(tr("Most-used apps"), colors))
        .child(card(window).flex().flex_col().children(rows))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_are_short() {
        let all = [0., 29_000., 60_000., 3_600_000., 7_500_000.].map(duration);
        assert_eq!(all, ["0s", "29s", "1m", "1h", "2h 5m"]);
    }
}
