//! What a backup would bring back, and bringing it back.

use std::path::PathBuf;

use anlg_backup::{Counts, Error, Restored};
use gpui::{
    AnyElement, App, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, Render,
    SharedString, Subscription, Window, div, prelude::*, px,
};

use super::pages::storage::{left_out, progress};
use crate::{
    backup::{Preview, backups, problem},
    i18n::{day, plural, size_text, time_text, tr},
    preferences::preferences,
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, floating, primary_button, text_button},
        theme::{MEDIUM, theme},
    },
    views::overlays::Overlays,
};

enum Step {
    Reading,
    Ready(Box<Preview>),
    Restoring(Box<Preview>),
    Done(Restored),
    Failed(SharedString),
}

pub struct RestoreDialog {
    file: PathBuf,
    step: Step,
    /// Why bringing it back didn't work.
    error: Option<SharedString>,
    focus: FocusHandle,
    overlays: Entity<Overlays>,
    _backups: Subscription,
}

impl EventEmitter<DismissEvent> for RestoreDialog {}

impl Focusable for RestoreDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl RestoreDialog {
    pub fn new(file: PathBuf, overlays: Entity<Overlays>, cx: &mut Context<Self>) -> Self {
        let backups = backups(cx);
        let preview = backups.update(cx, |it, cx| it.preview(file.clone(), cx));
        cx.spawn(async move |this, cx| {
            let preview = preview.await;
            let _ = this.update(cx, |this, cx| {
                this.step = match preview {
                    Ok(preview) => Step::Ready(Box::new(preview)),
                    Err(error) => Step::Failed(problem(&error)),
                };
                cx.notify();
            });
        })
        .detach();
        Self {
            file,
            step: Step::Reading,
            error: None,
            focus: cx.focus_handle(),
            overlays,
            _backups: cx.observe(&backups, |_, _, cx| cx.notify()),
        }
    }

    fn restore(&mut self, cx: &mut Context<Self>) {
        let Step::Ready(preview) = std::mem::replace(&mut self.step, Step::Reading) else {
            return;
        };
        self.step = Step::Restoring(preview);
        self.error = None;
        let file = self.file.clone();
        let restored = backups(cx).update(cx, |it, cx| it.restore(file, cx));
        let overlays = self.overlays.clone();
        cx.spawn(async move |this, cx| {
            let restored = restored.await;
            let still_open = this.update(cx, |this, cx| {
                this.finished(&restored);
                cx.notify();
            });
            // It goes on without its dialog.
            if still_open.is_err() {
                let (text, failed) = match &restored {
                    Ok(restored) => (outcome_title(restored), false),
                    Err(error) => (problem(error), true),
                };
                cx.update(|cx| {
                    overlays.update(cx, |it, cx| it.show_notice(text, failed, None, cx));
                });
            }
        })
        .detach();
        cx.notify();
    }

    fn finished(&mut self, restored: &Result<Restored, Error>) {
        match restored {
            Ok(restored) => self.step = Step::Done(restored.clone()),
            Err(error) => {
                self.error = Some(problem(error));
                if let Step::Restoring(preview) = std::mem::replace(&mut self.step, Step::Reading) {
                    self.step = Step::Ready(preview);
                }
            }
        }
    }

    fn header(&self) -> (SharedString, SharedString) {
        let Step::Done(restored) = &self.step else {
            return (
                tr("Restore from a backup"),
                tr("Adds what is missing here. Nothing you have is changed or deleted."),
            );
        };
        let text = if restored.cancelled {
            tr("What was added stays. Restore the same file again to add the rest.")
        } else if restored.added.is_empty() {
            tr("Nothing was missing.")
        } else {
            tr("This was added:")
        };
        (outcome_title(restored), text)
    }

    fn preview(&self, preview: &Preview, window: &Window, cx: &App) -> AnyElement {
        let made = chrono::DateTime::parse_from_rfc3339(&preview.manifest.created_at)
            .map(|made| made.with_timezone(&chrono::Local).naive_local())
            .map(|made| format!("{} {}", day(made.date(), false), time_text(made.time())))
            .unwrap_or_default();
        let about = format!(
            "{made} · Librelog {} · {}",
            preview.manifest.app_version,
            size_text(preview.bytes)
        );
        let plan = &preview.plan;
        let mut adds = Vec::new();
        if plan.to_add.is_empty() {
            adds.push(muted(
                tr("Everything in this backup is already here."),
                window,
            ));
        } else {
            adds.push(counts(&plan.to_add, window));
            if !plan.titles.is_empty() {
                let titles: Vec<_> = plan
                    .titles
                    .iter()
                    .map(|title| match title.trim() {
                        "" => tr("Untitled").to_string(),
                        title => title.to_owned(),
                    })
                    .collect();
                adds.push(
                    small(window)
                        .line_clamp(3)
                        .child(titles.join(" · "))
                        .into_any_element(),
                );
            }
        }
        adds.extend(deleted_here(plan.deleted_here, window));
        let keeps = preferences(cx).read(cx).settings().text("audio_retention") == "forever";
        if plan.to_add.recordings > 0 && !keeps {
            adds.push(muted(tr("Your settings delete old audio, so recordings past that age are deleted again after restoring. To keep them, set Audio file retention to Forever first."), window));
        }
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                section(tr("In this backup"))
                    .child(muted(about.into(), window))
                    .child(counts(&preview.manifest.counts, window))
                    .children(
                        left_out(&tr("Not in the backup:"), &preview.manifest.left_out)
                            .map(|text| muted(text, window)),
                    ),
            )
            .child(section(tr("Will be added")).children(adds))
            .into_any_element()
    }

    fn done(&self, restored: &Restored, window: &Window) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(counts(&restored.added, window))
            .children(deleted_here(restored.deleted_here, window))
            .children(failures(restored, window))
            .into_any_element()
    }
}

pub fn failures(restored: &Restored, window: &Window) -> Option<AnyElement> {
    let colors = theme(window);
    if restored.failures.is_empty() {
        return None;
    }
    let title = plural(
        tr(
            "{0, plural, one {# item could not be restored:} other {# items could not be restored:}}",
        ),
        restored.failures.len(),
    );
    let lines = restored
        .failures
        .iter()
        .map(|it| format!("{}: {}", it.what, it.reason));
    Some(
        div()
            .flex()
            .flex_col()
            .gap_1()
            .text_size(TEXT_XS)
            .child(
                div()
                    .id("restore-failures")
                    .a11y_status(title.clone(), true)
                    .text_color(colors.danger)
                    .child(title),
            )
            .children(lines.map(|line| div().text_color(colors.text_muted).child(line)))
            .into_any_element(),
    )
}

fn outcome_title(restored: &Restored) -> SharedString {
    if restored.cancelled {
        tr("Restore stopped")
    } else {
        tr("Restore finished")
    }
}

fn small(window: &Window) -> gpui::Div {
    div()
        .text_size(TEXT_XS)
        .line_height(px(16.))
        .text_color(theme(window).text_muted)
}

fn muted(text: SharedString, window: &Window) -> AnyElement {
    small(window).child(text).into_any_element()
}

fn section(title: SharedString) -> gpui::Div {
    div().flex().flex_col().gap_2().child(
        div()
            .text_size(TEXT_XS)
            .line_height(px(16.))
            .font_weight(MEDIUM)
            .child(title),
    )
}

pub fn deleted_here(count: u32, window: &Window) -> Option<AnyElement> {
    (count > 0).then(|| {
        muted(
            plural(
                tr("{count, plural, one {# note you deleted here stays deleted. If it is in the Trash, you can restore it from there.} other {# notes you deleted here stay deleted. Those in the Trash can be restored from there.}}"),
                count as usize,
            ),
            window,
        )
    })
}

/// What a backup holds, or what bringing it back adds.
pub fn counts(counts: &Counts, window: &Window) -> AnyElement {
    let colors = theme(window);
    let rows = [
        (tr("Notes"), counts.notes),
        (tr("Transcripts"), counts.transcripts),
        (tr("Recordings"), counts.recordings),
        (tr("Attachments"), counts.attachments),
        (tr("Folders"), counts.folders),
        (tr("Contacts"), counts.contacts),
        (tr("Tasks"), counts.tasks),
        (tr("Templates"), counts.templates),
        (tr("Note types"), counts.note_types),
        (tr("Chats"), counts.chats),
        (tr("Daily notes"), counts.daily_notes),
        (tr("Dictations"), counts.dictations),
        (tr("Screen captures"), counts.captures),
        (tr("Annotations"), counts.annotations),
        (tr("Settings"), counts.settings),
    ];
    let rows = rows.into_iter().filter(|(_, count)| *count > 0);
    let rows = rows.map(|(name, count)| {
        div()
            .w(px(188.))
            .flex()
            .justify_between()
            .gap_2()
            .child(div().text_color(colors.text_muted).child(name))
            .child(count.to_string())
    });
    div()
        .flex()
        .flex_wrap()
        .gap_x_6()
        .gap_y_1()
        .text_size(TEXT_XS)
        .line_height(px(16.))
        .children(rows)
        .into_any_element()
}

impl Render for RestoreDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let (title, text) = self.header();
        let body = match &self.step {
            Step::Reading => Some(muted(tr("Reading the backup…"), window)),
            Step::Ready(preview) | Step::Restoring(preview) => {
                Some(self.preview(preview, window, cx))
            }
            Step::Done(restored) => Some(self.done(restored, window)),
            Step::Failed(_) => None,
        };
        let error = match &self.step {
            Step::Failed(why) => Some(why.clone()),
            _ => self.error.clone(),
        };
        let can_restore =
            matches!(&self.step, Step::Ready(preview) if !preview.plan.to_add.is_empty());
        let busy = matches!(self.step, Step::Restoring(_));
        let working = busy
            .then(|| {
                let backups = backups(cx);
                let running = backups.read(cx).running.as_ref()?;
                Some(progress(tr("Restoring…"), running, &backups, window))
            })
            .flatten();
        let close = if can_restore {
            tr("Cancel")
        } else {
            tr("Close")
        };
        floating(window)
            .debug_selector(|| "restore".into())
            .id("restore")
            .a11y_dialog(title.clone())
            .track_focus(&self.focus)
            .w(px(440.))
            .p_4()
            .flex()
            .flex_col()
            .gap_4()
            .text_size(TEXT)
            .line_height(px(18.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(title))
                    .child(div().text_color(colors.text_muted).child(text)),
            )
            .children(body.map(|body| {
                div()
                    .id("restore-body")
                    .max_h(window.viewport_size().height * 0.5)
                    .overflow_y_scroll()
                    .child(body)
            }))
            .children(working)
            .children(error.map(|error| {
                div()
                    .id("restore-error")
                    .a11y_status(error.clone(), true)
                    .text_size(TEXT_XS)
                    .text_color(colors.danger)
                    .child(error)
            }))
            .when(!busy, |view| {
                view.child(
                    div()
                        .flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            text_button("restore-close", close, window)
                                .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                        )
                        .when(can_restore, |view| {
                            view.child(
                                primary_button("restore-now", tr("Restore"), window)
                                    .debug_selector(|| "restore-now".into())
                                    .on_click(cx.listener(|this, _, _, cx| this.restore(cx))),
                            )
                        }),
                )
            })
    }
}
