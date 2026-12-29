use std::rc::Rc;

use gpui::{AnyElement, Entity, SharedString, div, prelude::*};

use super::{
    super::{SettingsEvent, ai::Picks, form::Form, keys::Shortcut},
    dictation::ai::LeftOut,
};
use crate::{
    i18n::{fill, number, tr},
    providers::Writes,
    screen_history::{ReadsPictures, ReplayPhase, hold_reason, in_language, screen_history},
    store::recaps_stay_here,
    ui::components::text_button,
    views::{
        dialog::{Confirm, Dialog},
        screen_memory::{Watched, about_memory, blocked, memory_state, state_text},
    },
};

const LINUX: bool = cfg!(target_os = "linux");
const DAYS: [u32; 6] = [1, 3, 7, 14, 30, 90];
const SIZES_MB: [u32; 5] = [512, 1024, 2048, 5120, 10240];

/// The last 15 seconds of the screen, saved with a shortcut.
pub fn replay(form: &mut Form) -> Vec<AnyElement> {
    let about = if LINUX {
        tr(
            "Something just happened and you weren't recording? A shortcut saves it as a video. Your desktop asks which screen to share. The seconds stay in memory and nothing is written until you save. Nothing is kept while an app or website you leave out of the screen memory or of dictation is in front.",
        )
    } else {
        tr(
            "Something just happened and you weren't recording? A shortcut saves it as a video, without sound. The seconds stay in memory and nothing is written until you save. Apps and websites you leave out of the screen memory or of dictation are not kept.",
        )
    };
    let mut rows = vec![form.toggle("enable-replay", "replay_enabled", Some(about))];
    watch(form);
    if form.settings.is_on("replay_enabled")
        && let Some(history) = screen_history(form.cx)
    {
        let status = history.read(form.cx).status().replay.clone();
        let (text, failed) = match (status.phase, status.hold) {
            (ReplayPhase::Off, _) => (blocked(form.cx).unwrap_or_default(), false),
            (ReplayPhase::Starting, _) => (tr("Starting…"), false),
            (ReplayPhase::On, _) => (tr("On. Librelog's menu shows it while it runs."), false),
            (ReplayPhase::Held, Some(hold)) => (hold_reason(hold), false),
            _ => {
                let why = in_language(status.error.as_deref().unwrap_or_default());
                let again = tr("Turn it off and on to try again.");
                (format!("{why} {again}").into(), true)
            }
        };
        let shortcut = form.shortcuts([Shortcut::of("replay_shortcut")]);
        let folder = text_button("show-replays", tr("Show replays folder"), form.window)
            .on_click(move |_, _, cx| history.update(cx, |it, cx| it.show_replays(cx)));
        let more = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(state_text(text, failed, form.window))
            .child(shortcut)
            .child(div().flex().child(folder));
        rows.push(form.under(more));
    }
    rows
}

/// What the page reads again while it is open.
fn watch(form: &mut Form) -> Entity<Watched> {
    if let Some(watched) = &form.view.kept.memory {
        return watched.clone();
    }
    let watched = form.cx.new(Watched::new);
    form.cx.observe(&watched, |_, _, cx| cx.notify()).detach();
    form.view.kept.memory = Some(watched.clone());
    watched
}

/// The screen memory's switch, what it leaves out and its limits.
pub fn memory(form: &mut Form) -> Vec<AnyElement> {
    let watched = watch(form);
    let enabled = form.settings.is_on("screen_memory_enabled");
    let shows = enabled || watched.read(form.cx).holds();
    let mut rows = vec![form.toggle(
        "enable-screen-memory",
        "screen_memory_enabled",
        Some(about_memory()),
    )];
    if enabled {
        rows.extend(memory_state(form.window, form.cx));
        rows.extend(lacks(form, &watched));
        if LINUX {
            rows.push(form.note(tr("On Wayland, only windows that run through XWayland can be pictured. The others are skipped.")));
        }
        rows.push(form.shortcuts([Shortcut::of("screen_memory_shortcut")]));
    }
    let mut body = vec![form.rows(rows)];
    if shows {
        let open = text_button("open-memory", tr("Open screen memory"), form.window).on_click(
            form.cx
                .listener(|_, _, _, cx| cx.emit(SettingsEvent::OpenScreenMemory)),
        );
        body.push(div().flex().child(open).into_any_element());
        let recap = recap(form);
        body.push(form.section(tr("Daily recap"), None, recap));
    }
    if enabled {
        body.push(left_out(form));
    }
    if shows {
        let limits = limits(form, &watched);
        body.push(form.rows(limits));
    }
    body
}

/// What is missing to read the text of a picture.
fn lacks(form: &mut Form, watched: &Entity<Watched>) -> Option<AnyElement> {
    let (text, asks) = match watched.read(form.cx).reads.clone()? {
        ReadsPictures::Ready => return None,
        ReadsPictures::NeedsPermission => (
            tr("Reading pictures of windows needs the Screen Recording permission."),
            true,
        ),
        ReadsPictures::No(why) => (in_language(&why), false),
    };
    let allow = asks.then(|| {
        let watched = watched.clone();
        text_button("allow-screen", tr("Allow Screen Recording"), form.window).on_click(
            move |_, _, cx| {
                let Some(history) = screen_history(cx) else {
                    return;
                };
                let (asked, watched) = (history.read(cx).ask_for_screen(cx), watched.clone());
                cx.spawn(async move |cx| {
                    if let Err(why) = asked.await {
                        tracing::warn!(%why, "could not ask to see the screen");
                    }
                    watched.update(cx, |watched, cx| watched.read(cx));
                })
                .detach();
            },
        )
    });
    let view = div()
        .flex()
        .flex_col()
        .items_start()
        .gap_2()
        .child(form.note(text))
        .children(allow);
    Some(form.under(view))
}

fn recap(form: &mut Form) -> Vec<AnyElement> {
    let model = form.model("recap-model", Picks::Text(Writes::Recap));
    let said = match recaps_stay_here(&form.settings) {
        None => Some(tr("No recap is written until you choose a model.")),
        Some(true) => None,
        Some(false) => Some(tr(
            "This model runs in the cloud: the text read on your screen that day is sent to its provider. Pictures are not.",
        )),
    };
    let said = said.map(|text| form.note(text));
    vec![
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(model)
            .children(said)
            .into_any_element(),
        form.toggle(
            "screen-memory-daily-recap",
            "screen_memory_daily_recap",
            Some(tr(
                "Writes yesterday's recap by itself while the screen memory is on.",
            )),
        ),
    ]
}

fn left_out(form: &mut Form) -> AnyElement {
    let list = LeftOut {
        key: "screen_history_exclusions",
        row: "screen-history-exclusions",
        fields: ["left-out-apps", "left-out-websites", "left-out"],
        title: tr("What is left out"),
        about: tr(
            "The screen memory and the replay never keep these apps and websites, nor those dictation never reads. Password managers are always left out.",
        ),
        unreadable: tr(
            "Your list of apps to leave out could not be read, so nothing is kept until you save it again.",
        ),
        apps: tr("Leave out these apps"),
        websites: tr("Leave out these websites"),
    };
    let rows = vec![
        list.draw(form),
        form.toggle(
            "screen-memory-any-browser",
            "screen_memory_any_browser",
            Some(tr("Some browsers, such as Safari and Chrome on a Mac, don't tell other apps which windows are private. They are left out unless you turn this on, and then their private windows are kept too. Websites are recognized by the window's title there.")),
        ),
    ];
    form.rows(rows)
}

fn limits(form: &mut Form, watched: &Entity<Watched>) -> Vec<AnyElement> {
    let days = DAYS.map(|days| {
        let name = match days {
            1 => tr("1 day"),
            _ => fill(tr("{option} days"), "option", &days.to_string()),
        };
        (f64::from(days), name)
    });
    let sizes = SIZES_MB.map(|size| {
        let name = match size {
            ..1024 => format!("{size} MB"),
            _ => format!("{} GB", size / 1024),
        };
        (f64::from(size), SharedString::from(name))
    });
    let usage = watched.read(form.cx).usage.unwrap_or_default();
    let used = fill(
        tr("{moments} pictures, {used} MB on this computer."),
        "moments",
        &number(usage.moments as f64, 0),
    );
    let used = fill(used, "used", &number(usage.bytes as f64 / 1024. / 1024., 1));
    let can = usage.moments > 0;
    let clear = text_button("delete-memory", tr("Delete everything"), form.window)
        .flex_shrink_0()
        .when(!can, |view| view.opacity(0.5).cursor_default())
        .when(can, |view| {
            view.on_click(form.cx.listener(|view, _, window, cx| {
                let run: Confirm = Rc::new(|_, _, cx| match screen_history(cx) {
                    Some(history) => history.update(cx, |history, cx| history.delete_all(cx)),
                    None => gpui::Task::ready(Ok(())),
                });
                let dialog = cx.new(|cx| {
                    Dialog::new(
                        tr("Delete the screen memory?"),
                        tr("Every picture, the text read in them and every recap are deleted from this computer. This cannot be undone."),
                        tr("Delete everything"),
                        run,
                        cx,
                    )
                    .danger()
                });
                view.overlays
                    .update(cx, |overlays, cx| overlays.open_dialog(dialog, window, cx));
            }))
        });
    let used = form.note(used);
    vec![
        form.number_choice(
            "screen-memory-keep-days",
            "screen_memory_keep_days",
            Some(tr("Older pictures and text are deleted.")),
            days.into(),
        ),
        form.number_choice(
            "screen-memory-max-size",
            "screen_memory_max_mb",
            Some(tr("Past this size, the oldest pictures are deleted first.")),
            sizes.into(),
        ),
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .child(used)
            .child(clear)
            .into_any_element(),
    ]
}
