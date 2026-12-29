//! The page with the figures of the meetings and the dictations.

mod calendar;
mod dictated;
mod share;

use std::rc::Rc;

use chrono::{Days, NaiveDate};
use gpui::{
    Context, Entity, Render, SharedString, Subscription, Task, Window, div, prelude::*, px,
};

pub(super) use dictated::strip;
use share::ShareCard;

use super::{
    overlays::{Anchor, Overlays},
    page::{Page, page_title},
};
use crate::{
    clock::Zone,
    i18n::{fill, number, starts_on_sunday, tr, whole_weekday_name},
    insights::{Activity, Conversation, Dictated, Range, activity, dictated, typing_speed},
    library::Live,
    preferences::preferences,
    store::{SpokenHistory, load_conversations, load_spoken},
    ui::{
        a11y::Accessible,
        components::{TEXT_XS, button, icon, raise, segment, segments},
        theme::{MEDIUM, Theme, radius, theme},
    },
};

/// What the history of dictations says, read again when it changes.
pub(super) fn spoken_history(cx: &mut gpui::App) -> Entity<Live<SpokenHistory>> {
    Live::new(
        &["dictation_history", "app_settings", "synced_preferences"],
        |db| Box::pin(async move { load_spoken(&db).await }),
        cx,
    )
}

pub(super) fn summary_of(history: &SpokenHistory, cx: &gpui::App) -> Dictated {
    let settings = preferences(cx).read(cx).settings();
    let speed = typing_speed(settings.number("dictation_typing_wpm"));
    dictated(&history.rows, &Zone::now(), starts_on_sunday(), speed)
}

pub struct InsightsPage {
    overlays: Entity<Overlays>,
    /// Read only once the page is seen.
    live: Option<Read>,
    range: Range,
    typing: Anchor,
}

struct Read {
    conversations: Entity<Live<Vec<Conversation>>>,
    history: Entity<Live<SpokenHistory>>,
    _changes: [Subscription; 2],
    /// Today becomes yesterday while the page is open.
    _clock: Task<()>,
}

impl InsightsPage {
    pub fn new(overlays: Entity<Overlays>) -> Self {
        Self {
            overlays,
            live: None,
            range: Range::All,
            typing: Anchor::default(),
        }
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        if self.live.is_some() {
            return;
        }
        let conversations = Live::new(
            &["transcripts", "sessions"],
            |db| Box::pin(async move { load_conversations(&db).await }),
            cx,
        );
        let history = spoken_history(cx);
        self.live = Some(Read {
            _changes: [
                cx.observe(&conversations, |_, _, cx| cx.notify()),
                cx.observe(&history, |_, _, cx| cx.notify()),
            ],
            conversations,
            history,
            _clock: cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(std::time::Duration::from_secs(60))
                        .await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        return;
                    }
                }
            }),
        });
    }

    /// Stops reading what nobody sees.
    pub fn leave(&mut self) {
        self.live = None;
    }

    fn share(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(live) = &self.live else {
            return;
        };
        let meetings = activity(
            &live.conversations.read(cx).value(),
            &Zone::now(),
            starts_on_sunday(),
            Range::All,
        );
        let spoken = summary_of(&live.history.read(cx).value(), cx);
        let card = share::card(&meetings, &spoken);
        let dialog = cx.new(|cx| ShareCard::new(card, cx));
        self.overlays
            .update(cx, |overlays, cx| overlays.open_dialog(dialog, window, cx));
    }

    fn render_range(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ranges = [
            (Range::All, tr("All time")),
            (Range::Month, tr("30 days")),
            (Range::Week, tr("7 days")),
        ];
        segments(tr("Date range"), window).children(ranges.map(|(range, label)| {
            let id = SharedString::from(format!("range-{range:?}"));
            segment(id.clone(), label, self.range == range, window)
                .debug_selector(|| id.to_string())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.range = range;
                    cx.notify();
                }))
        }))
    }
}

pub(super) fn heading(title: SharedString) -> gpui::Stateful<gpui::Div> {
    div()
        .id(title.clone())
        .a11y_heading(title.clone(), 2)
        .text_size(px(14.))
        .line_height(px(20.))
        .font_weight(MEDIUM)
        .child(title)
}

fn faint(text: SharedString, colors: Theme) -> gpui::Div {
    div()
        .text_size(TEXT_XS)
        .line_height(px(16.))
        .text_color(colors.text_muted)
        .child(text)
}

fn said(text: SharedString, colors: Theme) -> gpui::Div {
    div()
        .text_size(px(14.))
        .line_height(px(20.))
        .text_color(colors.text_muted)
        .child(text)
}

fn card(window: &Window) -> gpui::Div {
    raise(div(), window)
        .rounded(radius::LG)
        .bg(theme(window).card)
}

/// Figures side by side.
fn figures<const N: usize>(all: [(SharedString, String); N], window: &Window) -> gpui::Div {
    let colors = theme(window);
    div()
        .w_full()
        .flex()
        .gap_3()
        .children(all.map(|(label, value)| {
            card(window)
                .flex_1()
                .min_w_0()
                .p_4()
                .child(faint(label, colors))
                .child(
                    div()
                        .mt_2()
                        .text_size(px(30.))
                        .line_height(px(36.))
                        .font_weight(MEDIUM)
                        .child(value),
                )
        }))
}

fn count(value: usize) -> String {
    number(value as f64, 0)
}

/// A name for each day of the week, where 0 is Sunday.
fn weekday(day: u32) -> String {
    let sunday = NaiveDate::from_ymd_opt(2026, 1, 4).expect("a date");
    whole_weekday_name(sunday + Days::new(day.into()))
}

/// Enough conversations to say something of how the weeks go.
const PATTERNS: usize = 5;

fn patterns(stats: &Activity, window: &Window) -> gpui::Div {
    let colors = theme(window);
    let peak = stats.weekdays.iter().map(|(_, count)| *count).max();
    let peak = peak.unwrap_or(0);
    let busiest: Vec<_> = stats
        .weekdays
        .iter()
        .filter(|(_, it)| *it == peak)
        .collect();
    let enough = stats.conversations >= PATTERNS;
    let (total, most) = (count(stats.conversations), count(peak));
    let (title, text) = if !enough {
        (
            tr("A little more history will help"),
            tr("Capture at least 5 conversations in this period to see patterns."),
        )
    } else if let [(day, _)] = busiest[..] {
        let share = (peak * 100) as f64 / stats.conversations as f64;
        let text = tr(
            "{peakCount} of {total} conversations ({share}) started on this weekday in the selected period.",
        );
        let text = fill(fill(text, "peakCount", &most), "total", &total);
        (
            fill(
                tr("Most conversations: {busiestDay}"),
                "busiestDay",
                &weekday(*day),
            ),
            fill(text, "share", &format!("{}%", number(share, 0))),
        )
    } else {
        (
            tr("No single busiest day"),
            fill(
                tr(
                    "Your busiest weekdays are tied at {peakCount} conversations each in the selected period.",
                ),
                "peakCount",
                &most,
            ),
        )
    };
    let bars = stats.weekdays.iter().map(|(day, it)| {
        let strong = enough && *it == peak;
        div()
            .flex()
            .items_center()
            .gap_3()
            .text_size(TEXT_XS)
            .child(
                div()
                    .w(px(96.))
                    .flex_shrink_0()
                    .text_color(colors.text_muted)
                    .child(weekday(*day)),
            )
            .child(
                div()
                    .h_5()
                    .flex_1()
                    .min_w_0()
                    .rounded(radius::SM)
                    .bg(colors.muted)
                    .child(
                        div()
                            .h_full()
                            .w(gpui::relative(*it as f32 / peak.max(1) as f32))
                            .rounded(radius::SM)
                            .bg(colors.foreground.opacity(if strong { 0.7 } else { 0.2 })),
                    ),
            )
            .child(
                div()
                    .w(px(40.))
                    .flex_shrink_0()
                    .flex()
                    .justify_end()
                    .child(count(*it)),
            )
    });
    let figure = |label: SharedString, value: SharedString, text: SharedString| {
        card(window)
            .flex_1()
            .min_w_0()
            .p_4()
            .flex()
            .flex_col()
            .gap_2()
            .child(faint(label, colors))
            .child(
                div()
                    .text_size(px(24.))
                    .line_height(px(32.))
                    .font_weight(MEDIUM)
                    .child(value),
            )
            .child(faint(text, colors))
    };
    div()
        .flex()
        .flex_col()
        .gap_8()
        .child(heading(tr("Your conversation patterns")))
        .child(
            card(window)
                .p_5()
                .flex()
                .items_start()
                .gap_3()
                .child(icon("ChartLineData01Icon", px(20.), colors.text_muted).mt(px(2.)))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .text_size(px(16.))
                                .line_height(px(24.))
                                .font_weight(MEDIUM)
                                .child(title),
                        )
                        .child(said(text, colors)),
                ),
        )
        .when(stats.conversations > 0, |view| {
            view.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_5()
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .justify_between()
                            .gap_2()
                            .child(heading(tr("Your week at a glance")))
                            .child(faint(
                                fill(tr("Conversations: {total}"), "total", &total),
                                colors,
                            )),
                    )
                    .child(div().flex().flex_col().gap_3().children(bars)),
            )
        })
        .when(enough, |view| {
            let median = stats.median_minutes.map_or_else(
                || tr("Not available"),
                |minutes| fill(tr("{0} min"), "0", &number(minutes, 1)),
            );
            let timed = tr("Median transcribed time. Conversations with timing: {0}.");
            let per_day = stats.conversations as f64 / stats.conversation_days.max(1) as f64;
            view.child(
                div()
                    .flex()
                    .gap_3()
                    .child(figure(
                        tr("Typical conversation length"),
                        median,
                        fill(timed, "0", &count(stats.timed)),
                    ))
                    .child(figure(
                        tr("Conversations per active day"),
                        number(per_day, 1).into(),
                        tr("Average across the capture days counted above."),
                    )),
            )
        })
        .child(faint(
            tr("Based on captured conversations, including imported transcripts. Each conversation is counted once, on its first capture day in the selected period, using your calendar timezone. Deleted conversations are excluded."),
            colors,
        ))
}

impl Render for InsightsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.read(cx);
        let colors = theme(window);
        let loaded = self.live.as_ref().and_then(|live| {
            let conversations = live.conversations.read(cx);
            conversations.loaded().then(|| conversations.value())
        });
        let title = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .child(page_title(tr("Your insights")))
            .children(loaded.is_some().then(|| {
                button("share-insights", tr("Share card"), "Share08Icon", window)
                    .debug_selector(|| "share-insights".into())
                    .on_click(cx.listener(|this, _, window, cx| this.share(window, cx)))
            }));
        let page = Page::new("insights-page").child(title);
        let page = match loaded {
            None => page.child(said(tr("Loading your insights…"), colors)),
            Some(records) => page.children(self.render_meetings(&records, window, cx)),
        };
        page.child(self.render_dictations(window, cx))
    }
}

impl InsightsPage {
    fn render_meetings(
        &self,
        records: &Rc<Vec<Conversation>>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> [gpui::Div; 4] {
        let colors = theme(window);
        let stats = activity(records, &Zone::now(), starts_on_sunday(), self.range);
        let overview = div()
            .flex()
            .flex_col()
            .gap_5()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(heading(tr("Overview")))
                    .child(self.render_range(window, cx)),
            )
            .child(figures(
                [
                    (tr("Conversations"), count(stats.conversations)),
                    (tr("Hours transcribed"), number(stats.hours, 1)),
                    (tr("Active days"), count(stats.active_days)),
                ],
                window,
            ));
        let year = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .justify_between()
                    .gap_2()
                    .child(heading(tr("Activity over the past year")))
                    .child(faint(
                        fill(tr("Weekly streak: {0}"), "0", &count(stats.streak)),
                        colors,
                    )),
            )
            .child(calendar::year(
                "conversations",
                tr("Daily conversations"),
                &stats.days,
                |count| count.min(4),
                tr("{date}. Conversations: {count}"),
                tr("Every conversation adds to your story."),
                window,
            ));
        [
            overview,
            patterns(&stats, window),
            year,
            faint(
                tr(
                    "Conversation figures include imported transcripts and exclude deleted conversations.",
                ),
                colors,
            ),
        ]
    }
}
