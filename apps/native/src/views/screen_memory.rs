//! The screen memory: the search of what was on the screen, and the recap of
//! each day. What runs is in `crate::screen_history`.

use std::{rc::Rc, sync::Arc, time::Duration};

use chrono::{DateTime, Local, NaiveDate};
use gpui::{
    AnyElement, App, Context, Entity, ObjectFit, Render, RenderImage, SharedString, Subscription,
    Task, Window, div, img, prelude::*, px,
};
use image::Frame;

use super::{
    page::{Page, page_title},
    settings::{self, open_part},
};
use crate::{
    i18n::{date_text, time_text, tr},
    preferences::preferences,
    screen_history::{
        Day, HistoryNews, MemoryPhase, Moment, ReadsPictures, Recap, ScreenHistory, Usage,
        exclusions, hold_reason, in_language, screen_history,
    },
    store::recaps_stay_here,
    ui::{
        a11y::Accessible,
        components::{
            TEXT, TEXT_XS, button, empty_state, field, icon_button, primary_button, text_button,
        },
        input::{InputEvent, TextInput},
        markdown::{Links, Markdown},
        theme::{MEDIUM, radius, theme},
    },
};

const PAUSE: Duration = Duration::from_millis(200);
const EVERY: Duration = Duration::from_secs(30);
/// Without words, only the newest: the rest is for the search to find.
const NEWEST: usize = 10;

/// What the screen memory holds and lacks, read again and again while something
/// shows it.
pub struct Watched {
    pub usage: Option<Usage>,
    pub reads: Option<ReadsPictures>,
    _clock: Task<()>,
    _changes: Vec<Subscription>,
}

impl Watched {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut changes = Vec::new();
        if let Some(history) = screen_history(cx) {
            changes.push(cx.subscribe(&history, |this: &mut Self, _, news, cx| {
                if let HistoryNews::MemoryChanged = news {
                    this.read(cx);
                }
            }));
            changes.push(cx.observe(&history, |this, _, cx| {
                this.read(cx);
                cx.notify();
            }));
        }
        Self {
            usage: None,
            reads: None,
            _clock: cx.spawn(async move |this, cx| {
                while this.update(cx, |this, cx| this.read(cx)).is_ok() {
                    cx.background_executor().timer(EVERY).await;
                }
            }),
            _changes: changes,
        }
    }

    pub fn read(&mut self, cx: &mut Context<Self>) {
        let Some(history) = screen_history(cx) else {
            return;
        };
        let history = history.read(cx);
        let (usage, reads) = (history.usage(cx), history.reads_pictures(cx));
        cx.spawn(async move |this, cx| {
            let usage = usage.await.ok();
            let _ = this.update(cx, |this, cx| {
                this.usage = usage.or(this.usage.take());
                cx.notify();
            });
            let reads = reads.await.ok();
            let _ = this.update(cx, |this, cx| {
                this.reads = reads.or(this.reads.take());
                cx.notify();
            });
        })
        .detach();
    }

    pub fn holds(&self) -> bool {
        self.usage.as_ref().is_some_and(|usage| usage.moments > 0)
    }
}

/// Why neither may run, whatever its own switch says.
pub fn blocked(cx: &App) -> Option<SharedString> {
    let settings = preferences(cx).read(cx).settings();
    if settings.is_on("privacy_mode") {
        Some(tr("Paused while Privacy Mode is on."))
    } else {
        exclusions(&settings).is_none().then(|| {
            tr("Your list of apps to leave out could not be read, so nothing is kept until you save it again.")
        })
    }
}

/// What one of the two does now, with whether it failed.
pub fn state_text(text: SharedString, failed: bool, window: &Window) -> AnyElement {
    let colors = theme(window);
    div()
        .id("history-state")
        .a11y_status(text.clone(), failed)
        .min_w_0()
        .text_size(TEXT_XS)
        .line_height(px(16.))
        .text_color(if failed {
            colors.danger
        } else {
            colors.text_muted
        })
        .child(text)
        .into_any_element()
}

/// Whether the screen memory is running, and the button that pauses it.
pub fn memory_state(window: &Window, cx: &App) -> Option<AnyElement> {
    let history = screen_history(cx)?;
    let status = &history.read(cx).status().memory;
    let (text, failed) = match (status.phase, status.hold) {
        (MemoryPhase::Off, _) => (blocked(cx).unwrap_or_default(), false),
        (MemoryPhase::On, _) => (tr("On. Librelog's menu shows it while it runs."), false),
        (MemoryPhase::Held, Some(hold)) => (hold_reason(hold), false),
        _ => (
            in_language(status.error.as_deref().unwrap_or_default()),
            true,
        ),
    };
    let runs = matches!(status.phase, MemoryPhase::On | MemoryPhase::Held);
    let pause = runs.then(|| {
        let label = if status.paused {
            tr("Resume")
        } else {
            tr("Pause")
        };
        let history = history.clone();
        text_button("pause-memory", label, window)
            .flex_shrink_0()
            .on_click(move |_, _, cx| history.read(cx).toggle_pause())
    });
    Some(
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .child(state_text(text, failed, window))
            .children(pause)
            .into_any_element(),
    )
}

fn trouble(id: &'static str, text: SharedString, window: &Window) -> AnyElement {
    div()
        .id(id)
        .a11y_status(text.clone(), true)
        .text_size(TEXT)
        .text_color(theme(window).danger)
        .child(text)
        .into_any_element()
}

fn quiet(text: SharedString, window: &Window) -> AnyElement {
    div()
        .text_size(TEXT)
        .line_height(px(20.))
        .text_color(theme(window).text_muted)
        .child(text)
        .into_any_element()
}

/// The moment whose picture is shown.
struct Seen {
    id: i64,
    picture: Option<Arc<RenderImage>>,
    problem: Option<SharedString>,
    deleting: bool,
    _read: Task<()>,
}

/// A day, as it is kept.
struct Kept {
    is_empty: bool,
    recap: Option<Rc<Markdown>>,
}

/// What the page has read, only while someone sees it.
struct Read {
    watched: Entity<Watched>,
    found: Option<Result<Vec<Moment>, SharedString>>,
    kept: Option<Result<Kept, SharedString>>,
    seen: Option<Seen>,
    writing: bool,
    unwritten: Option<SharedString>,
    searching: Task<()>,
    reading: Task<()>,
    write: Task<()>,
    _clock: Task<()>,
    _changes: Vec<Subscription>,
}

pub struct ScreenMemoryPage {
    query: Entity<TextInput>,
    read: Option<Read>,
    day: NaiveDate,
    /// Pictures that left the page and are still on the card.
    gone: Vec<Arc<RenderImage>>,
    _subscriptions: Vec<Subscription>,
}

impl ScreenMemoryPage {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| {
            let hint = tr("Search text, apps, websites and titles");
            TextInput::new(hint.clone(), cx)
                .inline()
                .text_size(TEXT)
                .label(hint)
        });
        let subscriptions = vec![
            cx.observe(&preferences(cx), |_, _, cx| cx.notify()),
            cx.subscribe(&query, |this, _, event, cx| {
                if matches!(event, InputEvent::Changed) {
                    this.search(PAUSE, cx);
                }
            }),
        ];
        Self {
            query,
            read: None,
            day: Local::now().date_naive(),
            gone: Vec::new(),
            _subscriptions: subscriptions,
        }
    }

    /// Reads what it shows, since someone sees it now.
    pub fn enter(&mut self, cx: &mut Context<Self>) {
        let Some(history) = screen_history(cx).filter(|_| self.read.is_none()) else {
            return;
        };
        let watched = cx.new(Watched::new);
        self.day = Local::now().date_naive();
        self.read = Some(Read {
            _changes: vec![
                cx.observe(&watched, |_, _, cx| cx.notify()),
                cx.subscribe(&history, |this, _, news, cx| {
                    if let HistoryNews::MemoryChanged = news {
                        this.search(Duration::ZERO, cx);
                        this.read_day(cx);
                    }
                }),
            ],
            watched,
            found: None,
            kept: None,
            seen: None,
            writing: false,
            unwritten: None,
            searching: Task::ready(()),
            reading: Task::ready(()),
            write: Task::ready(()),
            _clock: cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(EVERY).await;
                    let known = this.update(cx, |this, cx| {
                        this.search(Duration::ZERO, cx);
                        this.read_day(cx);
                    });
                    if known.is_err() {
                        return;
                    }
                }
            }),
        });
        self.search(Duration::ZERO, cx);
        self.read_day(cx);
        cx.notify();
    }

    /// Keeps nothing of the screen while nobody sees it.
    pub fn leave(&mut self, cx: &mut Context<Self>) {
        let Some(read) = self.read.take() else {
            return;
        };
        let seen = read.seen.and_then(|seen| seen.picture);
        for picture in self.gone.drain(..).chain(seen) {
            cx.defer(move |cx| cx.drop_image(picture, None));
        }
        self.query
            .update(cx, |query, cx| query.set_text(String::new(), cx));
    }

    fn words(&self, cx: &App) -> String {
        self.query.read(cx).buffer.text.trim().to_owned()
    }

    fn search(&mut self, after: Duration, cx: &mut Context<Self>) {
        let words = self.words(cx);
        let (Some(read), Some(history)) = (&mut self.read, screen_history(cx)) else {
            return;
        };
        read.searching = cx.spawn(async move |this, cx| {
            if !after.is_zero() {
                cx.background_executor().timer(after).await;
            }
            let found = cx.update(|cx| history.read(cx).search(words, cx)).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(read) = &mut this.read {
                    read.found = Some(found);
                    cx.notify();
                }
            });
        });
    }

    fn read_day(&mut self, cx: &mut Context<Self>) {
        let (Some(read), Some(history)) = (&mut self.read, screen_history(cx)) else {
            return;
        };
        let kept = history.read(cx).day(Day::of(self.day), cx);
        read.reading = cx.spawn(async move |this, cx| {
            let kept = kept.await.map(|(moments, recap)| Kept {
                is_empty: moments.is_empty(),
                recap: recap.map(|Recap { text, .. }| Rc::new(Markdown::read(&text))),
            });
            let _ = this.update(cx, |this, cx| {
                if let Some(read) = &mut this.read {
                    read.kept = Some(kept);
                    cx.notify();
                }
            });
        });
    }

    fn turn_to(&mut self, day: Option<NaiveDate>, cx: &mut Context<Self>) {
        let Some(day) = day.filter(|day| *day <= Local::now().date_naive()) else {
            return;
        };
        self.day = day;
        if let Some(read) = &mut self.read {
            read.kept = None;
            read.unwritten = None;
            read.writing = false;
            read.write = Task::ready(());
        }
        self.read_day(cx);
        cx.notify();
    }

    fn write_recap(&mut self, cx: &mut Context<Self>) {
        let (Some(read), Some(history)) = (&mut self.read, screen_history(cx)) else {
            return;
        };
        let day = Day::of(self.day);
        // It is written and kept even if the page is left meanwhile.
        let written = history.update(cx, |history, cx| history.write_recap(day, cx));
        read.writing = true;
        read.unwritten = None;
        read.write = cx.spawn(async move |this, cx| {
            let written = written.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(read) = &mut this.read {
                    read.writing = false;
                    read.unwritten = written.err();
                    cx.notify();
                }
            });
        });
        cx.notify();
    }

    /// Shows the picture of a moment, or hides it again.
    fn toggle(&mut self, id: i64, cx: &mut Context<Self>) {
        let (Some(read), Some(history)) = (&mut self.read, screen_history(cx)) else {
            return;
        };
        let before = read.seen.take();
        let was_open = before.as_ref().is_some_and(|seen| seen.id == id);
        self.gone.extend(before.and_then(|seen| seen.picture));
        if !was_open {
            let picture = history.read(cx).picture(id, cx);
            let read_it = cx.spawn(async move |this, cx| {
                let decoded = match picture.await {
                    Ok(Some(bytes)) => {
                        cx.background_spawn(async move { decode(&bytes).map(Some) })
                            .await
                    }
                    Ok(None) => Ok(None),
                    Err(why) => Err(why),
                };
                let _ = this.update(cx, |this, cx| {
                    let seen = this.read.as_mut().and_then(|read| read.seen.as_mut());
                    if let Some(seen) = seen.filter(|seen| seen.id == id) {
                        match decoded {
                            Ok(picture) => seen.picture = picture,
                            Err(why) => seen.problem = Some(why),
                        }
                        cx.notify();
                    }
                });
            });
            read.seen = Some(Seen {
                id,
                picture: None,
                problem: None,
                deleting: false,
                _read: read_it,
            });
        }
        cx.notify();
    }

    fn delete(&mut self, id: i64, cx: &mut Context<Self>) {
        let seen = self.read.as_mut().and_then(|read| read.seen.as_mut());
        let (Some(seen), Some(history)) = (seen, screen_history(cx)) else {
            return;
        };
        seen.deleting = true;
        seen.problem = None;
        let deleted = history.update(cx, |history, cx| history.delete(id, cx));
        cx.spawn(async move |this, cx| {
            let deleted = deleted.await;
            let _ = this.update(cx, |this, cx| match deleted {
                Ok(()) => {
                    if this.is_seen(id) {
                        this.toggle(id, cx);
                    }
                }
                Err(why) => {
                    let seen = this.read.as_mut().and_then(|read| read.seen.as_mut());
                    if let Some(seen) = seen.filter(|seen| seen.id == id) {
                        seen.deleting = false;
                        seen.problem = Some(why);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn is_seen(&self, id: i64) -> bool {
        let seen = self.read.as_ref().and_then(|read| read.seen.as_ref());
        seen.is_some_and(|seen| seen.id == id)
    }

    fn render_search(&self, read: &Read, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let is_searched = !self.words(cx).is_empty();
        let mut rows = Vec::new();
        let mut said = None;
        match &read.found {
            Some(Err(why)) => said = Some(trouble("search-trouble", why.clone(), window)),
            Some(Ok(moments)) if moments.is_empty() => {
                let text = if is_searched {
                    tr("Nothing found.")
                } else {
                    tr("Nothing kept yet.")
                };
                said = Some(quiet(text, window));
            }
            Some(Ok(moments)) => {
                let most = if is_searched { usize::MAX } else { NEWEST };
                for moment in moments.iter().take(most) {
                    rows.push(self.render_moment(moment, read, window, cx));
                }
            }
            None => {}
        }
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(heading(tr("Find something you saw")))
            .child(field(self.query.clone(), Some("Search01Icon"), window))
            .children(said)
            .child(div().flex().flex_col().gap_1().children(rows))
            .into_any_element()
    }

    fn render_moment(
        &self,
        moment: &Moment,
        read: &Read,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = theme(window);
        let id = moment.id;
        let names = [&moment.title, &moment.site, &moment.app];
        let name = names.into_iter().find(|name| !name.is_empty());
        let name = SharedString::from(name.cloned().unwrap_or_default());
        let place = [&*moment.app, &*moment.site];
        let place: Vec<_> = place.into_iter().filter(|it| !it.is_empty()).collect();
        let mut about = place.join(" · ");
        if !moment.text.is_empty() {
            let text: Vec<_> = moment.text.split_whitespace().collect();
            about = format!("{about} — {}", text.join(" "));
        }
        let at = DateTime::from_timestamp_millis(moment.started_at).unwrap_or_default();
        let at = at.with_timezone(&Local);
        let time = format!("{}, {}", date_text(at.date_naive()), time_text(at.time()));
        let seen = read.seen.as_ref().filter(|seen| seen.id == id);
        let row = div()
            .id(("moment", id as usize))
            .a11y_button(name.clone())
            .aria_expanded(seen.is_some())
            .debug_selector(|| format!("moment-{id}"))
            .w_full()
            .px_3()
            .py_2()
            .flex()
            .flex_col()
            .gap_1()
            .rounded(radius::MD)
            .cursor_pointer()
            .hover(|view| view.bg(colors.overlay_hover))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle(id, cx)))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(TEXT)
                            .line_height(px(20.))
                            .child(name.clone()),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(TEXT_XS)
                            .text_color(colors.text_muted)
                            .child(time),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .text_size(TEXT_XS)
                    .line_height(px(16.))
                    .line_clamp(2)
                    .text_color(colors.text_muted)
                    .child(about),
            );
        let open = seen.map(|seen| {
            let picture = seen.picture.clone().map(|picture| {
                let size = picture.size(0);
                let ratio = size.width.0 as f32 / size.height.0.max(1) as f32;
                div()
                    .id("moment-picture")
                    .role(gpui::Role::Image)
                    .aria_label(name.clone())
                    .w_full()
                    .flex_shrink_0()
                    .aspect_ratio(ratio)
                    .rounded(radius::MD)
                    .border_1()
                    .border_color(colors.border_base)
                    .child(
                        img(picture)
                            .size_full()
                            .object_fit(ObjectFit::Contain)
                            .rounded(radius::MD),
                    )
            });
            div()
                .px_3()
                .pb_3()
                .flex()
                .flex_col()
                .items_start()
                .gap_2()
                .children(picture)
                .child(
                    text_button("delete-moment", tr("Delete"), window)
                        .when(seen.deleting, |view| view.opacity(0.5))
                        .when(!seen.deleting, |view| {
                            view.on_click(cx.listener(move |this, _, _, cx| this.delete(id, cx)))
                        }),
                )
                .children(
                    seen.problem
                        .clone()
                        .map(|why| trouble("moment-trouble", why, window)),
                )
        });
        div()
            .w_full()
            .rounded(radius::MD)
            .border_1()
            .border_color(colors.border_base)
            .child(row)
            .children(open)
            .into_any_element()
    }

    fn render_recap(&self, read: &Read, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let today = self.day >= Local::now().date_naive();
        let has_model = recaps_stay_here(&preferences(cx).read(cx).settings()).is_some();
        let (is_empty, recap, said) = match &read.kept {
            None => (true, None, None),
            Some(Err(why)) => (
                true,
                None,
                Some(trouble("day-trouble", why.clone(), window)),
            ),
            Some(Ok(kept)) => {
                let said = kept.recap.is_none().then(|| {
                    let text = if kept.is_empty {
                        tr("Nothing was kept on this day.")
                    } else {
                        tr("There is no recap of this day yet.")
                    };
                    quiet(text, window)
                });
                (kept.is_empty, kept.recap.clone(), said)
            }
        };
        let label = if read.writing {
            tr("Writing…")
        } else if recap.is_some() {
            tr("Write it again")
        } else {
            tr("Write a recap")
        };
        let can = has_model && !is_empty && !read.writing;
        let links = Links {
            open: Rc::new(|url, _, cx| {
                if url.starts_with("http") || url.starts_with("mailto:") {
                    cx.open_url(url);
                }
            }),
            hint: Rc::new(|_, _, _| None),
            selection: None,
        };
        let days = div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                icon_button("day-back", tr("Previous day"), "ArrowLeft01Icon", window)
                    .on_click(cx.listener(|this, _, _, cx| this.turn_to(this.day.pred_opt(), cx))),
            )
            .child(
                div()
                    .min_w(px(112.))
                    .text_center()
                    .text_size(TEXT)
                    .child(date_text(self.day)),
            )
            .child(
                icon_button("day-next", tr("Next day"), "ArrowRight01Icon", window)
                    .when(today, |view| view.opacity(0.4).cursor_default())
                    .when(!today, |view| {
                        view.on_click(
                            cx.listener(|this, _, _, cx| this.turn_to(this.day.succ_opt(), cx)),
                        )
                    }),
            );
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap_4()
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(heading(tr("Daily recap")))
                    .child(days),
            )
            .children(recap.map(|recap| {
                div()
                    .w_full()
                    .text_size(px(14.))
                    .line_height(px(22.))
                    .child(recap.draw("recap", &links, window))
            }))
            .children(said)
            .children(
                (!has_model)
                    .then(|| quiet(tr("No recap is written until you choose a model."), window)),
            )
            .child(
                text_button("write-recap", label, window)
                    .when(!can, |view| view.opacity(0.5).cursor_default())
                    .when(can, |view| {
                        view.on_click(cx.listener(|this, _, _, cx| this.write_recap(cx)))
                    }),
            )
            .children(
                read.unwritten
                    .clone()
                    .map(|why| trouble("recap-trouble", why, window)),
            )
            .into_any_element()
    }
}

fn heading(text: SharedString) -> impl IntoElement {
    div()
        .id(text.clone())
        .a11y_heading(text.clone(), 2)
        .text_size(px(14.))
        .line_height(px(20.))
        .font_weight(MEDIUM)
        .child(text)
}

fn decode(bytes: &[u8]) -> Result<Arc<RenderImage>, SharedString> {
    let picture = image::load_from_memory(bytes);
    let mut picture = picture
        .map_err(|error| SharedString::from(error.to_string()))?
        .into_rgba8();
    for pixel in picture.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Ok(Arc::new(RenderImage::new(vec![Frame::new(picture)])))
}

pub fn about_memory() -> SharedString {
    tr(
        "Experimental. Every 10 seconds, takes a picture of the window in front and reads its text, so you can find it later. Both stay on this computer and are never synced. Locked screens, password managers and private windows are left out.",
    )
}

/// The dot beside a row of the sidebar while one of the two runs, for desktops
/// without a tray.
pub fn indicator(of: Runs, window: &Window, cx: &App) -> Option<AnyElement> {
    let history = screen_history(cx)?;
    let history: &ScreenHistory = history.read(cx);
    let (is_on, is_held) = of.state(history);
    let label = match (of, is_on, is_held) {
        (_, false, false) => return None,
        (Runs::Memory, true, _) => tr("Screen memory is on"),
        (Runs::Memory, ..) => tr("Screen memory is paused"),
        (Runs::Replay, true, _) => tr("Replay is on"),
        (Runs::Replay, ..) => tr("Replay is paused"),
    };
    let colors = theme(window);
    let dot = div()
        .debug_selector(|| of.name().into())
        .id(of.name())
        .role(gpui::Role::Image)
        .aria_label(label.clone())
        .tooltip(crate::ui::tooltip::tooltip(label, None))
        .mr_1()
        .size_2()
        .flex_shrink_0()
        .rounded_full()
        .map(|view| {
            if is_on {
                view.bg(colors.danger)
            } else {
                view.border_1().border_color(colors.icon_muted)
            }
        });
    Some(dot.into_any_element())
}

#[derive(Clone, Copy, PartialEq)]
pub enum Runs {
    Memory,
    Replay,
}

impl Runs {
    fn name(self) -> &'static str {
        match self {
            Self::Memory => "memory-runs",
            Self::Replay => "replay-runs",
        }
    }

    /// Whether it is on, or held for now.
    fn state(self, history: &ScreenHistory) -> (bool, bool) {
        use crate::screen_history::ReplayPhase;
        let status = history.status();
        match self {
            Self::Memory => (
                status.memory.phase == MemoryPhase::On,
                status.memory.phase == MemoryPhase::Held,
            ),
            Self::Replay => (
                status.replay.phase == ReplayPhase::On,
                status.replay.phase == ReplayPhase::Held,
            ),
        }
    }
}

impl Render for ScreenMemoryPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        for picture in self.gone.drain(..) {
            let _ = window.drop_image(picture);
        }
        let enabled = preferences(cx)
            .read(cx)
            .settings()
            .is_on("screen_memory_enabled");
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .child(page_title(tr("Screen memory")))
            .child(
                button("memory-settings", tr("Settings"), "Settings02Icon", window)
                    .flex_shrink_0()
                    .on_click(|_, _, cx| open_part(settings::Page::Captures, "memory", cx)),
            );
        let state = enabled.then(|| memory_state(window, cx)).flatten();
        let page = Page::new("screen-memory-page")
            .child(header)
            .children(state);
        let Some(read) = &self.read else {
            return page;
        };
        if enabled || read.watched.read(cx).holds() {
            return page
                .child(self.render_search(read, window, cx))
                .child(self.render_recap(read, window, cx));
        }
        page.child(
            empty_state(
                "Clock01Icon",
                tr("Find anything you saw on screen"),
                Some(about_memory()),
                window,
            )
            .child(
                primary_button("turn-on-memory", tr("Turn on"), window)
                    .mt_4()
                    .on_click(|_, _, cx| {
                        preferences(cx).update(cx, |it, cx| {
                            it.set([("screen_memory_enabled", true.into())], cx);
                        });
                    }),
            ),
        )
    }
}
