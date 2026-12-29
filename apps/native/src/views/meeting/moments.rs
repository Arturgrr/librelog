use std::time::Duration;

use gpui::{
    App, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, KeyDownEvent, Render,
    SharedString, Window, div, prelude::*, px,
};

use super::MeetingView;
use crate::{
    i18n::tr,
    store::{self, Mark, Store},
    ui::{
        a11y::Accessible,
        components::{
            TEXT, TEXT_XS, floating, icon, icon_button, mono, primary_button, raise, text_button,
        },
        input::TextInput,
        theme::{MEDIUM, radius, theme},
    },
    views::{
        note::note_width,
        overlays::{Overlays, succeeded},
        record::clock,
    },
};

/// Which of the lists over the transcript.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Moments {
    Chapters,
    Marks,
}

impl MeetingView {
    /// Goes to what was said at a time, and plays it when there is a recording.
    pub fn jump(&mut self, time: i64, cx: &mut Context<Self>) {
        let turns = &self.transcript.turns;
        let after = |turn: &store::Turn| turn.words.first().is_some_and(|word| word.start > time);
        let index = turns.iter().position(after).unwrap_or(turns.len());
        self.turns.scroll_to(gpui::ListOffset {
            item_ix: index.saturating_sub(1),
            offset_in_item: px(0.),
        });
        self.play_from(time, cx);
        cx.notify();
    }

    pub(super) fn ask_mark(&self, mark: Mark, window: &mut Window, cx: &mut Context<Self>) {
        let (note, overlays) = (self.note.clone(), self.overlays.clone());
        let dialog = cx.new(|cx| MarkDialog::new(note, mark, overlays, cx));
        self.overlays
            .update(cx, |overlays, cx| overlays.open_dialog(dialog, window, cx));
    }

    fn remove_mark(&self, id: String, cx: &mut Context<Self>) {
        let work = cx
            .global::<Store>()
            .spawn(move |db| async move { store::remove_mark(&db, &id).await });
        self.watch(work, cx);
    }

    pub(super) fn render_moments(
        &self,
        what: Moments,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        struct Row {
            start: i64,
            title: String,
            more: String,
            mark: Option<String>,
        }
        let (title, rows): (SharedString, Vec<Row>) = match what {
            Moments::Chapters => {
                let row = |chapter: &store::Chapter| Row {
                    start: chapter.start,
                    title: chapter.title.clone(),
                    more: chapter.summary.clone(),
                    mark: None,
                };
                let rows = self.transcript.chapters.iter().map(row).collect();
                (tr("Chapters"), rows)
            }
            Moments::Marks => {
                let row = |mark: &Mark| Row {
                    start: mark.start,
                    title: mark.text.clone(),
                    more: mark.comment.clone(),
                    mark: Some(mark.id.clone()),
                };
                let rows = self.transcript.marks.iter().map(row).collect();
                (tr("Highlights"), rows)
            }
        };
        if rows.is_empty() {
            return None;
        }
        let colors = theme(window);
        let open = !self.shut.contains(&what);
        let name = match what {
            Moments::Chapters => "chapters",
            Moments::Marks => "marks",
        };
        let sign = if open {
            "ArrowDown01Icon"
        } else {
            "ArrowRight01Icon"
        };
        let count = rows.len();
        let rows = rows.into_iter().enumerate().map(|(index, row)| {
            let start = row.start;
            div()
                .group("moment")
                .flex()
                .items_start()
                .gap_1()
                .child(
                    div()
                        .id((name, index))
                        .debug_selector(|| format!("{name}-{index}"))
                        .a11y_button(row.title.clone())
                        .flex_1()
                        .min_w_0()
                        .px_1()
                        .py(px(2.))
                        .flex()
                        .items_baseline()
                        .gap_2()
                        .rounded(radius::SM)
                        .cursor_pointer()
                        .hover(|view| view.bg(colors.overlay_hover))
                        .on_click(cx.listener(move |this, _, _, cx| this.jump(start, cx)))
                        .child(
                            mono(clock(Duration::from_millis(start.max(0) as u64)))
                                .flex_shrink_0()
                                .text_size(TEXT_XS)
                                .text_color(colors.text_muted),
                        )
                        .child(div().min_w_0().truncate().child(row.title))
                        .when(!row.more.is_empty(), |view| {
                            view.child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(colors.text_muted)
                                    .child(row.more),
                            )
                        }),
                )
                .children(row.mark.map(|id| {
                    icon_button(
                        ("unmark", index),
                        tr("Remove highlight"),
                        "Cancel01Icon",
                        window,
                    )
                    .size_6()
                    .opacity(0.)
                    .group_hover("moment", |view| view.opacity(1.))
                    .on_click(cx.listener(move |this, _, _, cx| this.remove_mark(id.clone(), cx)))
                }))
        });
        let rows: Vec<_> = rows.collect();
        Some(
            div().flex_shrink_0().px_6().flex().justify_center().child(
                div()
                    .w_full()
                    .max_w(note_width(cx))
                    .py_2()
                    .border_b_1()
                    .border_color(colors.border_weak)
                    .text_size(TEXT)
                    .child(
                        div()
                            .id(name)
                            .debug_selector(|| name.into())
                            .a11y_button(title.clone())
                            .aria_expanded(open)
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_size(TEXT_XS)
                            .font_weight(MEDIUM)
                            .text_color(colors.text_muted)
                            .cursor_pointer()
                            .hover(|view| view.text_color(colors.text_base))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let before = this.shut.len();
                                this.shut.retain(|one| *one != what);
                                if this.shut.len() == before {
                                    this.shut.push(what);
                                }
                                cx.notify();
                            }))
                            .child(icon(sign, px(12.), colors.icon_muted))
                            .child(format!("{title} ({count})")),
                    )
                    .when(open, |view| {
                        view.child(
                            div()
                                .id((name, count))
                                .mt_1()
                                .max_h(px(160.))
                                .overflow_y_scroll()
                                .children(rows),
                        )
                    }),
            ),
        )
    }
}

/// Asks for a comment on a part of the transcript before it is marked.
struct MarkDialog {
    note: String,
    mark: Mark,
    comment: Entity<TextInput>,
    overlays: Entity<Overlays>,
}

impl EventEmitter<DismissEvent> for MarkDialog {}

impl Focusable for MarkDialog {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.comment.focus_handle(cx)
    }
}

impl MarkDialog {
    fn new(note: String, mark: Mark, overlays: Entity<Overlays>, cx: &mut Context<Self>) -> Self {
        let hint = tr("Add a comment (optional)");
        let comment = cx.new(|cx| {
            TextInput::new(hint.clone(), cx)
                .inline()
                .multiline()
                .rows(3, Some(6))
                .text_size(TEXT)
                .label(hint)
        });
        Self {
            note,
            mark,
            comment,
            overlays,
        }
    }

    fn save(&self, cx: &mut Context<Self>) {
        let (note, mut mark) = (self.note.clone(), self.mark.clone());
        mark.comment = self.comment.read(cx).buffer.text.clone();
        let work = cx
            .global::<Store>()
            .spawn(move |db| async move { store::add_mark(&db, &note, mark).await });
        let overlays = self.overlays.clone();
        cx.spawn(async move |this, cx| {
            if succeeded(work).await {
                let _ = this.update(cx, |_, cx| cx.emit(DismissEvent));
            } else {
                overlays.update(cx, |overlays, cx| {
                    overlays.say_failed(tr("Something went wrong"), cx);
                });
            }
        })
        .detach();
    }
}

impl Render for MarkDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        floating(window)
            .id("mark-dialog")
            .debug_selector(|| "mark-dialog".into())
            .a11y_dialog(tr("Highlight"))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "enter" && event.keystroke.modifiers.secondary(cx) {
                    cx.stop_propagation();
                    this.save(cx);
                }
            }))
            .w(px(420.))
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .text_size(TEXT)
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(tr("Highlight")),
            )
            .child(
                div()
                    .text_size(TEXT_XS)
                    .text_color(colors.text_muted)
                    .line_clamp(3)
                    .child(self.mark.text.clone()),
            )
            .child(
                raise(div(), window)
                    .p_2()
                    .rounded(radius::MD)
                    .bg(colors.bg_base)
                    .child(self.comment.clone()),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        text_button("mark-cancel", tr("Cancel"), window)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                    )
                    .child(
                        primary_button("mark-save", tr("Highlight"), window)
                            .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                    ),
            )
    }
}
