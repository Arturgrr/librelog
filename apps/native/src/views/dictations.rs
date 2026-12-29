use std::{rc::Rc, sync::Arc, time::Duration};

use anlg_db_core::Db;
use chrono::{DateTime, Local};
use futures::future::BoxFuture;
use gpui::{
    AnyElement, App, ClipboardItem, Context, Entity, EventEmitter, Modifiers, Render, SharedString,
    Subscription, Task, Window, div, list, prelude::*, px,
};

use super::{
    dialog::Dialog,
    dictation_page::{DictationPage, DictationPageEvent, app_name, date_of},
    insights,
    list_column::{list_column, list_header},
    overlays::{Overlays, succeeded},
    page::Page,
};
use crate::{
    i18n::{day, plural, time_text, tr},
    library::{Library, Live},
    store::{self, Dictation, DictationQuery, Dictations, SpokenHistory, Store},
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, empty_state, field, icon, icon_button, mono, small_label},
        input::{InputEvent, TextInput},
        theme::{MEDIUM, radius, theme},
    },
};

const TABLES: &[&str] = &[
    "dictation_history",
    "item_folders",
    "app_settings",
    "synced_preferences",
];
const PAGE: usize = 50;
/// Searches after a pause in the typing.
const PAUSE: Duration = Duration::from_millis(200);
/// How much of a text the list draws.
const SHOWN: usize = 160;

pub enum DictationsEvent {
    OpenNote(String),
}

/// The dictations marked in the list, and where a range of them starts.
#[derive(Clone, Debug, Default, PartialEq)]
struct Selection {
    ids: Vec<String>,
    anchor: Option<String>,
}

impl Selection {
    /// Marks a dictation or not, or all from the last one to it in a `range`.
    fn press(&mut self, id: &str, range: bool, listed: &[String]) {
        let place = |id: &str| listed.iter().position(|other| other == id);
        if range
            && let Some(from) = self.anchor.as_deref().and_then(place)
            && let Some(to) = place(id)
        {
            self.ids = listed[from.min(to)..=from.max(to)].to_vec();
            return;
        }
        match self.ids.iter().position(|other| other == id) {
            Some(at) => {
                self.ids.remove(at);
            }
            None => self.ids.push(id.to_owned()),
        }
        self.anchor = Some(id.to_owned());
    }
}

#[derive(Clone)]
enum Line {
    Group(SharedString),
    Entry {
        /// Its place in the list of the history.
        at: usize,
        title: SharedString,
        time: SharedString,
    },
    More,
}

/// The dictations, and the page of the chosen one.
pub struct DictationsView {
    history: Entity<Live<Dictations>>,
    library: Entity<Library>,
    overlays: Entity<Overlays>,
    query: Entity<TextInput>,
    /// What the history was asked for.
    asked: DictationQuery,
    search: Task<()>,
    selection: Selection,
    page: Option<(Entity<DictationPage>, Subscription)>,
    lines: Rc<Vec<Line>>,
    list: gpui::ListState,
    /// The figures of the whole history, read once they are seen.
    figures: Option<(Entity<Live<SpokenHistory>>, Subscription)>,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<DictationsEvent> for DictationsView {}

impl DictationsView {
    pub fn new(
        library: Entity<Library>,
        overlays: Entity<Overlays>,
        cx: &mut Context<Self>,
    ) -> Self {
        let asked = DictationQuery {
            limit: PAGE,
            ..Default::default()
        };
        let history = Live::new(TABLES, reads(asked.clone()), cx);
        let query = cx.new(|cx| {
            TextInput::new(tr("Search dictations..."), cx)
                .inline()
                .text_size(TEXT)
                .label(tr("Search dictations..."))
        });
        let subscriptions = [
            cx.observe(&history, |this, _, cx| this.arrange(cx)),
            cx.subscribe(&query, |this, _, event, cx| {
                if matches!(event, InputEvent::Changed) {
                    this.selection = Selection::default();
                    this.search = cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(PAUSE).await;
                        let _ = this.update(cx, Self::search);
                    });
                    cx.notify();
                }
            }),
        ];
        Self {
            history,
            library,
            overlays,
            query,
            asked,
            search: Task::ready(()),
            selection: Selection::default(),
            page: None,
            lines: Rc::default(),
            list: gpui::ListState::new(0, gpui::ListAlignment::Top, px(300.)),
            figures: None,
            _subscriptions: subscriptions,
        }
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let search = self.query.read(cx).buffer.text.trim().to_owned();
        self.ask(
            |asked| {
                asked.search = search;
                asked.limit = PAGE;
            },
            cx,
        );
        self.list.scroll_to(gpui::ListOffset::default());
    }

    fn ask(&mut self, change: impl FnOnce(&mut DictationQuery), cx: &mut Context<Self>) {
        let before = self.asked.clone();
        change(&mut self.asked);
        if self.asked != before {
            let asked = self.asked.clone();
            self.history
                .update(cx, |history, cx| history.read_with(reads(asked), cx));
        }
        cx.notify();
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let history = self.history.read(cx).value();
        let lines = lines(&history, Local::now());
        let top = self.list.logical_scroll_top();
        self.list.reset(lines.len());
        self.list.scroll_to(top);
        self.lines = Rc::new(lines);
        let gone = self.asked.opened.is_some()
            && history.opened.is_none()
            && self.page.as_ref().is_some_and(|(page, _)| {
                let page = page.read(cx);
                Some(page.id()) == self.asked.opened.as_deref() && page.is_shown()
            });
        if gone {
            self.page = None;
            self.asked.opened = None;
        }
        cx.notify();
    }

    pub(super) fn open(&mut self, id: String, cx: &mut Context<Self>) {
        self.selection = Selection::default();
        self.ask(|asked| asked.opened = Some(id), cx);
    }

    fn press(&mut self, id: String, modifiers: Modifiers, cx: &mut Context<Self>) {
        if !(modifiers.shift || modifiers.platform || modifiers.control) {
            self.open(id, cx);
            return;
        }
        let history = self.history.read(cx).value();
        let listed: Vec<_> = history.list.iter().map(|entry| entry.id.clone()).collect();
        self.selection.press(&id, modifiers.shift, &listed);
        cx.notify();
    }

    #[cfg(test)]
    pub(super) fn shown(&self, cx: &App) -> Vec<String> {
        let history = self.history.read(cx).value();
        history.list.iter().map(|entry| entry.id.clone()).collect()
    }

    #[cfg(test)]
    pub(super) fn open_page(&self) -> Option<&Entity<DictationPage>> {
        self.page.as_ref().map(|(page, _)| page)
    }

    fn page(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<DictationPage>> {
        let id = self.asked.opened.clone()?;
        if let Some((page, _)) = &self.page
            && page.read(cx).id() == id
        {
            return Some(page.clone());
        }
        let (history, library, overlays) = (
            self.history.clone(),
            self.library.clone(),
            self.overlays.clone(),
        );
        let gone = id.clone();
        let page = cx.new(|cx| DictationPage::new(id, history, library, overlays, cx));
        let events = cx.subscribe_in(
            &page,
            window,
            move |this, _, event, window, cx| match event {
                DictationPageEvent::OpenNote(id) => cx.emit(DictationsEvent::OpenNote(id.clone())),
                DictationPageEvent::Delete => {
                    this.ask_delete(Some(vec![gone.clone()]), window, cx);
                }
            },
        );
        self.page = Some((page.clone(), events));
        Some(page)
    }

    /// The marked dictations that are still in the list.
    fn selected<'a>(&self, history: &'a Dictations) -> Vec<&'a Dictation> {
        history
            .list
            .iter()
            .filter(|entry| self.selection.ids.contains(&entry.id))
            .collect()
    }

    fn copy_selected(&self, cx: &mut Context<Self>) {
        let history = self.history.read(cx).value();
        cx.write_to_clipboard(ClipboardItem::new_string(joined(&self.selected(&history))));
        self.overlays.update(cx, |overlays, cx| {
            overlays.say(tr("Dictations copied"), None, cx);
        });
    }

    /// Asks before deleting some dictations, or all of them.
    fn ask_delete(&self, ids: Option<Vec<String>>, window: &mut Window, cx: &mut Context<Self>) {
        let (title, description, confirm) = match &ids {
            None => (
                tr("Clear dictation history?"),
                tr(
                    "Every saved dictation and its audio are deleted from this computer. This cannot be undone.",
                ),
                tr("Clear all"),
            ),
            Some(ids) => (
                plural(
                    tr(
                        "{count, plural, one {Delete this dictation?} other {Delete # dictations?}}",
                    ),
                    ids.len(),
                ),
                plural(
                    tr(
                        "{count, plural, one {The dictation and its kept audio are deleted from this computer. This cannot be undone.} other {The # dictations and their kept audio are deleted from this computer. This cannot be undone.}}",
                    ),
                    ids.len(),
                ),
                tr("Delete"),
            ),
        };
        let view = cx.weak_entity();
        let run = move |_: String, _: &mut Window, cx: &mut App| {
            let store = cx.global::<Store>();
            let (folder, ids, view) = (store.profile().to_owned(), ids.clone(), view.clone());
            let work = store.spawn(move |db| async move {
                match ids {
                    Some(ids) => store::delete_dictations(&db, &folder, &ids).await,
                    None => store::clear_dictations(&db, &folder).await,
                }
            });
            cx.spawn(async move |cx| {
                if !succeeded(work).await {
                    return Err(tr("Could not delete the dictation. Please try again."));
                }
                let _ = view.update(cx, |view, cx| {
                    view.selection = Selection::default();
                    cx.notify();
                });
                Ok(())
            })
        };
        let dialog =
            cx.new(|cx| Dialog::new(title, description, confirm, Rc::new(run), cx).danger());
        self.overlays
            .update(cx, |overlays, cx| overlays.open_dialog(dialog, window, cx));
    }

    fn render_toolbar(
        &self,
        history: &Dictations,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let selected = self.selected(history);
        if selected.is_empty() {
            return None;
        }
        let colors = theme(window);
        let count = plural(
            tr("{0, plural, one {# selected} other {# selected}}"),
            selected.len(),
        );
        let ids: Vec<_> = selected.iter().map(|entry| entry.id.clone()).collect();
        let has_text = selected.iter().any(|entry| !entry.failed());
        Some(
            div()
                .id("dictations-selected")
                .debug_selector(|| "dictations-selected".into())
                .a11y_group(gpui::Role::Toolbar, tr("Selected dictations"))
                .mt_2()
                .flex_shrink_0()
                .pl_2()
                .pr(px(2.))
                .flex()
                .items_center()
                .gap(px(2.))
                .rounded(radius::MD)
                .bg(colors.layer_2)
                .text_size(TEXT_XS)
                .child(div().min_w_0().flex_1().truncate().child(count))
                .when(has_text, |view| {
                    view.child(
                        icon_button("selected-copy", tr("Copy"), "CopyIcon", window)
                            .on_click(cx.listener(|this, _, _, cx| this.copy_selected(cx))),
                    )
                })
                .child(
                    icon_button("selected-delete", tr("Delete"), "TrashIcon", window).on_click(
                        cx.listener(move |this, _, window, cx| {
                            this.ask_delete(Some(ids.clone()), window, cx);
                        }),
                    ),
                )
                .child(
                    icon_button("selected-none", tr("Deselect all"), "Cancel01Icon", window)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.selection = Selection::default();
                            cx.notify();
                        })),
                ),
        )
    }

    fn render_line(&self, line: &Line, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = theme(window);
        let (at, title, time) = match line {
            Line::Group(group) => return small_label(group.clone(), window).into_any_element(),
            Line::More => {
                return div()
                    .py_2()
                    .flex()
                    .justify_center()
                    .child(
                        quiet_button("dictations-more", tr("Show more"), window).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.ask(|asked| asked.limit += PAGE, cx);
                            }),
                        ),
                    )
                    .into_any_element();
            }
            Line::Entry { at, title, time } => (*at, title.clone(), time.clone()),
        };
        let history = self.history.read(cx).value();
        let Some(entry) = history.list.get(at) else {
            return div().into_any_element();
        };
        let opened = self.asked.opened.as_ref() == Some(&entry.id);
        let marked = self.selection.ids.contains(&entry.id);
        let sign = if entry.failed() {
            Some("AlertCircleIcon")
        } else {
            entry.pinned.then_some("PinIcon")
        };
        let folder = history.folders.get(&entry.id).and_then(|folders| {
            let more = match folders.len() - 1 {
                0 => String::new(),
                more => format!(" +{more}"),
            };
            Some(format!("{}{more}", folders.first()?.replace('/', " / ")))
        });
        let id = entry.id.clone();
        div()
            .pb(px(2.))
            .child(
                div()
                    .id(SharedString::from(format!("dictation-{at}")))
                    .debug_selector(|| format!("dictation-{at}"))
                    .a11y_row(title.clone(), opened || marked)
                    .w_full()
                    .px_3()
                    .py_2()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .rounded(radius::MD)
                    .border_1()
                    .border_color(if marked {
                        colors.ring
                    } else {
                        gpui::transparent_black()
                    })
                    .cursor_pointer()
                    .map(|view| {
                        if opened || marked {
                            view.bg(colors.layer_2)
                        } else {
                            view.hover(|view| view.bg(colors.overlay_hover))
                        }
                    })
                    .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                        this.press(id.clone(), event.modifiers(), cx);
                    }))
                    .children(sign.map(|name| icon(name, px(15.), colors.icon_muted)))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(TEXT)
                                    .line_height(px(20.))
                                    .font_weight(MEDIUM)
                                    .child(title),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .text_size(TEXT_XS)
                                    .line_height(px(17.))
                                    .text_color(colors.text_muted)
                                    .child(div().min_w_0().truncate().child(app_name(entry)))
                                    .child(mono(time).flex_shrink_0())
                                    .children(folder.map(|folder| {
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .child(icon("Folder01Icon", px(12.), colors.icon_muted))
                                            .child(div().min_w_0().truncate().child(folder))
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_list(
        &self,
        history: &Dictations,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = theme(window);
        let header = list_header(tr("Dictations")).when(!history.list.is_empty(), |view| {
            view.child(
                icon_button("dictations-clear", tr("Clear all"), "TrashIcon", window)
                    .on_click(cx.listener(|this, _, window, cx| this.ask_delete(None, window, cx))),
            )
        });
        let lines = self.lines.clone();
        list_column(cx)
            .child(header)
            .child(
                field(self.query.clone(), Some("Search01Icon"), window)
                    .debug_selector(|| "dictations-search".into())
                    .flex_shrink_0(),
            )
            .children(self.render_toolbar(history, window, cx))
            .child(if history.list.is_empty() {
                let nothing = if !self.asked.search.is_empty() {
                    tr("No dictations match your search.")
                } else if history.off {
                    tr(
                        "Dictation history is off. Choose how long to keep dictations to start saving them.",
                    )
                } else {
                    tr("No dictations yet. Dictations you make appear here.")
                };
                div()
                    .px_3()
                    .py_6()
                    .text_center()
                    .text_size(TEXT)
                    .line_height(px(20.))
                    .text_color(colors.text_muted)
                    .when(self.history.read(cx).loaded(), |view| view.child(nothing))
                    .into_any_element()
            } else {
                list(
                    self.list.clone(),
                    cx.processor(move |this, index: usize, window, cx| match lines.get(index) {
                        Some(line) => this.render_line(line, window, cx),
                        None => div().into_any_element(),
                    }),
                )
                .mt_2()
                .flex_1()
                .min_h_0()
                .into_any_element()
            })
    }
}

/// A button without a surface.
fn quiet_button(
    id: &'static str,
    label: SharedString,
    window: &Window,
) -> gpui::Stateful<gpui::Div> {
    let colors = theme(window);
    div()
        .id(id)
        .debug_selector(|| id.into())
        .a11y_button(label.clone())
        .h_7()
        .px_2()
        .flex()
        .flex_shrink_0()
        .items_center()
        .rounded(radius::MD)
        .text_size(TEXT_XS)
        .font_weight(MEDIUM)
        .cursor_pointer()
        .hover(|view| view.bg(colors.overlay_hover))
        .child(label)
}

fn reads(
    query: DictationQuery,
) -> impl Fn(Arc<Db>) -> BoxFuture<'static, anyhow::Result<Dictations>> {
    move |db| {
        let query = query.clone();
        Box::pin(async move { store::load_dictations(&db, &query).await })
    }
}

/// The texts of dictations that are listed newest first, the oldest first.
fn joined(entries: &[&Dictation]) -> String {
    let texts: Vec<_> = entries
        .iter()
        .rev()
        .map(|entry| entry.shown_text().trim())
        .filter(|text| !text.is_empty())
        .collect();
    texts.join("\n\n")
}

/// The pinned dictations, and then the others under the day each is from.
fn lines(history: &Dictations, now: DateTime<Local>) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut last = None;
    for (at, entry) in history.list.iter().enumerate() {
        let date = date_of(&entry.created_at);
        let days = date.map(|date| (now.date_naive() - date.date_naive()).num_days());
        let group = match (entry.pinned, days) {
            (true, _) => tr("Pinned"),
            (false, Some(0)) => tr("Today"),
            (false, Some(1)) => tr("Yesterday"),
            (false, _) => date
                .map(|date| day(date.date_naive(), false).into())
                .unwrap_or_default(),
        };
        if last.as_ref() != Some(&group) {
            lines.push(Line::Group(group.clone()));
            last = Some(group);
        }
        let title = if entry.failed() {
            if entry.cancelled {
                tr("Cancelled")
            } else {
                tr("Not transcribed")
            }
        } else {
            let start: String = entry.shown_text().trim().chars().take(SHOWN).collect();
            start.replace('\n', " ").into()
        };
        lines.push(Line::Entry {
            at,
            title,
            time: date
                .map(|date| time_text(date.time()))
                .unwrap_or_default()
                .into(),
        });
    }
    if history.more {
        lines.push(Line::More);
    }
    lines
}

impl DictationsView {
    fn figures(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let (history, _) = self.figures.get_or_insert_with(|| {
            let history = insights::spoken_history(cx);
            let changed = cx.observe(&history, |_, _, cx| cx.notify());
            (history, changed)
        });
        let history = history.read(cx).value();
        (!history.rows.is_empty())
            .then(|| insights::strip(&insights::summary_of(&history, cx), window))
    }
}

impl Render for DictationsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let history = self.history.read(cx).value();
        let page = match self.page(window, cx) {
            Some(page) => page.into_any_element(),
            None => Page::new("no-dictation")
                .child(empty_state(
                    "Mic01Icon",
                    tr("Choose a dictation"),
                    Some(tr(
                        "Each dictation is saved on this computer with the app it went to and its text. Your history never leaves this computer.",
                    )),
                    window,
                ))
                .children(self.figures(window, cx))
                .into_any_element(),
        };
        div()
            .size_full()
            .flex()
            .child(self.render_list(&history, window, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .bg(colors.bg_base)
                    .border_l_1()
                    .border_color(colors.border_muted)
                    .child(page),
            )
    }
}

#[cfg(test)]
mod tests {
    use chrono::{Duration, SecondsFormat, TimeZone as _};

    use super::*;
    use crate::store::DictationVersion;

    fn entry(id: &str, text: &str, date: DateTime<Local>) -> Dictation {
        let created_at = date.to_rfc3339_opts(SecondsFormat::Millis, false);
        Dictation {
            id: id.into(),
            app: None,
            text: DictationVersion {
                raw_text: text.into(),
                final_text: String::new(),
                provider: None,
                model: None,
                language: None,
                created_at: created_at.clone(),
            },
            created_at,
            inserted: true,
            audio: None,
            versions: Vec::new(),
            raw: false,
            cancelled: false,
            pinned: false,
            transcribe_ms: None,
            refine_ms: None,
        }
    }

    #[test]
    fn a_range_is_marked_from_the_last_one_either_way() {
        let listed = ["5", "4", "3", "2", "1"].map(String::from);
        let mut selection = Selection::default();
        selection.press("4", false, &listed);
        selection.press("2", true, &listed);
        assert_eq!(selection.ids, ["4", "3", "2"]);
        selection.press("5", true, &listed);
        assert_eq!(selection.ids, ["5", "4"]);
        selection.press("4", false, &listed);
        assert_eq!(selection.ids, ["5"]);
        assert_eq!(selection.anchor.as_deref(), Some("4"));
    }

    #[test]
    fn dictations_are_listed_by_day_and_copied_oldest_first() {
        let now = Local.with_ymd_and_hms(2026, 12, 28, 12, 0, 0).unwrap();
        let at = |id, text, days| entry(id, text, now - Duration::days(days));
        let pinned = Dictation {
            pinned: true,
            ..at("a", "one\ntwo", 5)
        };
        let cancelled = Dictation {
            cancelled: true,
            ..at("d", "", 1)
        };
        let list = vec![
            pinned,
            at("b", "three", 0),
            at("c", "", 0),
            cancelled,
            at("e", "x", 9),
        ];
        assert_eq!(
            joined(&list.iter().collect::<Vec<_>>()),
            "x\n\nthree\n\none\ntwo"
        );
        let history = Dictations {
            list,
            more: true,
            ..Default::default()
        };
        let shown: String = lines(&history, now)
            .into_iter()
            .map(|line| match line {
                Line::Group(group) => format!("[{group}]"),
                Line::Entry { title, .. } => format!("{title};"),
                Line::More => "+".into(),
            })
            .collect();
        assert_eq!(
            shown,
            "[Pinned]one two;[Today]three;Not transcribed;[Yesterday]Cancelled;[12/19/2026]x;+"
        );
    }
}
