use gpui::{Context, Entity, KeyDownEvent, Window, div, prelude::*, px};

use super::{close_draft, page};
use crate::{
    dictation::draft::{Draft, Status},
    i18n::tr,
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, field, icon_button, primary_button},
        input::{InputEvent, TextInput},
        theme::theme,
    },
    views::{Diff, render_diff},
};

pub struct Panel {
    draft: Entity<Draft>,
    input: Entity<TextInput>,
}

impl Panel {
    pub fn new(draft: Entity<Draft>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            TextInput::new(tr("Dictate or type another change"), cx)
                .inline()
                .text_size(TEXT)
                .label(tr("Another change"))
        });
        cx.subscribe(&input, |this: &mut Self, input, event, cx| {
            if matches!(event, InputEvent::Submitted) {
                let said = input.read(cx).buffer.text.to_owned();
                input.update(cx, |input, cx| input.set_text(String::new(), cx));
                this.draft.update(cx, |draft, cx| draft.change(&said, cx));
            }
        })
        .detach();
        cx.observe(&draft, |_, _, cx| cx.notify()).detach();
        let edited = draft.downgrade();
        window.on_window_should_close(cx, move |_, cx| {
            let _ = edited.update(cx, |draft, cx| draft.give_up(cx));
            true
        });
        input.update(cx, |input, cx| input.focus_at_end(window, cx));
        Self { draft, input }
    }

    fn insert(&self, cx: &mut Context<Self>) {
        self.draft.update(cx, |draft, cx| draft.insert(cx));
    }

    fn give_up(&self, cx: &mut Context<Self>) {
        self.draft.update(cx, |draft, cx| draft.give_up(cx));
        close_draft(cx);
    }
}

impl Render for Panel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let draft = self.draft.read(cx);
        let ready = draft.status == Status::Ready && !draft.text.trim().is_empty();
        let changing = draft.status == Status::Changing;
        let diff = Diff::new(&draft.original, &draft.text);
        let wrong = draft.wrong.clone();
        let asked = div()
            .min_w_0()
            .flex_1()
            .text_size(TEXT_XS)
            .text_color(colors.text_muted)
            .children(
                draft
                    .instructions
                    .iter()
                    .map(|text| div().truncate().child(text.clone())),
            );
        let insert = primary_button("draft-insert", tr("Insert"), window)
            .debug_selector(|| "draft-insert".into())
            .when(!ready, |view| view.opacity(0.5))
            .when(ready, |view| {
                view.on_click(cx.listener(|this, _, _, cx| this.insert(cx)))
            })
            .a11y_disabled(!ready);
        page(window)
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                let held = event.keystroke.modifiers;
                match &*event.keystroke.key {
                    "escape" => this.give_up(cx),
                    "enter" if held.control || held.platform => this.insert(cx),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(
                div()
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap_3()
                    .child(asked)
                    .child(
                        icon_button(
                            "draft-discard",
                            tr("Discard the draft"),
                            "Cancel01Icon",
                            window,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.give_up(cx))),
                    ),
            )
            .child(
                div()
                    .id("draft-text")
                    .min_h(px(0.))
                    .flex_1()
                    .overflow_y_scroll()
                    .child(render_diff(&diff, window))
                    .when(changing, |view| {
                        view.child(
                            div()
                                .id("draft-changing")
                                .a11y_status(tr("Applying your change…"), false)
                                .mt_2()
                                .text_size(TEXT_XS)
                                .text_color(colors.text_muted)
                                .child(tr("Applying your change…")),
                        )
                    })
                    .children(wrong.map(|text| {
                        div()
                            .id("draft-wrong")
                            .a11y_status(text.clone(), true)
                            .mt_2()
                            .text_size(TEXT_XS)
                            .text_color(colors.danger)
                            .child(text)
                    })),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .child(field(self.input.clone(), None, window)),
                    )
                    .child(insert),
            )
    }
}
