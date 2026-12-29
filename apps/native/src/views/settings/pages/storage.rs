//! Where the data is, how much room it takes, and the ways to take it out.

use std::path::{Path, PathBuf};

use anlg_backup::LeftOut;
use gpui::{
    AnyElement, App, Context, Entity, PathPromptOptions, SharedString, Task, Window, div,
    prelude::*, px, relative,
};

use super::super::{
    Page, SettingsView, form::Form, open_settings, pages::captures::shortened,
    restore::RestoreDialog,
};
use crate::{
    backup::{Backups, EXTENSION, Outcome, Running, Work, backups},
    i18n::{fill, plural, size_text, tr},
    retention,
    store::{self, Sheet, Store},
    ui::{
        a11y::Accessible,
        components::{TEXT_XS, checkbox, danger_button, text_button},
        theme::theme,
    },
    views,
};

const AGES: [usize; 4] = [30, 90, 180, 365];

/// What takes room, in bytes.
#[derive(Clone, Debug, Default, PartialEq)]
struct Usage {
    recordings: u64,
    speech_models: u64,
    text_models: u64,
    database: u64,
}

pub struct Kept {
    usage: Option<Usage>,
    looked: bool,
    days: usize,
    asking: bool,
    /// How many recordings the last cleaning deleted.
    cleaned: Option<Result<u32, ()>>,
    work: Task<()>,
    without_audio: bool,
    without_captures: bool,
    saved: Option<Result<usize, ()>>,
    watched: bool,
}

impl Default for Kept {
    fn default() -> Self {
        Self {
            usage: None,
            looked: false,
            days: 90,
            asking: false,
            cleaned: None,
            work: Task::ready(()),
            without_audio: false,
            without_captures: false,
            saved: None,
            watched: false,
        }
    }
}

pub fn rows(form: &mut Form) -> Vec<AnyElement> {
    let mut rows = vec![folder(form), backup(form)];
    rows.extend(bring(form));
    rows.extend([spreadsheets(form), disk_usage(form)]);
    rows
}

fn folder(form: &mut Form) -> AnyElement {
    let path = form.cx.global::<Store>().profile().to_owned();
    let shown = shortened(&path.display().to_string(), dirs::home_dir().as_deref());
    let button = text_button("open-data", tr("Open folder"), form.window)
        .on_click(move |_, _, cx| cx.open_with_system(&path));
    form.named_row("data-location", tr("Data location"), Some(shown), button)
}

fn backup(form: &mut Form) -> AnyElement {
    let backups = backups(form.cx);
    if !form.view.kept.storage.watched {
        form.view.kept.storage.watched = true;
        form.cx.observe(&backups, |_, _, cx| cx.notify()).detach();
    }
    let row = form.row(
        "backup",
        Some(tr("Save your notes, transcripts, recordings and settings to one file. API keys and passwords are never in it. The file is not encrypted, so keep it somewhere only you can open.")),
        div(),
    );
    let running = backups.read(form.cx).running.as_ref();
    let controls = match running {
        Some(running) if running.work == Work::Saving => {
            let label = if running.finishing {
                tr("Finishing…")
            } else {
                tr("Backing up…")
            };
            progress(label, running, &backups, form.window)
        }
        _ => choices(form),
    };
    let outcome = backups.read(form.cx).outcome.clone();
    let outcome = outcome.map(|outcome| said(outcome, form));
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(row)
        .child(controls)
        .children(outcome)
        .into_any_element()
}

/// The library of the app that this one is a preview of.
fn bring(form: &mut Form) -> Option<AnyElement> {
    let offer = views::bring::offer(form.window, form.cx)?;
    let row = form.row(
        "bring-library",
        Some(tr("Adds a copy of the notes, recordings, captures, dictations and settings of the Librelog on this computer. The original is only read, and nothing you have here is changed or deleted.")),
        div(),
    );
    Some(
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(row)
            .child(offer)
            .into_any_element(),
    )
}

/// How far a backup is, with the way to stop it.
pub fn progress(
    label: SharedString,
    running: &Running,
    backups: &Entity<Backups>,
    window: &Window,
) -> AnyElement {
    let colors = theme(window);
    let backups = backups.clone();
    let stopping = running.stopping;
    let stop = if stopping {
        tr("Stopping…")
    } else {
        tr("Stop")
    };
    div()
        .flex()
        .items_center()
        .gap_3()
        .child(
            div()
                .min_w_0()
                .flex_1()
                .child(
                    div()
                        .mb_1()
                        .text_size(TEXT_XS)
                        .text_color(colors.text_muted)
                        .child(label),
                )
                .child(
                    div()
                        .h(px(4.))
                        .rounded_full()
                        .overflow_hidden()
                        .bg(colors.surface_raised_base)
                        .child(
                            div()
                                .h_full()
                                .w(relative(running.done))
                                .bg(colors.text_base),
                        ),
                ),
        )
        .child(
            text_button("stop-backup", stop, window)
                .when(stopping, |view| view.opacity(0.5))
                .when(!stopping, |view| {
                    view.on_click(move |_, _, cx| backups.update(cx, |it, cx| it.stop(cx)))
                }),
        )
        .into_any_element()
}

fn choices(form: &mut Form) -> AnyElement {
    let kept = &form.view.kept.storage;
    let (audio, captures) = (!kept.without_audio, !kept.without_captures);
    let audio_box = check(form, "backup-audio", tr("Include audio"), audio, |kept| {
        kept.without_audio = !kept.without_audio;
    });
    let captures_box = check(
        form,
        "backup-captures",
        tr("Include screen captures and annotations"),
        captures,
        |kept| kept.without_captures = !kept.without_captures,
    );
    let busy = backups(form.cx).read(form.cx).running.is_some();
    let save = text_button("back-up", tr("Back up…"), form.window)
        .when(busy, |view| view.opacity(0.5))
        .when(!busy, |view| {
            view.on_click(move |_, _, cx| back_up(audio, captures, cx))
        });
    let restore = text_button("restore-backup", tr("Restore from a backup…"), form.window)
        .when(busy, |view| view.opacity(0.5))
        .when(!busy, |view| {
            view.on_click(form.cx.listener(|this, _, window, cx| {
                this.choose_backup(window, cx);
            }))
        });
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_x_4()
                .gap_y_1()
                .child(audio_box)
                .child(captures_box),
        )
        .child(div().flex().flex_wrap().gap_2().child(save).child(restore))
        .into_any_element()
}

fn check(
    form: &mut Form,
    id: &'static str,
    label: SharedString,
    on: bool,
    change: fn(&mut Kept),
) -> AnyElement {
    div()
        .id(SharedString::from(format!("label-{id}")))
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(TEXT_XS)
        .cursor_pointer()
        .child(checkbox(id, label.clone(), on, form.window))
        .child(label)
        .on_click(form.cx.listener(move |this, _, _, cx| {
            change(&mut this.kept.storage);
            cx.notify();
        }))
        .into_any_element()
}

fn documents() -> PathBuf {
    dirs::document_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_default()
}

fn back_up(recordings: bool, captures: bool, cx: &mut App) {
    let day = chrono::Local::now().format("%Y-%m-%d");
    let name = format!("librelog-{day}.{EXTENSION}");
    let chosen = cx.prompt_for_new_path(&documents(), Some(&name));
    cx.spawn(async move |cx| {
        if let Ok(Ok(Some(path))) = chosen.await {
            cx.update(|cx| {
                backups(cx).update(cx, |it, cx| it.save(path, recordings, captures, cx));
            });
        }
    })
    .detach();
}

/// What a backup says it does not hold.
pub fn left_out(title: &str, left_out: &[LeftOut]) -> Option<SharedString> {
    if left_out.is_empty() {
        return None;
    }
    let names: Vec<_> = left_out
        .iter()
        .map(|it| {
            let message = match it.what.as_str() {
                "sensitiveNotes" => tr("Sensitive meetings: {count}"),
                "trashedNotes" => tr("Notes in the Trash: {count}"),
                "capturesElsewhere" => tr("Captures saved in your own folders: {count}"),
                "unreadableFiles" => tr("Files that could not be read: {count}"),
                other => format!("{other}: {{count}}").into(),
            };
            fill(message, "count", &it.count.to_string()).to_string()
        })
        .collect();
    Some(format!("{title} {}", names.join(" · ")).into())
}

fn said(outcome: Outcome, form: &Form) -> AnyElement {
    let colors = theme(form.window);
    let (text, more, failed) = match outcome {
        Outcome::Saved {
            notes,
            bytes,
            left_out: out,
        } => {
            let saved = plural(
                tr("{0, plural, one {Backup saved with # note} other {Backup saved with # notes}}"),
                notes as usize,
            );
            let text = format!("{saved} ({})", size_text(bytes));
            (
                text.into(),
                left_out(&tr("Not in the backup:"), &out),
                false,
            )
        }
        Outcome::Stopped => (tr("Stopped. No backup was saved."), None, false),
        Outcome::Failed(why) => (why, None, true),
    };
    div()
        .id("backup-outcome")
        .a11y_status(text.clone(), failed)
        .flex()
        .flex_col()
        .gap_1()
        .text_size(TEXT_XS)
        .line_height(px(16.))
        .text_color(if failed {
            colors.danger
        } else {
            colors.text_muted
        })
        .child(text)
        .children(more)
        .into_any_element()
}

fn status(id: &'static str, text: SharedString, failed: bool, window: &Window) -> AnyElement {
    let colors = theme(window);
    div()
        .id(id)
        .a11y_status(text.clone(), failed)
        .text_size(TEXT_XS)
        .line_height(px(16.))
        .text_color(if failed {
            colors.danger
        } else {
            colors.text_muted
        })
        .child(text)
        .into_any_element()
}

fn spreadsheets(form: &mut Form) -> AnyElement {
    let row = form.row(
        "csv-export",
        Some(tr("Save every meeting, task or dictation as a CSV file for Excel, Numbers or Google Sheets.")),
        div(),
    );
    let sheets = [
        (Sheet::Meetings, tr("Meetings")),
        (Sheet::Tasks, tr("Tasks")),
        (Sheet::Dictations, tr("Dictations")),
    ];
    let buttons: Vec<_> = sheets
        .into_iter()
        .map(|(sheet, name)| {
            let id = SharedString::from(format!("export-{}", sheet.name()));
            text_button(id, name, form.window).on_click(
                form.cx
                    .listener(move |this, _, _, cx| this.export(sheet, cx)),
            )
        })
        .collect();
    let said = form.view.kept.storage.saved.map(|saved| match saved {
        Ok(count) => {
            let text = fill(tr("Saved {0} rows."), "0", &count.to_string());
            status("export-outcome", text, false, form.window)
        }
        Err(()) => {
            let text = tr("Could not save the spreadsheet.");
            status("export-outcome", text, true, form.window)
        }
    });
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(row)
        .child(div().flex().flex_wrap().gap_2().children(buttons))
        .children(said)
        .into_any_element()
}

fn disk_usage(form: &mut Form) -> AnyElement {
    if !form.view.kept.storage.looked {
        form.view.measure(form.cx);
    }
    let refresh = text_button("refresh-usage", tr("Refresh"), form.window)
        .on_click(form.cx.listener(|this, _, _, cx| this.measure(cx)));
    let row = form.named_row("disk-usage", tr("Space used"), None, refresh);
    let usage = form.view.kept.storage.usage.clone();
    let size = |of: fn(&Usage) -> u64| {
        usage.as_ref().map_or_else(
            || "…".into(),
            |usage| SharedString::from(size_text(of(usage))),
        )
    };
    let lines = [
        (tr("Recordings"), size(|it| it.recordings), None),
        (
            tr("Speech models"),
            size(|it| it.speech_models),
            Some(Page::Transcription),
        ),
        (
            tr("AI models"),
            size(|it| it.text_models),
            Some(Page::Intelligence),
        ),
        (tr("Notes database"), size(|it| it.database), None),
    ];
    let colors = theme(form.window);
    let lines = lines.map(|(name, size, page)| {
        let manage = page.map(|page| {
            div()
                .id(SharedString::from(format!("manage-{page:?}")))
                .a11y_button(tr("Manage"))
                .cursor_pointer()
                .hover(|view| view.underline())
                .child(tr("Manage"))
                .on_click(move |_, _, cx| open_settings(page, None, cx))
        });
        div()
            .flex()
            .gap_3()
            .child(div().flex_1().min_w_0().child(name))
            .child(div().text_color(colors.text_muted).child(size))
            .child(div().w(px(72.)).flex().justify_end().children(manage))
    });
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(row)
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .text_size(TEXT_XS)
                .line_height(px(16.))
                .children(lines),
        )
        .child(cleaning(form))
        .into_any_element()
}

fn cleaning(form: &mut Form) -> AnyElement {
    let kept = &form.view.kept.storage;
    let (days, asking, cleaned) = (kept.days, kept.asking, kept.cleaned);
    let name = |days: usize| plural(tr("{option, plural, one {# day} other {# days}}"), days);
    let this = form.cx.weak_entity();
    let label = tr("Delete recordings older than");
    let select = form.select(
        "clean-older-than",
        label.clone(),
        &days.to_string(),
        AGES.map(|days| (days.to_string(), name(days))).to_vec(),
        move |days, cx| {
            let Ok(days) = days.parse() else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.kept.storage.days = days;
                this.kept.storage.asking = false;
                cx.notify();
            });
        },
    );
    let buttons = if asking {
        vec![
            danger_button("clean-now", tr("Delete recordings"), form.window)
                .on_click(form.cx.listener(|this, _, _, cx| this.clean(cx))),
            text_button("clean-cancel", tr("Cancel"), form.window).on_click(form.cx.listener(
                |this, _, _, cx| {
                    this.kept.storage.asking = false;
                    cx.notify();
                },
            )),
        ]
    } else {
        vec![
            text_button("clean", tr("Delete…"), form.window).on_click(form.cx.listener(
                |this, _, _, cx| {
                    this.kept.storage.asking = true;
                    this.kept.storage.cleaned = None;
                    cx.notify();
                },
            )),
        ]
    };
    let note = form.note(if asking {
        tr("The notes and their transcripts stay; you can no longer play, re-transcribe or export those recordings.")
    } else {
        tr("Only recordings whose transcript is saved are deleted.")
    });
    let said = cleaned.map(|cleaned| match cleaned {
        Ok(count) => {
            let text = tr(
                "{0, plural, =0 {No recordings to delete.} one {Deleted # recording.} other {Deleted # recordings.}}",
            );
            let text = plural(text, count as usize);
            status("cleaned", text, false, form.window)
        }
        Err(()) => {
            let text = tr("Could not read or free the space used");
            status("cleaned", text, true, form.window)
        }
    });
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .text_size(TEXT_XS)
                .child(label)
                .child(div().w(px(120.)).child(select))
                .children(buttons),
        )
        .child(note)
        .children(said)
        .into_any_element()
}

impl SettingsView {
    fn measure(&mut self, cx: &mut Context<Self>) {
        self.kept.storage.looked = true;
        let profile = cx.global::<Store>().profile().to_owned();
        let work = cx.global::<Store>().spawn(move |db| async move {
            let database = anlg_audio_retention::database_file(db.pool()).await?;
            tokio::task::spawn_blocking(move || {
                let models = |kind| profile.join("models").join(kind).display().to_string();
                let folders = [models("stt"), models("llm")];
                let sessions: &Path = &profile.join("sessions");
                let used = anlg_audio_retention::measure(sessions, &database, &folders);
                anyhow::Ok(Usage {
                    recordings: used.audio_bytes,
                    speech_models: used.folder_bytes[0],
                    text_models: used.folder_bytes[1],
                    database: used.database_bytes,
                })
            })
            .await?
        });
        cx.spawn(async move |this, cx| {
            let usage = work.await;
            let _ = this.update(cx, |this, cx| {
                match usage {
                    Ok(Ok(usage)) => this.kept.storage.usage = Some(usage),
                    failed => tracing::error!(?failed, "could not read the space used"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn clean(&mut self, cx: &mut Context<Self>) {
        self.kept.storage.asking = false;
        let work = retention::delete_older_than(self.kept.storage.days as u32, cx);
        self.kept.storage.work = cx.spawn(async move |this, cx| {
            let cleaned = work.await;
            let _ = this.update(cx, |this, cx| {
                this.kept.storage.cleaned = Some(match cleaned {
                    Ok(Ok(count)) => Ok(count),
                    failed => {
                        tracing::error!(?failed, "could not delete the old recordings");
                        Err(())
                    }
                });
                this.measure(cx);
                cx.notify();
            });
        });
        cx.notify();
    }

    fn export(&mut self, sheet: Sheet, cx: &mut Context<Self>) {
        let name = format!("librelog-{}.csv", sheet.name());
        let chosen = cx.prompt_for_new_path(&documents(), Some(&name));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = chosen.await else {
                return;
            };
            let work = cx.update(|cx| {
                cx.global::<Store>().spawn(move |db| async move {
                    let (text, count) = store::spreadsheet(&db, sheet).await?;
                    tokio::fs::write(path, text).await?;
                    anyhow::Ok(count)
                })
            });
            let saved = match work.await {
                Ok(Ok(count)) => Ok(count),
                failed => {
                    tracing::error!(?failed, "could not save a spreadsheet");
                    Err(())
                }
            };
            let _ = this.update(cx, |this, cx| {
                this.kept.storage.saved = Some(saved);
                cx.notify();
            });
        })
        .detach();
    }

    fn choose_backup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Any file: one renamed or sent through a chat can lose its extension.
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.open_backup(path, window, cx);
            });
        })
        .detach();
    }

    /// Shows what a backup would bring back, before it does.
    pub fn open_backup(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let overlays = self.overlays.clone();
        let dialog = cx.new(|cx| RestoreDialog::new(path, overlays.clone(), cx));
        overlays.update(cx, |it, cx| it.open_dialog(dialog, window, cx));
    }
}
