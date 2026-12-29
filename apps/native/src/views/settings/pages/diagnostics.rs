//! Checks what recording and transcribing need, each with the way to fix it,
//! and lists what was left unfinished.

use anlg_audio::sound_check::MIC_HEARD_DBFS;
use anlg_global_shortcuts::DesktopShortcutsState;
use gpui::{AnyElement, Context, Entity, SharedString, Task, div, prelude::*, px};

use super::super::{
    Content, Page, SettingsView, computer::ThisComputer, form::Form, open_part, open_settings,
};
use crate::{
    hotkeys::RecordableKeys,
    i18n::{date_text, fill, size_text, time_text, tr},
    library::Live,
    main_window,
    models::models,
    permissions::{Permission, permissions},
    preferences::preferences,
    providers::Kind,
    store::{self, Ask, Stage, Store, Unfinished},
    summarizer::summarizer,
    transcriber::transcriber,
    ui::{
        a11y::Accessible,
        components::{TEXT_XS, icon, text_button},
        theme::{MEDIUM, theme},
    },
    views::{
        onboarding::{Chosen, State, chosen},
        updates,
    },
};

const GB: u64 = 1024 * 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq)]
enum Hearing {
    #[default]
    Never,
    Listening,
    /// The loudest moment, in dBFS.
    Heard(f32),
    Failed(SharedString),
}

/// What the page keeps while it is open.
#[derive(Default)]
pub struct Checked {
    unfinished: Option<Entity<Live<Vec<Unfinished>>>>,
    hearing: Hearing,
    listening: Option<Task<()>>,
    /// Of the disk, read once. The computer may not say.
    free: Option<Option<u64>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Level {
    Good,
    Warning,
    Problem,
    Waiting,
    Info,
}

fn disk_level(free: Option<u64>) -> Level {
    match free {
        None => Level::Info,
        Some(free) if free < 2 * GB => Level::Problem,
        Some(free) if free < 10 * GB => Level::Warning,
        Some(_) => Level::Good,
    }
}

pub fn page(form: &mut Form) -> Content {
    watch(form);
    let mut checks = vec![model(form), microphone(form)];
    checks.extend(capture(form));
    checks.extend([acceleration(form), disk(form), unfinished(form)]);
    let checks = div().flex().flex_col().gap_4().children(checks);
    let list = recovery(form);
    let mut recover = vec![list];
    recover.extend(updates::go_back(form));
    let body = vec![
        form.section(
            tr("Checks"),
            Some(tr("Checks what recording and transcription need. Each problem links to the setting that fixes it.")),
            vec![checks.into_any_element()],
        ),
        form.section(
            tr("Recovery"),
            Some(tr("Transcriptions and summaries that failed or stopped making progress. Try them again, or dismiss the ones you don't need.")),
            recover,
        ),
    ];
    Content::new(tr("Diagnostics and recovery"), body)
}

fn watch(form: &mut Form) {
    if form.view.kept.diagnostics.unfinished.is_some() {
        return;
    }
    let live = Live::new(
        &[
            "local_recording_import_jobs",
            "session_attachments",
            "app_settings",
            "sessions",
        ],
        |db| Box::pin(async move { store::unfinished(&db).await }),
        form.cx,
    );
    form.cx.observe(&live, |_, _, cx| cx.notify()).detach();
    form.cx
        .observe(&models(form.cx), |_, _, cx| cx.notify())
        .detach();
    let mut needed = vec![Permission::Microphone];
    if cfg!(target_os = "macos") {
        needed.push(Permission::SystemAudio);
    }
    let permissions = permissions(form.cx);
    let screen = cfg!(target_os = "macos");
    let shown = permissions.update(form.cx, |it, cx| it.show(&needed, screen, cx));
    form.cx
        .observe(&permissions, |_, _, cx| cx.notify())
        .detach();
    form.view.kept.permissions = Some(shown);
    form.view.kept.diagnostics.free = Some(anlg_backup::available_space(
        form.cx.global::<Store>().profile(),
    ));
    form.view.kept.diagnostics.unfinished = Some(live);
}

fn check(
    form: &Form,
    id: &'static str,
    title: SharedString,
    (level, detail): (Level, SharedString),
    buttons: Vec<AnyElement>,
) -> AnyElement {
    let colors = theme(form.window);
    let (name, color) = match level {
        Level::Good => ("CheckmarkCircle02Icon", colors.text_base),
        Level::Warning => ("TriangleAlertIcon", colors.danger),
        Level::Problem => ("CancelCircleIcon", colors.danger),
        Level::Waiting => ("LoaderCircleIcon", colors.icon_muted),
        Level::Info => ("InfoIcon", colors.icon_muted),
    };
    div()
        .debug_selector(|| format!("check-{id}"))
        .flex()
        .items_start()
        .gap_2()
        .child(div().pt(px(2.)).child(icon(name, px(16.), color)))
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .flex_col()
                .items_start()
                .gap_1()
                .child(
                    div()
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .font_weight(MEDIUM)
                        .child(title),
                )
                .child(
                    div()
                        .id(id)
                        .a11y_status(detail.clone(), level == Level::Problem)
                        .text_size(TEXT_XS)
                        .line_height(px(16.))
                        .text_color(colors.text_muted)
                        .child(detail),
                )
                .children(
                    (!buttons.is_empty())
                        .then(|| div().pt_1().flex().flex_wrap().gap_2().children(buttons)),
                ),
        )
        .into_any_element()
}

fn link(
    form: &Form,
    id: &'static str,
    label: SharedString,
    act: impl Fn(&mut gpui::App) + 'static,
) -> AnyElement {
    text_button(id, label, form.window)
        .debug_selector(|| id.into())
        .on_click(move |_, _, cx| act(cx))
        .into_any_element()
}

fn model(form: &mut Form) -> AnyElement {
    let chosen = chosen(Kind::Speech, form.cx);
    let said = match &chosen {
        None => (Level::Info, tr("Transcription isn’t set up yet.")),
        Some(model) => match &model.state {
            State::Ready => (Level::Good, named(model, tr("The model is ready."))),
            State::Installing(_) | State::Checking => (Level::Waiting, named(model, model.says())),
            State::Broken(_) => (Level::Problem, named(model, model.says())),
        },
    };
    let fix = (said.0 != Level::Good).then(|| {
        link(form, "fix-model", tr("Open transcription settings"), |cx| {
            open_settings(Page::Transcription, None, cx)
        })
    });
    let title = tr("Transcription model");
    check(form, "model", title, said, fix.into_iter().collect())
}

fn named(model: &Chosen, says: SharedString) -> SharedString {
    format!("{}: {says}", model.name()).into()
}

fn microphone(form: &mut Form) -> AnyElement {
    let connected = form
        .view
        .look_around(form.cx)
        .map(|found| found.microphones.len());
    let permission = permissions(form.cx)
        .read(form.cx)
        .get(Permission::Microphone);
    let denied = permission.status.is_some() && !permission.is_given();
    let hearing = form.view.kept.diagnostics.hearing.clone();
    let said = match (&hearing, connected) {
        _ if denied => (
            Level::Problem,
            tr("Librelog isn't allowed to use the microphone."),
        ),
        (_, None) => (Level::Waiting, tr("Checking…")),
        (_, Some(0)) => (Level::Problem, tr("No microphone is connected.")),
        (Hearing::Failed(why), _) => (Level::Problem, why.clone()),
        (Hearing::Heard(loudest), _) if *loudest >= MIC_HEARD_DBFS => {
            let text = tr("The microphone hears you (loudest {0} dBFS).");
            (Level::Good, fill(text, "0", &loudest.round().to_string()))
        }
        (Hearing::Heard(_), _) => (
            Level::Warning,
            tr(
                "The microphone heard almost nothing. Check that it isn't muted and that the right one is chosen.",
            ),
        ),
        (_, Some(count)) => {
            let text = tr(
                "Access is allowed and {0} microphones are connected. Test the level to check that it hears you.",
            );
            (Level::Good, fill(text, "0", &count.to_string()))
        }
    };
    let mut buttons = Vec::new();
    if denied {
        buttons.push(link(
            form,
            "allow-microphone",
            tr("Allow microphone access"),
            |cx| permissions(cx).update(cx, |it, cx| it.act(Permission::Microphone, cx)),
        ));
    } else if connected != Some(0) {
        let listening = hearing == Hearing::Listening;
        let label = if listening {
            tr("Speak now…")
        } else {
            tr("Test the level")
        };
        let test = text_button("test-microphone", label, form.window)
            .debug_selector(|| "test-microphone".into())
            .when(listening, |view| view.opacity(0.5))
            .when(!listening, |view| {
                view.on_click(form.cx.listener(|this, _, _, cx| this.listen(cx)))
            });
        buttons.push(test.into_any_element());
    }
    buttons.push(link(
        form,
        "choose-microphone",
        tr("Choose a microphone"),
        |cx| open_settings(Page::Notes, Some("microphone-priority"), cx),
    ));
    check(form, "microphone", tr("Microphone"), said, buttons)
}

fn capture(form: &mut Form) -> Vec<AnyElement> {
    if cfg!(target_os = "macos") {
        mac(form)
    } else if cfg!(target_os = "linux") {
        desktop(form)
    } else {
        Vec::new()
    }
}

fn mac(form: &mut Form) -> Vec<AnyElement> {
    let permissions = permissions(form.cx);
    let permissions = permissions.read(form.cx);
    let audio = permissions.get(Permission::SystemAudio);
    let audio = audio.status.map(|_| audio.is_given());
    let screen = permissions
        .screen()
        .map(|it| it == anlg_annotate_runtime::ScreenAccess::Granted);
    [
        (
            "system-audio",
            tr("Computer audio"),
            audio,
            tr("Librelog can't record other people in calls until you allow computer audio."),
        ),
        (
            "screen",
            tr("Screen recording"),
            screen,
            tr("Screenshots, screen recordings and Show need screen recording access."),
        ),
    ]
    .map(|(id, title, given, missing)| {
        let said = match given {
            None => (Level::Waiting, tr("Checking…")),
            Some(true) => (Level::Good, tr("Allowed.")),
            Some(false) => (Level::Problem, missing),
        };
        let fix = (given == Some(false)).then(|| {
            link(form, id, tr("Open permissions"), |cx| {
                open_part(Page::Privacy, "permissions", cx);
            })
        });
        check(form, id, title, said, fix.into_iter().collect())
    })
    .into()
}

fn desktop(form: &mut Form) -> Vec<AnyElement> {
    let keys = form.cx.try_global::<RecordableKeys>();
    let state = keys.map_or(DesktopShortcutsState::Unused, |keys| keys.0.desktop());
    let (said, can_ask) = match state {
        DesktopShortcutsState::Bound => (
            (Level::Good, tr("Your desktop runs Librelog's shortcuts.")),
            false,
        ),
        DesktopShortcutsState::Unused => (
            (
                Level::Good,
                tr("Shortcuts don't need the desktop's permission here, or none is set."),
            ),
            false,
        ),
        DesktopShortcutsState::Waiting => (
            (
                Level::Waiting,
                tr("Your desktop is asking whether to allow them."),
            ),
            false,
        ),
        DesktopShortcutsState::Dismissed => (
            (
                Level::Problem,
                tr(
                    "The desktop's shortcut dialog was dismissed, so shortcuts don't work outside Librelog.",
                ),
            ),
            true,
        ),
        DesktopShortcutsState::Failed { message } => ((Level::Problem, message.into()), true),
    };
    let ask = can_ask.then(|| {
        link(form, "ask-desktop", tr("Ask the desktop again"), |cx| {
            if let Some(keys) = cx.try_global::<RecordableKeys>() {
                keys.0.ask_desktop_again();
            }
        })
    });
    let screen = tr(
        "Your desktop asks each time Librelog records the screen or captures it. If nothing appears, check that xdg-desktop-portal and your desktop's portal backend are installed and running.",
    );
    vec![
        check(
            form,
            "desktop-shortcuts",
            tr("Desktop shortcuts"),
            said,
            ask.into_iter().collect(),
        ),
        check(
            form,
            "screen",
            tr("Screen and computer audio"),
            (Level::Info, screen),
            Vec::new(),
        ),
    ]
}

fn acceleration(form: &mut Form) -> AnyElement {
    let models = models(form.cx);
    let models = models.read(form.cx);
    let devices = &models.catalog().devices;
    let gpus = || {
        devices
            .iter()
            .filter(|device| device.kind == anlg_local_stt_engine::SttDeviceKind::Gpu)
    };
    let found = gpus().find(|gpu| !gpu.failed).or_else(|| gpus().next());
    let said = match found {
        _ if !models.loaded() => (Level::Waiting, tr("Checking…")),
        None => (
            Level::Info,
            tr(
                "No usable GPU was found, so local transcription runs on the processor. It works, but slower.",
            ),
        ),
        Some(gpu) => {
            let name = format!("{} ({})", gpu.name, gpu.backend);
            let (level, text) = if gpu.failed {
                (
                    Level::Warning,
                    tr(
                        "{name} failed before, so local transcription uses the processor instead. Try it again after updating its driver.",
                    ),
                )
            } else {
                (Level::Good, tr("Local transcription can use {name}."))
            };
            (level, fill(text, "name", &name))
        }
    };
    let again = (said.0 == Level::Warning).then(|| {
        link(form, "gpu-again", tr("Try the GPU again"), |cx| {
            crate::models::models(cx).update(cx, |it, cx| it.try_gpus_again(cx));
        })
    });
    let title = tr("Graphics acceleration");
    check(form, "gpu", title, said, again.into_iter().collect())
}

fn disk(form: &mut Form) -> AnyElement {
    let free = form.view.kept.diagnostics.free.flatten();
    let level = disk_level(free);
    let size = size_text(free.unwrap_or_default());
    let text = match level {
        Level::Info => tr("Librelog couldn't read the free space."),
        Level::Good => fill(tr("{size} free."), "size", &size),
        _ => fill(
            tr(
                "Only {size} free. Recordings and models need room; delete old audio or unused models.",
            ),
            "size",
            &size,
        ),
    };
    let fix = matches!(level, Level::Warning | Level::Problem).then(|| {
        link(form, "open-storage", tr("Open storage"), |cx| {
            open_settings(Page::General, Some("disk-usage"), cx);
        })
    });
    let title = tr("Disk space");
    check(
        form,
        "disk",
        title,
        (level, text),
        fix.into_iter().collect(),
    )
}

fn listed(form: &Form) -> std::rc::Rc<Vec<Unfinished>> {
    let live = form.view.kept.diagnostics.unfinished.as_ref();
    live.map(|live| live.read(form.cx).value())
        .unwrap_or_default()
}

fn unfinished(form: &mut Form) -> AnyElement {
    let count = listed(form).len();
    let said = if count == 0 {
        (Level::Good, tr("Nothing needs your attention."))
    } else {
        let text = tr("{count} transcriptions or summaries failed or stopped making progress.");
        (Level::Warning, fill(text, "count", &count.to_string()))
    };
    check(form, "unfinished", tr("Unfinished work"), said, Vec::new())
}

fn recovery(form: &mut Form) -> AnyElement {
    let items = listed(form);
    if items.is_empty() {
        return form.note(tr("Nothing needs your attention."));
    }
    let rows: Vec<_> = items.iter().map(|item| row(item, form)).collect();
    div()
        .flex()
        .flex_col()
        .gap_3()
        .children(rows)
        .into_any_element()
}

fn row(item: &Unfinished, form: &mut Form) -> AnyElement {
    let colors = theme(form.window);
    let title = match item.title.trim() {
        "" => tr("Untitled"),
        title => title.to_owned().into(),
    };
    let what = match (&*item.kind, item.stage) {
        ("import", Stage::Summary) => tr("Imported recording: the summary failed"),
        ("import", Stage::Transcript) => tr("Imported recording: the transcription failed"),
        (_, Stage::Summary) => tr("The summary is not finished"),
        (_, Stage::Transcript) => tr("The transcription is not finished"),
    };
    let at = chrono::DateTime::parse_from_rfc3339(&item.at)
        .map(|at| at.with_timezone(&chrono::Local).naive_local())
        .map(|at| format!(" · {}, {}", date_text(at.date()), time_text(at.time())))
        .unwrap_or_default();
    let id = |what: &str| SharedString::from(format!("{what}-{}-{}", item.kind, item.key));
    let working = match item.stage {
        Stage::Transcript => transcriber(form.cx)
            .read(form.cx)
            .progress(&item.note)
            .is_some(),
        Stage::Summary => summarizer(form.cx)
            .read(form.cx)
            .writing(&item.note)
            .is_some(),
    };
    let label = if working {
        tr("Working…")
    } else {
        tr("Try again")
    };
    let (note, again, gone) = (item.note.clone(), item.clone(), item.clone());
    let open = div()
        .id(id("open"))
        .a11y_button(title.clone())
        .truncate()
        .text_size(px(14.))
        .line_height(px(20.))
        .font_weight(MEDIUM)
        .cursor_pointer()
        .hover(|view| view.underline())
        .child(title)
        .on_click(move |_, _, cx| {
            let note = note.clone();
            main_window::show(|shell, window, cx| shell.show_note(note, window, cx), cx);
        });
    div()
        .flex()
        .items_center()
        .gap_4()
        .child(
            div().min_w_0().flex_1().child(open).child(
                div()
                    .text_size(TEXT_XS)
                    .line_height(px(16.))
                    .text_color(colors.text_muted)
                    .child(format!("{what}{at}")),
            ),
        )
        .child(
            text_button(id("again"), label, form.window)
                .when(working, |view| view.opacity(0.5))
                .when(!working, |view| {
                    view.on_click(form.cx.listener(move |this, _, _, cx| {
                        this.try_again(&again, cx);
                    }))
                }),
        )
        .child(
            text_button(id("dismiss"), tr("Dismiss"), form.window).on_click(
                form.cx
                    .listener(move |this, _, _, cx| this.dismiss(gone.clone(), cx)),
            ),
        )
        .into_any_element()
}

impl SettingsView {
    fn try_again(&mut self, item: &Unfinished, cx: &mut Context<Self>) {
        let note = item.note.clone();
        match item.stage {
            Stage::Transcript => {
                transcriber(cx).update(cx, |it, cx| it.start(note, None, cx));
            }
            Stage::Summary => {
                summarizer(cx).update(cx, |it, cx| it.start(note, Ask::default(), cx));
            }
        }
        // The note itself tells how the new try goes.
        if item.kind == "import" {
            self.dismiss(item.clone(), cx);
        }
        cx.notify();
    }

    fn dismiss(&mut self, item: Unfinished, cx: &mut Context<Self>) {
        let gone = cx
            .global::<Store>()
            .spawn(move |db| async move { store::dismiss_unfinished(&db, &item).await });
        let failed = tr("That didn't work. Open the note to check it.");
        self.overlays
            .update(cx, |overlays, cx| overlays.watch(gone, failed, cx));
    }

    /// Hears the microphone for a moment, while the person speaks.
    fn listen(&mut self, cx: &mut Context<Self>) {
        let Some(computer) = cx.try_global::<ThisComputer>() else {
            return;
        };
        let computer = computer.0.clone();
        let microphone = preferences(cx)
            .read(cx)
            .settings()
            .text("microphone_device");
        let microphone = (!microphone.is_empty()).then_some(microphone);
        let heard = cx
            .global::<Store>()
            .spawn(|_| async move { computer.hear(microphone).await });
        let kept = &mut self.kept.diagnostics;
        kept.hearing = Hearing::Listening;
        kept.listening = Some(cx.spawn(async move |this, cx| {
            let heard = heard.await;
            let _ = this.update(cx, |this, cx| {
                this.kept.diagnostics.hearing = match heard {
                    Ok(Ok(loudest)) => Hearing::Heard(loudest),
                    failed => {
                        tracing::warn!(?failed, "could not hear the microphone");
                        Hearing::Failed(tr("Librelog couldn't open the microphone."))
                    }
                };
                cx.notify();
            });
        }));
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn little_room_is_a_problem_before_it_ends() {
        assert_eq!(disk_level(None), Level::Info);
        assert_eq!(disk_level(Some(GB)), Level::Problem);
        assert_eq!(disk_level(Some(5 * GB)), Level::Warning);
        assert_eq!(disk_level(Some(50 * GB)), Level::Good);
    }
}
