//! The two automations that come with the app.

use std::rc::Rc;

use anlg_meeting_files::MarkdownExportOptions;
use gpui::{
    AnyElement, Context, Entity, EventEmitter, Render, SharedString, Subscription, Window, div,
    prelude::*, px,
};
use serde_json::Value;

use super::{RemoveAsked, kit};
use crate::{
    i18n::tr,
    preferences::preferences,
    store::exports_something,
    ui::{
        components::{button, icon, text_button},
        input::{InputEvent, TextInput},
        theme::theme,
    },
    views::overlays::Overlays,
};

const OPTIONS: &str = "automation_markdown_mirror_options";
pub const DRAFT: &str = "automation_draft_template";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Starter {
    Export,
    Mirror,
}

impl Starter {
    pub const ALL: [Self; 2] = [Self::Export, Self::Mirror];

    /// As the current app names it in the settings.
    pub fn id(self) -> &'static str {
        match self {
            Self::Export => "markdown-export",
            Self::Mirror => "markdown-mirror",
        }
    }

    pub fn enabled(self) -> &'static str {
        match self {
            Self::Export => "automation_markdown_export_enabled",
            Self::Mirror => "automation_markdown_mirror_enabled",
        }
    }

    pub fn directory(self) -> &'static str {
        match self {
            Self::Export => "automation_markdown_export_directory",
            Self::Mirror => "automation_markdown_mirror_directory",
        }
    }

    fn last_run(self) -> &'static str {
        match self {
            Self::Export => "automation_markdown_export_last_run",
            Self::Mirror => "automation_markdown_mirror_last_run",
        }
    }

    pub fn title(self) -> SharedString {
        match self {
            Self::Export => tr("Export every meeting as Markdown"),
            Self::Mirror => tr("Mirror meetings to a notes folder"),
        }
    }

    pub fn description(self) -> SharedString {
        match self {
            Self::Export => tr("Save completed meetings as local Markdown files."),
            Self::Mirror => {
                tr("Keep one Markdown file per meeting up to date for Obsidian or Logseq.")
            }
        }
    }

    fn preview(self) -> SharedString {
        match self {
            Self::Export => tr("A Markdown file with the note, summary, and transcript."),
            Self::Mirror => tr("One Markdown file per meeting that follows every edit."),
        }
    }

    fn steps(self) -> [(SharedString, SharedString); 3] {
        match self {
            Self::Export => [
                (
                    tr("Meeting ends"),
                    tr("Wait until the transcript and note are complete."),
                ),
                (
                    tr("Render canonical Markdown"),
                    tr("Combine metadata, summary, notes, and transcript."),
                ),
                (
                    tr("Write to a folder"),
                    tr("Use a stable filename in the configured export directory."),
                ),
            ],
            Self::Mirror => [
                (
                    tr("A meeting changes"),
                    tr("Wait a few seconds after the last edit, and until a recording ends."),
                ),
                (
                    tr("Render canonical Markdown"),
                    tr(
                        "Use the export format, keeping properties you added to the file's YAML header.",
                    ),
                ),
                (
                    tr("Update the folder"),
                    tr(
                        "Rename the file when the title changes, and remove it when the meeting is deleted or marked sensitive.",
                    ),
                ),
            ],
        }
    }
}

pub struct StarterPage {
    starter: Starter,
    overlays: Entity<Overlays>,
    preview: bool,
    /// The format of the files that mirror the meetings, as it is stored and as
    /// it was changed here.
    stored: String,
    options: MarkdownExportOptions,
    filename: Entity<TextInput>,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<RemoveAsked> for StarterPage {}

fn read(stored: &str) -> MarkdownExportOptions {
    serde_json::from_str(stored).unwrap_or_default()
}

impl StarterPage {
    pub fn new(starter: Starter, overlays: Entity<Overlays>, cx: &mut Context<Self>) -> Self {
        let stored = preferences(cx).read(cx).settings().text(OPTIONS);
        let options = read(&stored);
        let filename = kit::filename_input(&options.filename, cx);
        Self {
            starter,
            overlays,
            preview: false,
            stored,
            options,
            _subscriptions: [
                cx.observe(&preferences(cx), |this, _, cx| this.follow(cx)),
                cx.subscribe(&filename, |this, input, event, cx| {
                    if matches!(event, InputEvent::Changed) {
                        this.options.filename = input.read(cx).buffer.text.clone();
                        cx.notify();
                    }
                }),
            ],
            filename,
        }
    }

    pub fn starter(&self) -> Starter {
        self.starter
    }

    /// The form starts again from what is stored when that is another one.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let stored = preferences(cx).read(cx).settings().text(OPTIONS);
        if stored != self.stored {
            self.options = read(&stored);
            self.stored = stored;
            super::put(&self.filename, &self.options.filename, cx);
        }
        cx.notify();
    }

    fn set(
        &self,
        values: impl IntoIterator<Item = (&'static str, Value)>,
        done: Option<SharedString>,
        cx: &mut Context<Self>,
    ) {
        preferences(cx).update(cx, |it, cx| it.set(values, cx));
        if let Some(done) = done {
            self.overlays
                .update(cx, |overlays, cx| overlays.say(done, None, cx));
        }
    }

    fn enable(&mut self, on: bool, cx: &mut Context<Self>) {
        let done = if on {
            tr("Automation enabled")
        } else {
            tr("Automation disabled")
        };
        let values = [
            (DRAFT, self.starter.id().into()),
            (self.starter.enabled(), on.into()),
        ];
        self.set(values, Some(done), cx);
    }

    fn render_actions(
        &self,
        enabled: bool,
        ready: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let preview = if self.preview {
            tr("Hide preview")
        } else {
            tr("Preview")
        };
        let switch = if enabled {
            text_button("automation-disable", tr("Disable"), window)
                .on_click(cx.listener(|this, _, _, cx| this.enable(false, cx)))
        } else {
            kit::ready_button(
                kit::enable_button(window),
                (!ready).then(|| tr("Choose an export folder first.")),
                cx.listener(|this, _, _, cx| this.enable(true, cx)),
            )
        };
        vec![
            button("automation-preview", preview, "EyeIcon", window)
                .debug_selector(|| "automation-preview".into())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.preview = !this.preview;
                    cx.notify();
                }))
                .into_any_element(),
            button(
                "automation-draft",
                tr("Save draft"),
                "FloppyDiskIcon",
                window,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                let done = tr("Automation draft saved");
                this.set([(DRAFT, this.starter.id().into())], Some(done), cx);
            }))
            .into_any_element(),
            switch.into_any_element(),
        ]
    }

    fn render_format(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let page = cx.weak_entity();
        let change = move |options, cx: &mut gpui::App| {
            let _ = page.update(cx, |page: &mut Self, cx| {
                page.options = options;
                cx.notify();
            });
        };
        let changed = self.options != read(&self.stored);
        let can_save = changed && exports_something(&self.options);
        div()
            .mt_4()
            .child(kit::heading(tr("Format")))
            .child(kit::export_options(
                "mirror",
                &self.options,
                self.filename.clone(),
                false,
                Rc::new(change),
                window,
            ))
            .child(
                div().mt_3().flex().child(
                    text_button("mirror-save", tr("Save format"), window)
                        .when(!can_save, |view| view.opacity(0.5).cursor_default())
                        .when(can_save, |view| {
                            view.on_click(cx.listener(|this, _, _, cx| {
                                let options = serde_json::to_string(&this.options)
                                    .expect("the options are text and flags");
                                this.set([(OPTIONS, options.into())], Some(tr("Format saved")), cx);
                            }))
                        }),
                ),
            )
    }
}

impl Render for StarterPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let starter = self.starter;
        let settings = preferences(cx).read(cx).settings();
        let enabled = settings.is_on(starter.enabled());
        let directory = settings.text(starter.directory()).trim().to_owned();
        let last_run = serde_json::from_str(&settings.text(starter.last_run())).ok();
        let title = div()
            .child(icon("ZapIcon", px(17.), colors.icon_base))
            .child(div().min_w_0().truncate().child(starter.title()))
            .child(kit::state_badge(enabled, window));
        let steps = starter
            .steps()
            .into_iter()
            .enumerate()
            .flat_map(|(at, (title, detail))| {
                let kind = if at == 0 { tr("Trigger") } else { tr("Action") };
                let title = div().child(title).child(kit::badge(kind, window));
                let detail = kit::quiet(detail, window).mt_1().into_any_element();
                let number = (at + 1).to_string().into();
                let card = kit::step_card(number, at == 0, title, vec![detail], window);
                (at > 0)
                    .then(|| kit::then(window))
                    .into_iter()
                    .chain([card])
                    .collect::<Vec<_>>()
            });
        let section = div()
            .px_5()
            .py_4()
            .border_t_1()
            .border_color(colors.border_muted);
        let actions = self.render_actions(enabled, !directory.is_empty(), window, cx);
        let card = kit::card(window)
            .child(kit::card_header(
                title,
                tr("Steps run from top to bottom."),
                actions,
                window,
            ))
            .child(div().p_5().flex().flex_col().gap_2().children(steps))
            .child(
                section
                    .child(kit::directory_row(
                        "starter-directory".into(),
                        &directory,
                        cx.listener(move |_, _, _, cx| {
                            kit::choose_directory(cx, move |this, folder, cx| {
                                this.set([(starter.directory(), folder.into())], None, cx);
                            });
                        }),
                        window,
                    ))
                    .when(starter == Starter::Mirror, |view| {
                        view.child(self.render_format(window, cx))
                    })
                    .children(last_run.map(|run| kit::last_run(&run, window))),
            )
            .when(self.preview, |view| {
                view.child(
                    div()
                        .px_5()
                        .py_4()
                        .border_t_1()
                        .border_color(colors.border_muted)
                        .bg(colors.muted.opacity(0.35))
                        .flex()
                        .items_start()
                        .gap_3()
                        .child(
                            div()
                                .mt(px(2.))
                                .child(icon("EyeIcon", px(15.), colors.text_muted)),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .debug_selector(|| "automation-output".into())
                                .child(kit::heading(tr("Expected output")))
                                .child(kit::quiet(starter.preview(), window).mt_1()),
                        ),
                )
            });
        kit::page(
            kit::mark(16., window),
            starter.title(),
            kit::more_button(window).relative().on_click(cx.listener(
                |_, event: &gpui::ClickEvent, _, cx| {
                    cx.emit(RemoveAsked(event.position()));
                },
            )),
            vec![
                kit::quiet(starter.description(), window)
                    .text_size(px(14.))
                    .line_height(px(22.))
                    .into_any_element(),
                card.into_any_element(),
            ],
        )
    }
}
