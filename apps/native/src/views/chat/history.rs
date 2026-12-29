use chrono::{DateTime, Local};
use gpui::{
    App, Context, DismissEvent, Div, EventEmitter, FocusHandle, Focusable, Render, SharedString,
    WeakEntity, Window, div, prelude::*, px,
};

use super::ChatView;
use crate::{
    assistant::{Topic, assistant},
    i18n::{fill, tr},
    store::{Chat, Chats},
    ui::{
        a11y::Accessible,
        components::{TEXT_SMALL, TEXT_XS, floating, icon, icon_button, small_label},
        theme::{MEDIUM, radius, theme},
    },
    views::notes::day_group,
};

/// The conversations to go back to.
pub(super) struct History {
    chats: Chats,
    open: String,
    topic: Topic,
    view: WeakEntity<ChatView>,
    shows_archived: bool,
    focus: FocusHandle,
}

impl EventEmitter<DismissEvent> for History {}

impl Focusable for History {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl History {
    pub fn new(
        chats: Chats,
        open: String,
        topic: Topic,
        view: WeakEntity<ChatView>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            chats,
            open,
            topic,
            view,
            shows_archived: false,
            focus: cx.focus_handle(),
        }
    }

    fn choose(&mut self, chat: &Chat, archived: bool, window: &mut Window, cx: &mut Context<Self>) {
        let topic = self.topic;
        assistant(cx).update(cx, |assistant, cx| {
            // Opening an archived chat brings it back to the recent ones.
            if archived {
                assistant.archive(topic, &chat.id, false, cx);
            }
            assistant.open(topic, &chat.id, &chat.title, cx);
        });
        cx.emit(DismissEvent);
        let view = self.view.clone();
        window.defer(cx, move |window, cx| {
            let _ = view.update(cx, |view, cx| view.composer.focus(window, cx));
        });
    }

    fn archive(&mut self, id: &str, cx: &mut Context<Self>) {
        let topic = self.topic;
        assistant(cx).update(cx, |assistant, cx| assistant.archive(topic, id, true, cx));
        if let Some(at) = self.chats.recent.iter().position(|chat| chat.id == id) {
            let chat = self.chats.recent.remove(at);
            self.chats.archived.insert(0, chat);
        }
        cx.notify();
    }

    fn render_row(
        &self,
        chat: &Chat,
        archived: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let colors = theme(window);
        let is_open = chat.id == self.open;
        let time = DateTime::parse_from_rfc3339(&chat.created_at)
            .map(|time| day_group(time.with_timezone(&Local), Local::now()).0)
            .unwrap_or_default();
        let title = SharedString::from(chat.title.clone());
        let (chosen, id) = (chat.clone(), chat.id.clone());
        div()
            .group("chat-row")
            .relative()
            .child(
                div()
                    .id(SharedString::from(format!("chat-{id}")))
                    .debug_selector(|| "chat-row".into())
                    .a11y_menu_item(title.clone())
                    .w_full()
                    .pl(px(10.))
                    .pr_8()
                    .py(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .rounded(radius::SM)
                    .cursor_pointer()
                    .when(is_open, |view| view.bg(colors.layer_2))
                    .hover(|view| view.bg(colors.overlay_hover))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.choose(&chosen, archived, window, cx);
                    }))
                    .child(icon("MessageCircleIcon", px(14.), colors.text_muted))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(14.))
                                    .line_height(px(20.))
                                    .font_weight(MEDIUM)
                                    .text_color(if is_open {
                                        colors.text_base
                                    } else {
                                        colors.text_muted
                                    })
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_size(TEXT_SMALL)
                                    .line_height(px(16.))
                                    .text_color(colors.text_muted)
                                    .child(time),
                            ),
                    ),
            )
            .when(!archived, |view| {
                view.child(
                    div()
                        .absolute()
                        .right_2()
                        .top_0()
                        .bottom_0()
                        .flex()
                        .items_center()
                        .opacity(0.)
                        .group_hover("chat-row", |view| view.opacity(1.))
                        .child(
                            icon_button(
                                SharedString::from(format!("archive-{id}")),
                                tr("Archive chat"),
                                "ArchiveIcon",
                                window,
                            )
                            .size_6()
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.archive(&id, cx);
                                },
                            )),
                        ),
                )
            })
    }
}

impl Render for History {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let row = |chats: &[Chat], archived, cx: &mut Context<Self>| -> Vec<Div> {
            chats
                .iter()
                .map(|chat| self.render_row(chat, archived, window, cx))
                .collect()
        };
        let recent = row(&self.chats.recent, false, cx);
        let archived = if self.shows_archived {
            row(&self.chats.archived, true, cx)
        } else {
            Vec::new()
        };
        let count = self.chats.archived.len();
        floating(window)
            .id("chat-history-list")
            .role(gpui::Role::Menu)
            .track_focus(&self.focus)
            .w(px(288.))
            .max_h(px(320.))
            .overflow_y_scroll()
            .p_1()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(small_label(tr("Recent Chats"), window).px_2())
            .when(recent.is_empty(), |view| {
                view.child(
                    div()
                        .px_3()
                        .py_6()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(6.))
                        .text_size(TEXT_XS)
                        .text_color(colors.text_muted)
                        .child(icon("MessageCircleIcon", px(24.), colors.icon_muted))
                        .child(tr("No recent chats")),
                )
            })
            .children(recent)
            .when(count > 0, |view| {
                let label = if self.shows_archived {
                    tr("Hide archived chats")
                } else {
                    fill(tr("Archived chats ({0})"), "0", &count.to_string())
                };
                view.child(
                    div()
                        .mt_1()
                        .pt_1()
                        .border_t_1()
                        .border_color(colors.border_muted)
                        .child(
                            div()
                                .id("chat-archived")
                                .a11y_button(label.clone())
                                .h_7()
                                .px_2()
                                .flex()
                                .items_center()
                                .gap_2()
                                .rounded(radius::SM)
                                .text_size(TEXT_SMALL)
                                .text_color(colors.text_muted)
                                .cursor_pointer()
                                .hover(|view| view.bg(colors.overlay_hover))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.shows_archived = !this.shows_archived;
                                    cx.notify();
                                }))
                                .child(icon("ArchiveIcon", px(14.), colors.icon_muted))
                                .child(label),
                        ),
                )
            })
            .children(archived)
    }
}
