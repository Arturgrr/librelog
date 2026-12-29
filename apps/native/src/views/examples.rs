use std::path::PathBuf;

use gpui::{
    App, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, PathPromptOptions,
    Render, SharedString, Subscription, Task, Window, div, prelude::*, px,
};

use super::chat::spinner;
use crate::{
    helper::{
        Helper,
        format::{LONGEST_EXAMPLE, MOST_EXAMPLES, infer},
    },
    i18n::{fill, tr},
    store::Store,
    ui::{
        a11y::Accessible,
        components::{
            TEXT, TEXT_XS, button, floating, icon, icon_button, primary_button, text_button,
        },
        input::{InputEvent, TextInput},
        theme::{MEDIUM, radius, theme},
    },
};

/// The format that was learned.
pub struct Learned(pub String);

/// Asks for summaries that the person likes, to write the others like them.
pub struct ExamplesDialog {
    examples: Vec<(Entity<TextInput>, Subscription)>,
    work: Option<Task<()>>,
    error: Option<SharedString>,
    focus: FocusHandle,
}

impl EventEmitter<DismissEvent> for ExamplesDialog {}
impl EventEmitter<Learned> for ExamplesDialog {}

impl Focusable for ExamplesDialog {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.examples
            .first()
            .map_or_else(|| self.focus.clone(), |(input, _)| input.focus_handle(cx))
    }
}

impl ExamplesDialog {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut dialog = Self {
            examples: Vec::new(),
            work: None,
            error: None,
            focus: cx.focus_handle(),
        };
        dialog.add(String::new(), cx);
        dialog
    }

    fn add(&mut self, text: String, cx: &mut Context<Self>) {
        let label = format!("{} {}", tr("Example summary"), self.examples.len() + 1);
        let input = cx.new(|cx| {
            let mut input = TextInput::new(tr("Paste a past summary you like..."), cx)
                .inline()
                .multiline()
                .rows(6, Some(12))
                .text_size(TEXT)
                .label(label);
            input.set_text(text, cx);
            input
        });
        let typed = cx.subscribe(&input, |this, _, event, cx| {
            if matches!(event, InputEvent::Changed) {
                this.error = None;
                cx.notify();
            }
        });
        self.examples.push((input, typed));
        cx.notify();
    }

    fn remove(&mut self, index: usize, cx: &mut Context<Self>) {
        drop(self.examples.remove(index));
        if self.examples.is_empty() {
            self.add(String::new(), cx);
        }
        cx.notify();
    }

    fn written(&self, cx: &App) -> Vec<String> {
        self.examples
            .iter()
            .map(|(input, _)| {
                input
                    .read(cx)
                    .buffer
                    .text
                    .replace("\r\n", "\n")
                    .trim()
                    .to_owned()
            })
            .filter(|text| !text.is_empty())
            .collect()
    }

    fn choose_files(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            let files = match chosen.await {
                Ok(Ok(files)) => files.unwrap_or_default(),
                Ok(Err(error)) => {
                    tracing::error!(%error, "could not ask for the examples");
                    return;
                }
                Err(_) => return,
            };
            let _ = this.update(cx, |this, cx| this.add_files(files, cx));
        })
        .detach();
    }

    fn add_files(&mut self, mut files: Vec<PathBuf>, cx: &mut Context<Self>) {
        let room = MOST_EXAMPLES - self.written(cx).len();
        if files.len() > room {
            self.error = Some(tr("You can use up to three example summaries."));
            files.truncate(room);
        }
        let read = cx.background_spawn(async move {
            files
                .iter()
                .map(|file| {
                    let ending = file.extension().and_then(|it| it.to_str());
                    let is_text = ending.is_some_and(|it| {
                        ["md", "markdown", "txt"].contains(&it.to_lowercase().as_str())
                    });
                    std::fs::read_to_string(file)
                        .ok()
                        .filter(|_| is_text)
                        .map(|text| text.replace("\r\n", "\n").trim().to_owned())
                })
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let texts = read.await;
            let _ = this.update(cx, |this, cx| {
                for text in texts {
                    match text {
                        None => {
                            let refused = tr("Examples must be Markdown or plain text files.");
                            this.error = Some(refused);
                        }
                        Some(text) if text.chars().count() > LONGEST_EXAMPLE => {
                            this.error = Some(too_long());
                        }
                        Some(text) if !text.is_empty() => {
                            this.examples
                                .retain(|(it, _)| !it.read(cx).buffer.text.trim().is_empty());
                            this.add(text, cx);
                        }
                        Some(_) => {}
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn learn(&mut self, cx: &mut Context<Self>) {
        let examples = self.written(cx);
        if self.work.is_some() || examples.is_empty() {
            return;
        }
        if examples
            .iter()
            .any(|text| text.chars().count() > LONGEST_EXAMPLE)
        {
            self.error = Some(too_long());
            cx.notify();
            return;
        }
        self.error = None;
        let helper = Helper::of(cx);
        let work = cx
            .global::<Store>()
            .spawn(|_| async move { infer(&helper, examples).await });
        self.work = Some(cx.spawn(async move |this, cx| {
            let answer = work.await;
            let _ = this.update(cx, |this, cx| {
                this.work = None;
                match answer {
                    Ok(Ok(Some(format))) => {
                        cx.emit(Learned(format));
                        cx.emit(DismissEvent);
                    }
                    Ok(Ok(None)) => {
                        this.error = Some(tr("No format requirements were generated"));
                    }
                    Ok(Err(failure)) => {
                        tracing::warn!(%failure, "no format was learned");
                        this.error = Some(failure.text());
                    }
                    Err(error) => {
                        tracing::error!(%error, "learning a format stopped");
                        this.error = Some(tr("Something went wrong"));
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
}

fn too_long() -> SharedString {
    tr("Each example must be 12,000 characters or fewer.")
}

impl Render for ExamplesDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let busy = self.work.is_some();
        let count = self.written(cx).len();
        let title = tr("Improve summary format");
        let more = !busy && self.examples.len() < MOST_EXAMPLES;
        let attach = !busy && count < MOST_EXAMPLES;
        let ready = !busy && count > 0;
        let examples: Vec<_> = self
            .examples
            .iter()
            .enumerate()
            .map(|(index, (input, _))| {
                let number = (index + 1).to_string();
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .font_weight(MEDIUM)
                                    .child(format!("{} {number}", tr("Example summary"))),
                            )
                            .child(
                                icon_button(
                                    ("remove-example", index),
                                    fill(tr("Remove example {0}"), "0", &number),
                                    "TrashIcon",
                                    window,
                                )
                                .when(!busy, |view| {
                                    view.on_click(
                                        cx.listener(move |this, _, _, cx| this.remove(index, cx)),
                                    )
                                }),
                            ),
                    )
                    .child(
                        div()
                            .p_3()
                            .rounded(radius::MD)
                            .border_1()
                            .border_color(colors.border_base)
                            .child(input.clone()),
                    )
            })
            .collect();
        let dim = |view: gpui::Stateful<gpui::Div>, on: bool| {
            view.when(!on, |view| view.opacity(0.5).cursor_default())
        };
        floating(window)
            .id("examples")
            .debug_selector(|| "examples".into())
            .a11y_dialog(title.clone())
            .track_focus(&self.focus)
            .w(px(640.))
            .max_h(px(560.))
            .flex()
            .flex_col()
            .text_size(TEXT)
            .line_height(px(20.))
            .child(
                div()
                    .flex_shrink_0()
                    .px_6()
                    .py_5()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .border_b_1()
                    .border_color(colors.border_muted)
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(div().text_color(colors.text_muted).child(tr("Attach up to three past summaries you like. Librelog will learn how you prefer meeting notes to be structured and written."))),
            )
            .child(
                div()
                    .id("examples-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_6()
                    .py_5()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .flex_shrink_0()
                            .px_3()
                            .py(px(10.))
                            .flex()
                            .gap_2()
                            .rounded(radius::LG)
                            .bg(colors.layer_2)
                            .text_size(TEXT_XS)
                            .line_height(px(16.))
                            .text_color(colors.text_muted)
                            .child(icon("FileTextIcon", px(16.), colors.icon_muted))
                            .child(div().min_w_0().flex_1().child(tr("Examples are used only to improve this format. They are not saved or reused for future meetings."))),
                    )
                    .children(examples)
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                dim(button("examples-add", tr("Add example"), "PlusIcon", window), more).when(
                                    more,
                                    |view| {
                                        view.on_click(cx.listener(|this, _, _, cx| {
                                            this.add(String::new(), cx);
                                        }))
                                    },
                                ),
                            )
                            .child(
                                dim(
                                    button("examples-attach", tr("Attach Markdown or text"), "Upload01Icon", window),
                                    attach,
                                )
                                .when(attach, |view| {
                                    view.on_click(
                                        cx.listener(|this, _, _, cx| this.choose_files(cx)),
                                    )
                                }),
                            )
                            .child(
                                div()
                                    .ml_auto()
                                    .text_size(TEXT_XS)
                                    .text_color(colors.text_muted)
                                    .child(format!("{count} / {MOST_EXAMPLES}")),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .px_6()
                    .py_4()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .border_t_1()
                    .border_color(colors.border_muted)
                    .children(self.error.clone().map(|error| {
                        div()
                            .id("examples-error")
                            .debug_selector(|| "examples-error".into())
                            .a11y_status(error.clone(), true)
                            .min_w_0()
                            .flex_1()
                            .text_color(colors.danger)
                            .child(error)
                    }))
                    .when(busy, |view| {
                        view.child(spinner("examples-busy", px(14.), window))
                    })
                    .child(
                        text_button("examples-cancel", tr("Cancel"), window)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                    )
                    .child(
                        dim(
                            primary_button("examples-learn", tr("Improve format"), window),
                            ready,
                        )
                        .debug_selector(|| "examples-learn".into())
                        .when(ready, |view| {
                            view.on_click(cx.listener(|this, _, _, cx| this.learn(cx)))
                        }),
                    ),
            )
    }
}
