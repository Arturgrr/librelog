use std::{collections::HashMap, rc::Rc};

use gpui::{
    Context, Div, Entity, EventEmitter, FocusHandle, Focusable, Pixels, Point, Render,
    SharedString, Subscription, Task, Window, div, prelude::*, px,
};

use super::{
    menu::MenuItem,
    note::note_width,
    overlays::{Action, Overlays},
    picker::{Choice, Mark, Picker},
    summary_options::{Again, SummaryOptions},
};
use crate::{
    editor::EditorPane,
    i18n::{fill, tr},
    store::{self, Ask, Length, ShownEdit, Store, SummaryState},
    summarizer::{Failed, LeftOut, Step, summarizer},
    ui::{
        a11y::Accessible,
        components::{
            TEXT, TEXT_XS, empty_state, icon, icon_button, primary_button, text_button,
            title_or_untitled,
        },
        theme::theme,
    },
};

pub enum SummaryEvent {
    /// Write a summary once what is open in the note is stored.
    Write(Box<Ask>),
    /// Take back a change of the assistant once the same is true.
    Undo(String),
}

/// Offers the summary that a meeting ended without.
pub fn say_left_out(
    note: String,
    why: LeftOut,
    overlays: &mut Overlays,
    cx: &mut Context<Overlays>,
) {
    let (text, label, brief) = match why {
        LeftOut::NoWords => {
            let text = tr("No words were recorded, so there is nothing to summarize.");
            overlays.say(text, None, cx);
            return;
        }
        LeftOut::TooShort => (
            tr("Too little was said for the automatic summary."),
            tr("Summarize anyway"),
            true,
        ),
        LeftOut::Off => (
            tr("Automatic summaries are off."),
            tr("Generate summary"),
            false,
        ),
    };
    let write: Action = Rc::new(move |_, cx| {
        let ask = Ask {
            brief,
            ..Ask::default()
        };
        let note = note.clone();
        summarizer(cx).update(cx, |summarizer, cx| summarizer.start(note, ask, cx));
    });
    overlays.say(text, Some((label, write)), cx);
}

/// Everything about the summaries of an open note but their text.
pub struct SummaryView {
    note: String,
    state: SummaryState,
    /// The change that the assistant made to a page, until it is undone or kept.
    changed: HashMap<String, ShownEdit>,
    overlays: Entity<Overlays>,
    /// The text that is being written.
    text: SharedString,
    pane: Option<Entity<EditorPane>>,
    focus: FocusHandle,
    load: Task<()>,
    _summarizer: Subscription,
}

impl EventEmitter<SummaryEvent> for SummaryView {}

impl Focusable for SummaryView {
    fn focus_handle(&self, cx: &gpui::App) -> FocusHandle {
        match &self.pane {
            Some(pane) => pane.focus_handle(cx),
            None => self.focus.clone(),
        }
    }
}

impl SummaryView {
    pub fn new(
        note: String,
        overlays: Entity<Overlays>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let follow = cx.observe_in(&summarizer(cx), window, |this, _, window, cx| {
            this.follow(window, cx);
        });
        let mut view = Self {
            note,
            state: SummaryState::default(),
            changed: HashMap::new(),
            overlays,
            text: SharedString::default(),
            pane: None,
            focus: cx.focus_handle(),
            load: Task::ready(()),
            _summarizer: follow,
        };
        view.follow(window, cx);
        view
    }

    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let summarizer = summarizer(cx);
        let text = summarizer
            .read(cx)
            .writing(&self.note)
            .map(|writing| writing.text.clone())
            .unwrap_or_default();
        if text != self.text {
            self.text = text;
            if self.text.trim().is_empty() {
                self.pane = None;
            } else {
                let body = store::text_page(&self.text);
                match &self.pane {
                    Some(pane) => pane.update(cx, |pane, cx| pane.set_body(body, cx)),
                    None => {
                        let pane = cx.new(|cx| EditorPane::new(body, window, cx).read_only());
                        self.pane = Some(pane);
                    }
                }
            }
        }
        cx.notify();
    }

    /// Reads again what the summaries are shown with.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let note = self.note.clone();
        let load = cx.global::<Store>().spawn(|db| async move {
            let state = store::load_summary_states(&db, &note).await?;
            let mut changed = HashMap::new();
            for page in state.pages.keys() {
                if let Some(edit) = store::shown_summary_edit(&db, page).await? {
                    changed.insert(page.clone(), edit);
                }
            }
            anyhow::Ok((state, changed))
        });
        self.load = cx.spawn(async move |this, cx| {
            let (state, changed) = match load.await {
                Ok(Ok(state)) => state,
                Ok(Err(error)) => {
                    tracing::error!(%error, "could not load the state of the summaries");
                    return;
                }
                Err(_) => return,
            };
            let _ = this.update(cx, |this, cx| {
                if this.state != state || this.changed != changed {
                    (this.state, this.changed) = (state, changed);
                    cx.notify();
                }
            });
        });
    }

    /// What the assistant changed in a page.
    pub fn change_of(&self, page: &str) -> Option<&ShownEdit> {
        self.changed.get(page)
    }

    /// Whether a note without a summary has something to say about one.
    pub fn has_something(&self, cx: &gpui::App) -> bool {
        self.state.said != Length::Nothing || self.at_work(cx) || self.failed(cx).is_some()
    }

    pub fn at_work(&self, cx: &gpui::App) -> bool {
        summarizer(cx).read(cx).writing(&self.note).is_some()
    }

    fn failed(&self, cx: &gpui::App) -> Option<Failed> {
        summarizer(cx).read(cx).failed(&self.note).cloned()
    }

    /// The page that is being written or could not be.
    pub fn page(&self, cx: &gpui::App) -> Option<String> {
        let summarizer = summarizer(cx).read(cx);
        match summarizer.writing(&self.note) {
            Some(writing) => writing.page.clone(),
            None => summarizer.failed(&self.note)?.page.clone(),
        }
    }

    pub fn open_menu(
        &mut self,
        page: String,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.at_work(cx) {
            return;
        }
        let this = cx.weak_entity();
        let item = |icon, label, run: fn(&mut Self, String, &mut Window, &mut Context<Self>)| {
            let (this, page) = (this.clone(), page.clone());
            MenuItem::new(icon, label, move |window, cx| {
                let _ = this.update(cx, |this, cx| run(this, page.clone(), window, cx));
            })
        };
        let items = vec![
            item("RotateCcwIcon", tr("Regenerate"), Self::regenerate),
            item(
                "Settings02Icon",
                tr("Regenerate with options…"),
                |this, page, window, cx| this.ask(page, None, window, cx),
            ),
            item(
                "NotebookIcon",
                tr("Choose a template"),
                Self::choose_template,
            ),
        ];
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_menu(items, position, window, cx);
        });
    }

    fn is_edited(&self, page: &str) -> bool {
        self.state.pages.get(page).is_some_and(|page| page.edited)
    }

    fn regenerate(&mut self, page: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_edited(&page) {
            self.ask(page, None, window, cx);
        } else {
            self.write(Some(page), None, Again::default(), cx);
        }
    }

    fn write(
        &mut self,
        page: Option<String>,
        template: Option<String>,
        again: Again,
        cx: &mut Context<Self>,
    ) {
        cx.emit(SummaryEvent::Write(Box::new(Ask {
            page,
            template,
            instruction: again.instruction,
            model: again.model,
            brief: self.state.said == Length::Little,
            ..Ask::default()
        })));
    }

    /// Asks what should be different this time, and says what would be lost.
    fn ask(
        &mut self,
        page: String,
        template: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.weak_entity();
        let edited = self.is_edited(&page);
        let known = self.state.language.clone();
        let run = move |again: Again, cx: &mut gpui::App| {
            let _ = this.update(cx, |this, cx| {
                let (page, template) = (Some(page.clone()), template.clone());
                if again.language == this.state.language {
                    return this.write(page, template, again, cx);
                }
                this.state.language = again.language.clone();
                let (note, language) = (this.note.clone(), again.language.clone());
                let kept = cx.global::<Store>().spawn(move |db| async move {
                    store::set_summary_language(&db, &note, &language).await
                });
                cx.spawn(async move |this, cx| {
                    let kept = kept.await;
                    if !matches!(kept, Ok(Ok(()))) {
                        tracing::error!(?kept, "could not keep the language of a summary");
                    }
                    let _ = this.update(cx, |this, cx| this.write(page, template, again, cx));
                })
                .detach();
            });
        };
        let dialog = cx.new(|cx| SummaryOptions::new(edited, known, Rc::new(run), cx));
        self.overlays
            .update(cx, |overlays, cx| overlays.open_dialog(dialog, window, cx));
    }

    fn choose_template(&mut self, page: String, window: &mut Window, cx: &mut Context<Self>) {
        let of = page.clone();
        let load = cx.global::<Store>().spawn(|db| async move {
            let templates = store::load_templates(&db).await?;
            anyhow::Ok((templates, store::summary_template(&db, &of).await?))
        });
        cx.spawn_in(window, async move |this, cx| {
            let (templates, used) = match load.await {
                Ok(Ok(loaded)) => loaded,
                failed => {
                    tracing::error!(?failed, "could not load the templates");
                    return;
                }
            };
            let mark = |id: &str| {
                if id == used { Mark::Chosen } else { Mark::None }
            };
            let mut choices = vec![Choice {
                mark: mark(""),
                label: tr("Auto"),
                icon: Some("SparkleIcon"),
                ..Choice::default()
            }];
            choices.extend(templates.list.iter().map(|template| Choice {
                key: template.id.clone(),
                label: title_or_untitled(&template.text.title),
                icon: Some("NotebookIcon"),
                depth: 0,
                folder: None,
                mark: mark(&template.id),
            }));
            let _ = this.update_in(cx, |this, window, cx| {
                this.show_templates(page, choices, window, cx);
            });
        })
        .detach();
    }

    fn show_templates(
        &mut self,
        page: String,
        choices: Vec<Choice>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.weak_entity();
        let picker = cx.new(|cx| {
            Picker::new(
                tr("Search templates..."),
                tr("No templates found"),
                move |query, _| {
                    let query = query.trim().to_lowercase();
                    let mut found = choices.clone();
                    found.retain(|choice| choice.label.to_lowercase().contains(&query));
                    found
                },
                move |template, window, cx| {
                    let (page, template) = (page.clone(), template.to_owned());
                    let _ = this.update(cx, |this, cx| {
                        if this.is_edited(&page) {
                            // The list closes first.
                            cx.defer_in(window, |this, window, cx| {
                                this.ask(page, Some(template), window, cx);
                            });
                        } else {
                            this.write(Some(page), Some(template), Again::default(), cx);
                        }
                    });
                },
                cx,
            )
        });
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_at_top(picker, window, cx);
        });
    }

    fn keep(&self, page: String, cx: &mut Context<Self>) {
        let work = cx
            .global::<Store>()
            .spawn(|db| async move { store::keep_summary(&db, &page).await });
        self.overlays.update(cx, |overlays, cx| {
            overlays.watch(work, tr("Something went wrong"), cx);
        });
    }

    /// What there is to know about a summary, above it.
    pub fn banners(&self, page: &str, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        if let Some(edit) = self.changed.get(page) {
            return Some(self.render_changed(&edit.id, window, cx));
        }
        let fresh = self.state.pages.get(page)?;
        let (text, keep) = if let Some(model) = &fresh.fallback_model {
            let text =
                tr("Written with {model}, your fallback model, because the summary model failed.");
            (fill(text, "model", model), tr("Dismiss"))
        } else if fresh.transcript_changed {
            (
                tr("The transcript changed after this summary was written."),
                tr("Keep this summary"),
            )
        } else {
            return None;
        };
        let (again, kept) = (page.to_owned(), page.to_owned());
        let row = div()
            .id("summary-banner")
            .a11y_status(text.clone(), false)
            .w_full()
            .max_w(note_width(cx))
            .flex()
            .items_center()
            .gap_2()
            .text_size(TEXT_XS)
            .text_color(theme(window).text_muted)
            .child(div().min_w_0().flex_1().child(text))
            .child(
                text_button("summary-again", tr("Regenerate"), window).on_click(cx.listener(
                    move |this, _, window, cx| {
                        this.regenerate(again.clone(), window, cx);
                    },
                )),
            )
            .child(
                icon_button("summary-keep", keep, "XIcon", window)
                    .debug_selector(|| "summary-keep".into())
                    .on_click(cx.listener(move |this, _, _, cx| this.keep(kept.clone(), cx))),
            );
        Some(div().flex().justify_center().px_6().pb_3().child(row))
    }

    /// Says that the assistant changed the summary, with the way back.
    fn render_changed(&self, edit: &str, window: &Window, cx: &mut Context<Self>) -> Div {
        let text = tr("The chat changed this summary.");
        let (undone, kept) = (edit.to_owned(), edit.to_owned());
        let row = div()
            .id("summary-changed")
            .debug_selector(|| "summary-changed".into())
            .a11y_status(text.clone(), false)
            .w_full()
            .max_w(note_width(cx))
            .flex()
            .items_center()
            .gap_2()
            .text_size(TEXT_XS)
            .text_color(theme(window).text_muted)
            .child(div().min_w_0().flex_1().child(text))
            .child(
                text_button("summary-undo-edit", tr("Undo"), window).on_click(
                    cx.listener(move |_, _, _, cx| cx.emit(SummaryEvent::Undo(undone.clone()))),
                ),
            )
            .child(
                icon_button("summary-keep-edit", tr("Keep the change"), "XIcon", window).on_click(
                    cx.listener(move |this, _, _, cx| {
                        let edit = kept.clone();
                        let work = cx
                            .global::<Store>()
                            .spawn(|db| async move { store::keep_summary_edit(&db, &edit).await });
                        this.overlays.update(cx, |overlays, cx| {
                            overlays.watch(work, tr("Something went wrong"), cx);
                        });
                    }),
                ),
            );
        div().flex().justify_center().px_6().pb_3().child(row)
    }

    fn render_writing(
        &self,
        step: Step,
        slow: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let colors = theme(window);
        let status = match step {
            Step::Part { part, total } => {
                let text = tr("Summarizing part {currentPart} of {partCount}...");
                let text = fill(text, "currentPart", &part.to_string());
                fill(text, "partCount", &total.to_string())
            }
            Step::Combining(parts) => fill(
                tr("Combining {partCount} parts..."),
                "partCount",
                &parts.to_string(),
            ),
            Step::Thinking => tr("Model is thinking..."),
            Step::Reading => tr("Analyzing structure..."),
        };
        let hint = if step == Step::Thinking {
            Some(tr(
                "Reasoning models think through the transcript before writing.",
            ))
        } else if slow {
            Some(tr(
                "On-device models can take a few minutes to warm up before text appears.",
            ))
        } else {
            None
        };
        let status = if self.pane.is_some() {
            tr("Writing the summary…")
        } else {
            status
        };
        let row = div()
            .w_full()
            .max_w(note_width(cx))
            .flex()
            .items_start()
            .gap_2()
            .text_size(TEXT)
            .line_height(px(20.))
            .text_color(colors.text_muted)
            .child(div().h_5().flex().items_center().child(icon(
                "SparkleIcon",
                px(14.),
                colors.icon_muted,
            )))
            .child(
                div()
                    .id("summary-status")
                    .debug_selector(|| "summary-status".into())
                    .a11y_status(status.clone(), false)
                    .min_w_0()
                    .flex_1()
                    .py_1()
                    .child(status)
                    .when(self.pane.is_none(), |view| {
                        view.children(hint.map(|hint| div().text_size(TEXT_XS).child(hint)))
                    }),
            )
            .child(
                text_button("summary-stop", tr("Stop"), window)
                    .debug_selector(|| "summary-stop".into())
                    .on_click(cx.listener(|this, _, _, cx| {
                        let note = this.note.clone();
                        summarizer(cx).update(cx, |summarizer, cx| summarizer.stop(&note, cx));
                    })),
            );
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .justify_center()
                    .px_6()
                    .pb_3()
                    .child(row),
            )
            .children(
                self.pane
                    .clone()
                    .map(|pane| div().flex_1().min_h_0().child(pane)),
            )
    }

    fn render_failed(&self, failed: &Failed, window: &Window, cx: &mut Context<Self>) -> Div {
        let title = if failed.not_set_up {
            tr("Set up AI summaries")
        } else {
            tr("Summary generation failed")
        };
        let has_text = failed
            .page
            .as_ref()
            .is_some_and(|page| self.state.pages.contains_key(page));
        let row = div()
            .mt_4()
            .flex()
            .gap_2()
            .child(
                primary_button("summary-retry", tr("Retry"), window)
                    .debug_selector(|| "summary-retry".into())
                    .on_click(cx.listener(|this, _, _, cx| {
                        let note = this.note.clone();
                        summarizer(cx).update(cx, |summarizer, cx| summarizer.retry(&note, cx));
                    })),
            )
            .when(has_text, |view| {
                view.child(
                    text_button("summary-dismiss", tr("Keep this summary"), window).on_click(
                        cx.listener(|this, _, _, cx| {
                            let note = this.note.clone();
                            summarizer(cx)
                                .update(cx, |summarizer, cx| summarizer.dismiss(&note, cx));
                        }),
                    ),
                )
            });
        let reason = failed.reason.clone();
        empty_state("AlertCircleIcon", title, Some(reason), window).child(row)
    }

    fn render_empty(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        if !self.state.has_model {
            return empty_state(
                "SparkleIcon",
                tr("Set up AI summaries"),
                Some(tr(
                    "Choose an AI provider to generate a summary from this transcript.",
                )),
                window,
            );
        }
        let short = self.state.said == Length::Little;
        let hint = short.then(|| tr("This meeting is too short for the automatic summary."));
        let label = if short {
            tr("Summarize anyway")
        } else {
            tr("Generate summary")
        };
        empty_state("SparkleIcon", tr("No summary yet"), hint, window).child(
            primary_button("summary-write", label, window)
                .debug_selector(|| "summary-write".into())
                .mt_4()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.write(None, None, Again::default(), cx);
                })),
        )
    }
}

impl Render for SummaryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let summarizer = summarizer(cx);
        let writing = summarizer.read(cx).writing(&self.note);
        let view = if let Some((step, slow)) = writing.map(|it| (it.step, it.slow)) {
            self.render_writing(step, slow, window, cx)
        } else if let Some(failed) = self.failed(cx) {
            self.render_failed(&failed, window, cx)
        } else {
            self.render_empty(window, cx)
        };
        div().track_focus(&self.focus).size_full().child(view)
    }
}
