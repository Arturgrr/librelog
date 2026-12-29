//! A change that the assistant wants to make to a note, in the place of the page,
//! for the person to read it whole. The chat asks the same until it is settled.

use gpui::{
    Context, DismissEvent, EventEmitter, Render, SharedString, Window, div, prelude::*, px,
};

use super::diff::{Diff, render_diff};
use crate::{
    assistant::assistant,
    i18n::tr,
    store::{EditOf, Proposal},
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_SMALL, icon_button, primary_button, text_button},
        theme::{MEDIUM, theme},
        tooltip::tooltip,
    },
};

pub struct Settle {
    pub call: String,
    pub agreed: bool,
}

pub struct Review {
    call: String,
    of: EditOf,
    title: SharedString,
    page: SharedString,
    diff: Diff,
}

impl EventEmitter<Settle> for Review {}
impl EventEmitter<DismissEvent> for Review {}

impl Review {
    pub fn new(
        proposal: &Proposal,
        title: SharedString,
        page: SharedString,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&assistant(cx), |this, assistant, cx| {
            let waits = assistant
                .read(cx)
                .proposals()
                .any(|proposal| proposal.call == this.call);
            if !waits {
                cx.emit(DismissEvent);
            }
        })
        .detach();
        Self {
            call: proposal.call.clone(),
            of: proposal.of,
            title,
            page,
            diff: Diff::new(&proposal.current, &proposal.proposed),
        }
    }
}

impl Render for Review {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let settle = |agreed: bool| {
            cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, _, cx| {
                cx.emit(Settle {
                    call: this.call.clone(),
                    agreed,
                });
            })
        };
        let yes = match self.of {
            EditOf::Memo => tr("Apply to memo"),
            EditOf::Summary => tr("Apply to summary"),
        };
        let names = div()
            .min_w_0()
            .flex_1()
            .child(
                div()
                    .truncate()
                    .text_size(TEXT)
                    .font_weight(MEDIUM)
                    .child(self.title.clone()),
            )
            .child(
                div()
                    .truncate()
                    .text_size(TEXT_SMALL)
                    .text_color(colors.text_muted)
                    .child(self.page.clone()),
            );
        div()
            .id("review")
            .debug_selector(|| "review".into())
            .a11y_group(gpui::Role::Group, self.title.clone())
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_4()
                    .py_3()
                    .border_b_1()
                    .border_color(colors.border_base)
                    .child(names)
                    .child(
                        text_button("review-decline", tr("Decline"), window)
                            .on_click(settle(false)),
                    )
                    .child(primary_button("review-agree", yes, window).on_click(settle(true)))
                    .child(
                        icon_button("review-close", tr("Close"), "XIcon", window)
                            .tooltip(tooltip(tr("Close"), None))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                    ),
            )
            .child(
                div()
                    .id("review-text")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_4()
                    .py_3()
                    .child(
                        div()
                            .max_w(px(720.))
                            .mx_auto()
                            .text_color(colors.text_muted)
                            .child(render_diff(&self.diff, window)),
                    ),
            )
    }
}
