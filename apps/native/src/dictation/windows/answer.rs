use std::sync::Arc;

use gpui::{
    ClipboardItem, Context, Entity, FocusHandle, KeyDownEvent, Window, div, prelude::*, px,
};

use super::page;
use crate::{
    dictation::answer::{Answer, Status},
    editor::EditorPane,
    i18n::tr,
    store,
    ui::{
        a11y::Accessible,
        components::{TEXT_XS, button, icon_button, text_button},
        theme::theme,
    },
};

pub struct Panel {
    answer: Entity<Answer>,
    pane: Entity<EditorPane>,
    focus: FocusHandle,
}

impl Panel {
    pub fn new(answer: Entity<Answer>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // A page has something in it.
        let page = |text: &str| store::text_page(if text.is_empty() { " " } else { text });
        let first = page(&answer.read(cx).text);
        let pane = cx.new(|cx| EditorPane::new(first, window, cx).read_only());
        cx.observe(&answer, move |this: &mut Self, answer, cx| {
            let body: Arc<str> = page(&answer.read(cx).text);
            this.pane.update(cx, |pane, cx| pane.set_body(body, cx));
            cx.notify();
        })
        .detach();
        let asked = answer.downgrade();
        window.on_window_should_close(cx, move |_, cx| {
            let _ = asked.update(cx, |answer, cx| answer.stop(cx));
            true
        });
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        Self {
            answer,
            pane,
            focus,
        }
    }

    fn close(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.answer.update(cx, |answer, cx| answer.stop(cx));
        window.remove_window();
    }
}

impl Render for Panel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let answer = self.answer.read(cx);
        let (answering, empty) = (answer.status == Status::Answering, answer.text.is_empty());
        let wrong = match &answer.status {
            Status::Failed(text) => Some(text.clone()),
            _ => None,
        };
        let header = div()
            .flex()
            .items_start()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .text_color(colors.text_muted)
                    .child(answer.question.clone()),
            )
            .child(
                icon_button("answer-close", tr("Close"), "Cancel01Icon", window)
                    .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
            );
        let foot = if answering {
            text_button("answer-stop", tr("Stop"), window).on_click(cx.listener(
                |this, _, _, cx| {
                    this.answer.update(cx, |answer, cx| answer.stop(cx));
                },
            ))
        } else {
            button("answer-copy", tr("Copy"), "CopyIcon", window).on_click(cx.listener(
                |this, _, _, cx| {
                    let text = this.answer.read(cx).text.clone();
                    if !text.is_empty() {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                    }
                },
            ))
        };
        page(window)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    this.close(window, cx);
                }
            }))
            .child(header)
            .child(
                div()
                    .min_h(px(0.))
                    .flex_1()
                    .flex()
                    .flex_col()
                    .when(!empty, |view| view.child(self.pane.clone()))
                    .when(empty && answering, |view| {
                        view.child(
                            div()
                                .id("answer-thinking")
                                .a11y_status(tr("Thinking…"), false)
                                .text_color(colors.text_muted)
                                .child(tr("Thinking…")),
                        )
                    }),
            )
            .children(wrong.map(|text| {
                div()
                    .id("answer-wrong")
                    .a11y_status(text.clone(), true)
                    .text_size(TEXT_XS)
                    .text_color(colors.danger)
                    .child(text)
            }))
            .child(div().flex().justify_end().child(foot))
    }
}
