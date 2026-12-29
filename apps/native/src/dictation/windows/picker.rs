use std::{sync::Arc, time::Duration};

use anlg_db_core::Db;
use anlg_dictation_engine::return_to_app::ReturnTarget;
use gpui::{
    Context, Entity, KeyDownEvent, ScrollHandle, Subscription, Task, Window, div, prelude::*, px,
};

use super::page;
use crate::{
    dictation::dictation,
    i18n::tr,
    store::{self, Dictation, DictationQuery},
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, field},
        input::{InputEvent, TextInput},
        theme::{radius, theme},
    },
    views::written_date,
};

const SHOWN: usize = 50;
const TYPED: Duration = Duration::from_millis(150);

pub struct Picker {
    db: Arc<Db>,
    into: Option<ReturnTarget>,
    search: Entity<TextInput>,
    entries: Vec<Dictation>,
    loaded: bool,
    selected: usize,
    scroll: ScrollHandle,
    was_active: bool,
    loading: Task<()>,
    _away: Subscription,
}

impl Picker {
    pub fn new(
        db: Arc<Db>,
        into: Option<ReturnTarget>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| {
            TextInput::new(tr("Search your dictations"), cx)
                .inline()
                .text_size(TEXT)
                .label(tr("Search your dictations"))
        });
        cx.subscribe(&search, |this: &mut Self, _, event, cx| {
            if matches!(event, InputEvent::Changed) {
                this.selected = 0;
                this.load(TYPED, cx);
            }
        })
        .detach();
        search.update(cx, |search, cx| search.focus_at_end(window, cx));
        let away = cx.observe_window_activation(window, |this, window, _| {
            // A window is not in front yet while it opens.
            if window.is_window_active() {
                this.was_active = true;
            } else if this.was_active {
                window.remove_window();
            }
        });
        let mut this = Self {
            db,
            into,
            search,
            entries: Vec::new(),
            loaded: false,
            selected: 0,
            scroll: ScrollHandle::new(),
            was_active: false,
            loading: Task::ready(()),
            _away: away,
        };
        this.load(Duration::ZERO, cx);
        this
    }

    fn load(&mut self, wait: Duration, cx: &mut Context<Self>) {
        let query = DictationQuery {
            search: self.search.read(cx).buffer.text.to_owned(),
            limit: SHOWN,
            ..Default::default()
        };
        let db = self.db.clone();
        let store = cx.global::<store::Store>().clone();
        self.loading = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let found = store
                .spawn(move |_| async move { store::load_dictations(&db, &query).await })
                .await
                .map_err(anyhow::Error::from)
                .flatten();
            let _ = this.update(cx, |this, cx| {
                match found {
                    Ok(found) => {
                        this.entries = found
                            .list
                            .into_iter()
                            .filter(|entry| !entry.failed() && !entry.shown_text().is_empty())
                            .collect();
                    }
                    Err(error) => tracing::error!(%error, "the history could not be read"),
                }
                this.loaded = true;
                this.selected = this.selected.min(this.entries.len().saturating_sub(1));
                cx.notify();
            });
        });
    }

    fn select(&mut self, at: usize, cx: &mut Context<Self>) {
        self.selected = at.min(self.entries.len().saturating_sub(1));
        self.scroll.scroll_to_item(self.selected);
        cx.notify();
    }

    fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.entries.get(self.selected) else {
            return;
        };
        let (text, into) = (entry.shown_text().to_owned(), self.into.take());
        self.was_active = false;
        window.remove_window();
        dictation(cx).update(cx, |dictation, _| dictation.paste_picked(text, into));
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let back = event.keystroke.modifiers.shift;
        match &*event.keystroke.key {
            "down" => self.select(self.selected + 1, cx),
            "tab" if !back => self.select(self.selected + 1, cx),
            "up" | "tab" => self.select(self.selected.saturating_sub(1), cx),
            "enter" => self.paste(window, cx),
            "escape" => window.remove_window(),
            _ => return,
        }
        cx.stop_propagation();
    }
}

impl Render for Picker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let whole = self
            .entries
            .get(self.selected)
            .map(|entry| entry.shown_text().to_owned())
            .unwrap_or_default();
        let rows = self.entries.iter().enumerate().map(|(at, entry)| {
            let selected = at == self.selected;
            let text = entry.shown_text().replace('\n', " ");
            let mut about = written_date(&entry.created_at);
            if let Some(app) = &entry.app {
                about = format!("{about} · {app}");
            }
            div()
                .id(("picked", at))
                .a11y_option(text.clone(), selected)
                .flex()
                .flex_col()
                .px_2()
                .py_1p5()
                .rounded(radius::MD)
                .when(selected, |view| view.bg(colors.muted))
                .hover(|view| view.bg(colors.muted))
                .child(div().truncate().child(text))
                .child(
                    div()
                        .truncate()
                        .text_size(TEXT_XS)
                        .text_color(colors.text_muted)
                        .child(about),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.selected == at {
                        this.paste(window, cx);
                    } else {
                        this.select(at, cx);
                    }
                }))
        });
        let list = div()
            .id("picker-list")
            .a11y_group(gpui::Role::ListBox, tr("Dictations"))
            .w(px(224.))
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .children(rows)
            .when(self.loaded && self.entries.is_empty(), |view| {
                let text = if self.search.read(cx).buffer.text.is_empty() {
                    tr("There's no dictation to paste yet.")
                } else {
                    tr("No dictation matches.")
                };
                view.child(
                    div()
                        .px_2()
                        .py_1p5()
                        .text_color(colors.text_muted)
                        .child(text),
                )
            });
        let keys = [
            ("↵", tr("Paste")),
            ("↑ ↓", tr("Choose")),
            ("Esc", tr("Close")),
        ];
        page(window)
            .capture_key_down(cx.listener(Self::key))
            .child(field(self.search.clone(), None, window))
            .child(
                div()
                    .min_h(px(0.))
                    .flex_1()
                    .flex()
                    .gap_3()
                    .child(list)
                    .child(
                        div()
                            .id("picker-text")
                            .min_w_0()
                            .flex_1()
                            .overflow_y_scroll()
                            .rounded(radius::MD)
                            .bg(colors.muted.opacity(0.4))
                            .p_3()
                            .child(whole),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap_3()
                    .text_size(TEXT_XS)
                    .text_color(colors.text_muted)
                    .children(keys.map(|(key, does)| {
                        div()
                            .flex()
                            .gap_1()
                            .child(
                                div()
                                    .px_1()
                                    .rounded(radius::SM)
                                    .border_1()
                                    .border_color(colors.border)
                                    .child(key),
                            )
                            .child(does)
                    })),
            )
    }
}
