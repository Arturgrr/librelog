use std::rc::Rc;

use chrono::{Datelike as _, Days, Local, Months, NaiveDate, Weekday};
use gpui::{
    App, Context, DismissEvent, EventEmitter, FocusHandle, Focusable, KeyDownEvent, Render,
    SharedString, Window, div, prelude::*,
};

use crate::{
    i18n::{month_name, starts_on_sunday, tr, weekday_name},
    ui::{
        a11y::Accessible,
        components::{TEXT_XS, floating, icon_button, text_button},
        theme::{MEDIUM, radius, theme},
    },
};

type Pick = Rc<dyn Fn(Option<NaiveDate>, &mut Window, &mut App)>;

/// A month to choose a day from.
pub struct Calendar {
    chosen: Option<NaiveDate>,
    /// The day the arrows are on; its month is the one shown.
    day: NaiveDate,
    pick: Pick,
    label: SharedString,
    /// Whether there may be no day.
    may_clear: bool,
    focus: FocusHandle,
}

impl EventEmitter<DismissEvent> for Calendar {}

impl Focusable for Calendar {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// The weeks that show the whole month `day` is in.
fn weeks(day: NaiveDate, first: Weekday) -> Vec<[NaiveDate; 7]> {
    let start = day
        .with_day(1)
        .expect("a first day")
        .week(first)
        .first_day();
    (0..6)
        .map(|week| std::array::from_fn(|at| start + Days::new(week * 7 + at as u64)))
        .filter(|week: &[NaiveDate; 7]| week.iter().any(|other| other.month() == day.month()))
        .collect()
}

impl Calendar {
    pub fn new(
        chosen: Option<NaiveDate>,
        pick: impl Fn(Option<NaiveDate>, &mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            chosen,
            day: chosen.unwrap_or_else(|| Local::now().date_naive()),
            pick: Rc::new(pick),
            label: tr("Due date"),
            may_clear: true,
            focus: cx.focus_handle(),
        }
    }

    /// For something that always has a day.
    pub fn always(mut self, label: SharedString) -> Self {
        (self.label, self.may_clear) = (label, false);
        self
    }

    fn choose(&mut self, day: Option<NaiveDate>, window: &mut Window, cx: &mut Context<Self>) {
        let pick = self.pick.clone();
        cx.emit(DismissEvent);
        window.defer(cx, move |window, cx| pick(day, window, cx));
    }

    fn show(&mut self, day: Option<NaiveDate>, cx: &mut Context<Self>) {
        if let Some(day) = day {
            self.day = day;
            cx.notify();
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let day = self.day;
        match event.keystroke.key.as_str() {
            "left" => self.show(day.pred_opt(), cx),
            "right" => self.show(day.succ_opt(), cx),
            "up" => self.show(day.checked_sub_days(Days::new(7)), cx),
            "down" => self.show(day.checked_add_days(Days::new(7)), cx),
            "pageup" => self.show(day.checked_sub_months(Months::new(1)), cx),
            "pagedown" => self.show(day.checked_add_months(Months::new(1)), cx),
            "enter" | "space" => self.choose(Some(day), window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }
}

impl Render for Calendar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let today = Local::now().date_naive();
        let first = if starts_on_sunday() {
            Weekday::Sun
        } else {
            Weekday::Mon
        };
        let weeks = weeks(self.day, first);
        let cell = || {
            div()
                .size_8()
                .flex()
                .items_center()
                .justify_center()
                .text_size(TEXT_XS)
        };
        let names = div().flex().children(weeks[0].map(|day| {
            cell()
                .text_color(colors.text_faint)
                .child(weekday_name(day))
        }));
        let step = |id, label, icon, months: i32| {
            icon_button(id, label, icon, window).on_click(cx.listener(move |this, _, _, cx| {
                let by = Months::new(months.unsigned_abs());
                let day = if months < 0 {
                    this.day.checked_sub_months(by)
                } else {
                    this.day.checked_add_months(by)
                };
                this.show(day, cx);
            }))
        };
        let back = step("month-back", tr("Previous month"), "ArrowLeft01Icon", -1);
        let forward = step("month-forward", tr("Next month"), "ArrowRight01Icon", 1);
        let rows = weeks.into_iter().map(|week| {
            div().flex().children(week.map(|day| {
                let chosen = self.chosen == Some(day);
                cell()
                    .id(SharedString::from(day.to_string()))
                    .a11y_option(crate::i18n::day(day, false), chosen)
                    .rounded(radius::SM)
                    .cursor_pointer()
                    .when(day.month() != self.day.month(), |view| {
                        view.text_color(colors.text_faint)
                    })
                    .when(day == today, |view| {
                        view.font_weight(gpui::FontWeight::BOLD)
                    })
                    .when(day == self.day, |view| {
                        view.border_1().border_color(colors.ring)
                    })
                    .map(|view| {
                        if chosen {
                            view.bg(colors.bg_contrast).text_color(colors.text_contrast)
                        } else {
                            view.hover(|view| view.bg(colors.overlay_hover))
                        }
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.choose(Some(day), window, cx);
                    }))
                    .child(day.day().to_string())
            }))
        });
        floating(window)
            .id("calendar")
            .role(gpui::Role::ListBox)
            .aria_label(self.label.clone())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .p_2()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(back)
                    .child(
                        div()
                            .flex_1()
                            .text_center()
                            .text_size(TEXT_XS)
                            .font_weight(MEDIUM)
                            .child(month_name(self.day)),
                    )
                    .child(forward),
            )
            .child(names)
            .children(rows)
            .child(
                div()
                    .pt_1()
                    .flex()
                    .gap_2()
                    .child(
                        text_button("due-today", tr("Today"), window)
                            .flex_1()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.choose(Some(today), window, cx);
                            })),
                    )
                    .when(self.may_clear, |view| {
                        view.child(
                            text_button("due-none", tr("No due date"), window)
                                .flex_1()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.choose(None, window, cx);
                                })),
                        )
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_month_is_shown_in_whole_weeks() {
        let day = NaiveDate::from_ymd_opt(2026, 12, 28).unwrap();
        let from_monday = weeks(day, Weekday::Mon);
        assert_eq!(from_monday.len(), 5);
        assert_eq!(from_monday[0][0].to_string(), "2026-11-30");
        assert_eq!(from_monday[4][6].to_string(), "2027-01-03");
        assert_eq!(weeks(day, Weekday::Sun)[0][0].to_string(), "2026-11-29");
        // Thirty-one days that start on a Saturday need a sixth week.
        let august = NaiveDate::from_ymd_opt(2026, 8, 15).unwrap();
        assert_eq!(weeks(august, Weekday::Mon).len(), 6);
    }
}
