//! A field to try dictation in.

use std::time::Duration;

use anlg_dictation_runtime::DictationPhase;
use gpui::{
    Context, Entity, Focusable as _, Render, SharedString, Task, Window, div, prelude::*, px,
};

use crate::{
    dictation::{Dictated, dictation},
    i18n::tr,
    ui::{
        a11y::Accessible,
        components::{TEXT_XS, icon, raise, text_button},
        input::{InputEvent, TextInput},
        theme::{MEDIUM, radius, theme},
    },
};

/// The text can arrive a moment after the dictation says that it ended.
const LATE: Duration = Duration::from_millis(600);

#[derive(Clone, Copy, PartialEq)]
enum Attempt {
    Waiting,
    Listening,
    Succeeded,
    Missed,
}

pub struct Practice {
    field: Entity<TextInput>,
    /// What the field had when the recording ended.
    before: String,
    attempt: Attempt,
    phase: DictationPhase,
    problem: Option<SharedString>,
    late: Task<()>,
}

impl Practice {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| {
            TextInput::new(
                tr("Click here, then use your dictation shortcut and say something."),
                cx,
            )
            .label(tr("Try it here"))
            .text_size(px(14.))
            .multiline()
            .rows(3, Some(6))
            .inline()
        });
        cx.subscribe(&field, |this: &mut Self, _, event, cx| {
            // What is typed by hand while it records doesn't count.
            if matches!(event, InputEvent::Changed)
                && this.attempt == Attempt::Listening
                && this.phase == DictationPhase::Transcribing
                && this.received(cx)
            {
                this.attempt = Attempt::Succeeded;
                cx.notify();
            }
        })
        .detach();
        let dictation = dictation(cx);
        cx.observe(&dictation, |this: &mut Self, dictation, cx| {
            let phase = dictation.read(cx).status().phase;
            this.follow(phase, cx);
        })
        .detach();
        cx.subscribe(&dictation, |this: &mut Self, _, event, cx| {
            if let Dictated::Failed(why) = event {
                this.problem = Some(why.clone());
                cx.notify();
            }
        })
        .detach();
        Self {
            field,
            before: String::new(),
            attempt: Attempt::Waiting,
            phase: DictationPhase::Idle,
            problem: None,
            late: Task::ready(()),
        }
    }

    fn text(&self, cx: &Context<Self>) -> String {
        self.field.read(cx).buffer.text.clone()
    }

    fn received(&self, cx: &Context<Self>) -> bool {
        let text = self.text(cx);
        !text.trim().is_empty() && text != self.before
    }

    fn follow(&mut self, phase: DictationPhase, cx: &mut Context<Self>) {
        use DictationPhase as Phase;

        let last = std::mem::replace(&mut self.phase, phase);
        if last == phase {
            return;
        }
        let records = |phase| matches!(phase, Phase::Starting | Phase::Recording);
        if records(phase) && !records(last) {
            self.late = Task::ready(());
            self.before = self.text(cx);
            self.problem = None;
            if self.attempt != Attempt::Succeeded {
                self.attempt = Attempt::Listening;
            }
        }
        if phase == Phase::Transcribing {
            self.before = self.text(cx);
        }
        if phase == Phase::Idle {
            self.late = cx.spawn(async move |this, cx| {
                cx.background_executor().timer(LATE).await;
                let _ = this.update(cx, |this, cx| {
                    if this.attempt == Attempt::Listening {
                        this.attempt = if this.received(cx) {
                            Attempt::Succeeded
                        } else {
                            Attempt::Missed
                        };
                        cx.notify();
                    }
                });
            });
        }
        cx.notify();
    }

    fn try_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |field, cx| {
            field.set_text(String::new(), cx);
        });
        self.field.focus_handle(cx).focus(window, cx);
        self.before.clear();
        self.problem = None;
        self.attempt = Attempt::Waiting;
        cx.notify();
    }
}

impl Render for Practice {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let again = |cx: &mut Context<Self>| {
            text_button("practice-again", tr("Try again"), window)
                .on_click(cx.listener(|this, _, window, cx| this.try_again(window, cx)))
        };
        let line = div().flex().flex_wrap().items_center().gap_2();
        let says = |text: SharedString, failed: bool| {
            div()
                .id("practice-status")
                .a11y_status(text.clone(), failed)
                .flex_1()
                .child(text)
        };
        let status = match self.attempt {
            Attempt::Succeeded => line
                .child(icon("CheckmarkCircle02Icon", px(16.), colors.text_base))
                .child(says(
                    tr("It works. Your words went straight into the field."),
                    false,
                ))
                .child(again(cx)),
            Attempt::Missed => match self.problem.clone() {
                Some(why) => line
                    .child(says(why, true).text_color(colors.danger))
                    .child(again(cx)),
                None => line
                    .child(
                        says(
                            tr("Nothing reached the field. Click in it, then try again."),
                            false,
                        )
                        .text_color(colors.text_muted),
                    )
                    .child(again(cx)),
            },
            Attempt::Waiting | Attempt::Listening => {
                let text = match (self.attempt, self.phase) {
                    (Attempt::Waiting, _) => tr("Your words appear in the field when you finish."),
                    (_, DictationPhase::Recording) => tr("Listening…"),
                    (_, DictationPhase::Starting) => tr("Starting microphone…"),
                    _ => tr("Transcribing…"),
                };
                line.text_size(TEXT_XS)
                    .text_color(colors.text_muted)
                    .child(says(text, false))
            }
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .text_size(px(14.))
            .line_height(px(20.))
            .child(div().font_weight(MEDIUM).child(tr("Try it here")))
            .child(
                raise(div(), window)
                    .w_full()
                    .px_2()
                    .py(px(6.))
                    .rounded(radius::MD)
                    .bg(colors.bg_base)
                    .child(self.field.clone()),
            )
            .child(status)
    }
}
