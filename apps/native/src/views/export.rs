use std::{path::PathBuf, rc::Rc};

use gpui::{
    App, Context, DismissEvent, EventEmitter, FocusHandle, Focusable, Render, SharedString, Task,
    Window, div, prelude::*, px,
};

use crate::{
    i18n::tr,
    preferences::preferences,
    store::{self, Export, FileKind, Store, Transcript},
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, checkbox, floating, primary_button, raise},
        theme::{MEDIUM, radius, theme},
    },
};

/// Asks which file a note becomes and what goes in it.
pub struct ExportDialog {
    note: String,
    /// The page that is exported as the summary, the one on screen.
    summary: Option<String>,
    transcript: Rc<Transcript>,
    kind: FileKind,
    with_memo: bool,
    with_summary: bool,
    with_transcript: bool,
    speakers: bool,
    work: Option<Task<()>>,
    failed: bool,
    focus: FocusHandle,
}

impl EventEmitter<DismissEvent> for ExportDialog {}

impl Focusable for ExportDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Where the files go: the folder of the settings, or the downloads.
pub fn folder(cx: &App) -> PathBuf {
    match preferences(cx).read(cx).settings().text("export_directory") {
        own if own.is_empty() => dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_default(),
        own => own.into(),
    }
}

impl ExportDialog {
    pub fn new(
        note: String,
        summary: Option<String>,
        transcript: Rc<Transcript>,
        cx: &mut Context<Self>,
    ) -> Self {
        let settings = preferences(cx).read(cx).settings();
        let kind = settings.text("export_format");
        Self {
            note,
            summary,
            transcript,
            kind: FileKind::ALL
                .into_iter()
                .find(|one| one.extension() == kind)
                .unwrap_or(FileKind::Pdf),
            with_memo: settings.is_on("export_include_memo"),
            with_summary: settings.is_on("export_include_summary"),
            with_transcript: settings.is_on("export_include_transcript"),
            speakers: true,
            work: None,
            failed: false,
            focus: cx.focus_handle(),
        }
    }

    fn has_something(&self) -> bool {
        if self.kind.is_subtitles() {
            !self.transcript.turns.is_empty()
        } else {
            self.with_memo || self.with_summary || self.with_transcript
        }
    }

    fn export(&mut self, cx: &mut Context<Self>) {
        if self.work.is_some() || !self.has_something() {
            return;
        }
        self.failed = false;
        let export = Export {
            kind: self.kind,
            memo: self.with_memo,
            summary: self.summary.clone().filter(|_| self.with_summary),
            transcript: self.with_transcript,
            speakers: self.speakers,
        };
        let kept = [
            ("export_format".to_owned(), self.kind.extension().into()),
            ("export_include_memo".to_owned(), self.with_memo.into()),
            (
                "export_include_summary".to_owned(),
                self.with_summary.into(),
            ),
            (
                "export_include_transcript".to_owned(),
                self.with_transcript.into(),
            ),
        ];
        let (note, transcript) = (self.note.clone(), (*self.transcript).clone());
        let folder = folder(cx);
        let work = cx.global::<Store>().spawn(move |db| async move {
            let path = store::export_note(&db, &note, &transcript, export, &folder).await?;
            store::set_settings(&db, kept).await?;
            anyhow::Ok(path)
        });
        self.work = Some(cx.spawn(async move |this, cx| {
            let outcome = work.await;
            let _ = this.update(cx, |this, cx| {
                this.work = None;
                match outcome {
                    Ok(Ok(path)) => {
                        cx.reveal_path(&path);
                        cx.emit(DismissEvent);
                    }
                    Ok(Err(error)) => {
                        tracing::error!(%error, "could not export a note");
                        this.failed = true;
                    }
                    Err(_) => this.failed = true,
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn option(
        &self,
        id: &'static str,
        label: SharedString,
        on: bool,
        change: fn(&mut Self),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        div()
            .id((id, 0_usize))
            .flex()
            .items_center()
            .gap(px(6.))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                change(this);
                cx.notify();
            }))
            .child(checkbox(id, label.clone(), on, window))
            .child(label)
    }

    fn render_kinds(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = theme(window);
        let kinds = FileKind::ALL.map(|kind| {
            let on = self.kind == kind;
            let dot = raise(div(), window)
                .size(px(14.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(radius::FULL)
                .bg(colors.bg_button_neutral)
                .when(on, |view| {
                    view.child(
                        div()
                            .size(px(8.))
                            .rounded(radius::FULL)
                            .bg(colors.bg_contrast),
                    )
                });
            div()
                .id(kind.extension())
                .debug_selector(move || format!("export-{}", kind.extension()))
                .map(crate::ui::focus::stop)
                .role(gpui::Role::RadioButton)
                .aria_label(kind.label())
                .aria_selected(on)
                .flex()
                .items_center()
                .gap(px(6.))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.kind = kind;
                    cx.notify();
                }))
                .child(dot)
                .child(kind.label())
        });
        div()
            .flex()
            .flex_wrap()
            .justify_center()
            .gap_x_4()
            .gap_y_2()
            .children(kinds)
    }
}

impl Render for ExportDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let include = if self.kind.is_subtitles() {
            let nothing = self.transcript.turns.is_empty();
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .child(self.option(
                    "export-speakers",
                    tr("Speaker names"),
                    self.speakers,
                    |this| this.speakers = !this.speakers,
                    window,
                    cx,
                ))
                .when(nothing, |view| {
                    view.child(
                        div()
                            .text_size(TEXT_XS)
                            .text_color(colors.text_muted)
                            .child(tr("This note has no transcript to export.")),
                    )
                })
        } else {
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(div().font_weight(MEDIUM).child(tr("Include")))
                .child(
                    div()
                        .flex()
                        .justify_center()
                        .gap_4()
                        .child(self.option(
                            "export-memo",
                            tr("Memo"),
                            self.with_memo,
                            |this| this.with_memo = !this.with_memo,
                            window,
                            cx,
                        ))
                        .child(self.option(
                            "export-summary",
                            tr("Summary"),
                            self.with_summary,
                            |this| this.with_summary = !this.with_summary,
                            window,
                            cx,
                        ))
                        .child(self.option(
                            "export-transcript",
                            tr("Transcript"),
                            self.with_transcript,
                            |this| this.with_transcript = !this.with_transcript,
                            window,
                            cx,
                        )),
                )
        };
        let busy = self.work.is_some();
        floating(window)
            .id("export")
            .debug_selector(|| "export".into())
            .a11y_dialog(tr("Export"))
            .track_focus(&self.focus)
            .w(px(320.))
            .p_5()
            .flex()
            .flex_col()
            .gap_4()
            .text_size(TEXT)
            .text_center()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(tr("Export")),
                    )
                    .child(
                        div()
                            .text_color(colors.text_muted)
                            .child(tr("Choose a file format and what to include.")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().font_weight(MEDIUM).child(tr("File format")))
                    .child(self.render_kinds(window, cx)),
            )
            .child(include)
            .when(self.failed, |view| {
                let text =
                    tr("Could not export. Check the export location in Settings and try again.");
                view.child(
                    div()
                        .id("export-failed")
                        .a11y_status(text.clone(), true)
                        .text_size(TEXT_XS)
                        .text_color(colors.danger)
                        .child(text),
                )
            })
            .child(
                primary_button(
                    "export-now",
                    if busy {
                        tr("Exporting...")
                    } else {
                        tr("Export")
                    },
                    window,
                )
                .h_9()
                .when(busy || !self.has_something(), |view| view.opacity(0.4))
                .on_click(cx.listener(|this, _, _, cx| this.export(cx))),
            )
    }
}
