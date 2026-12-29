//! What an agent, a script or a device key asks the app to do, as its own buttons would.

use std::{rc::Rc, time::Duration};

use anlg_local_api::transcription_api::{
    AppControlAction as Action, AppControlOutcome as Outcome, AppControlRequest,
};
use gpui::{App, Context, SharedString, Task};

use super::Agents;
use crate::{
    annotate::annotate,
    i18n::tr,
    main_window,
    recorder::{Phase, recorder},
    store::{self, Store},
    tray,
};

/// A pause is told by the recorder a moment later.
const PAUSED_WITHIN: Duration = Duration::from_millis(50);
const LOOKS: usize = 10;

fn failed(code: &str, message: &str) -> Outcome {
    Outcome::Failed {
        code: code.into(),
        message: message.into(),
    }
}

fn done(changed: bool, session_id: Option<String>) -> Outcome {
    Outcome::Done {
        changed,
        session_id,
    }
}

/// Says who did what the person did not do here.
fn tell(message: SharedString, from: Option<&str>, note: Option<String>, cx: &mut App) {
    let Some(from) = from else {
        return;
    };
    let text = format!("{message} · {from}").into();
    let Some(main) = main_window::window(cx) else {
        return;
    };
    let see = note.map(|note| {
        let show = move |_: &mut gpui::Window, cx: &mut App| {
            let note = note.clone();
            main_window::show(
                move |shell, window, cx| shell.show_note(note, window, cx),
                cx,
            );
        };
        (tr("See"), Rc::new(show) as _)
    });
    cx.defer(move |cx| {
        let _ = main.update(cx, |shell, _, cx| shell.tell(text, see, cx));
    });
}

/// Says something in the main window, with a button that shows it.
pub(super) fn show_action(text: SharedString, show: fn(&mut App), cx: &mut App) {
    let Some(main) = main_window::window(cx) else {
        return;
    };
    let see = (
        tr("See"),
        Rc::new(move |_: &mut gpui::Window, cx: &mut App| show(cx)) as _,
    );
    cx.defer(move |cx| {
        let _ = main.update(cx, |shell, _, cx| shell.tell(text, Some(see), cx));
    });
}

pub(super) fn answer(request: &AppControlRequest, cx: &mut Context<Agents>) -> Task<Outcome> {
    let from = request.from.as_deref();
    let (phase, note, paused, muted) = {
        let recorder = recorder(cx).read(cx);
        let note = recorder.note().map(str::to_owned);
        (recorder.phase(), note, recorder.paused(), recorder.muted())
    };
    let records = phase == Phase::Recording;
    let stop = |cx: &mut Context<Agents>| recorder(cx).update(cx, |it, cx| it.stop(cx));
    Task::ready(match request.action {
        Action::MeetingStart => return start(request.session_id.clone(), from, cx),
        Action::MeetingToggle if !records => return start(None, from, cx),
        Action::MeetingToggle => {
            stop(cx);
            done(true, note)
        }
        Action::MeetingStop if !records => done(false, note),
        Action::MeetingStop => {
            stop(cx);
            tell(tr("Recording stopped"), from, note.clone(), cx);
            done(true, note)
        }
        Action::MeetingPause | Action::MeetingResume | Action::MeetingTogglePause => {
            let wanted = match request.action {
                Action::MeetingPause => true,
                Action::MeetingResume => false,
                _ => !paused,
            };
            if !records || paused == wanted {
                return Task::ready(done(false, note));
            }
            return pause(wanted, note, request.from.clone(), cx);
        }
        Action::MeetingMute | Action::MeetingUnmute | Action::MeetingToggleMute => {
            let wanted = match request.action {
                Action::MeetingMute => true,
                Action::MeetingUnmute => false,
                _ => !muted,
            };
            let changes = records && muted != wanted;
            if changes {
                recorder(cx).update(cx, |it, cx| it.toggle_mute(cx));
            }
            done(changes, note)
        }
        Action::Show => {
            main_window::show(|_, _, _| {}, cx);
            done(true, note)
        }
        Action::NewNote => {
            main_window::show(|shell, window, cx| shell.new_note(false, window, cx), cx);
            done(true, note)
        }
        Action::Annotate => {
            if annotate(cx).read(cx).is_on() {
                annotate(cx).update(cx, |it, cx| it.toggle(cx));
                done(true, note)
            } else {
                let message = "Show is off. Turn it on in Librelog's Settings.";
                failed("turned_off", message)
            }
        }
    })
}

fn start(note: Option<String>, from: Option<&str>, cx: &mut Context<Agents>) -> Task<Outcome> {
    const BUSY: &str = "Librelog is already recording a meeting.";
    if recorder(cx).read(cx).phase() != Phase::Idle {
        return Task::ready(failed("busy", BUSY));
    }
    let Some(note) = note else {
        cx.defer(tray::start_meeting);
        return Task::ready(done(true, None));
    };
    let from = from.map(str::to_owned);
    let id = note.clone();
    let found = cx
        .global::<Store>()
        .spawn(|db| async move { store::note_exists(&db, &id).await });
    cx.spawn(async move |this, cx| {
        match found.await {
            Ok(Ok(true)) => {}
            Ok(Ok(false)) => return failed("not_found", "There is no such note."),
            other => {
                tracing::error!(?other, "a note was not looked for");
                return failed("failed", "Librelog could not do that.");
            }
        }
        let started = this.update(cx, |_, cx| {
            if recorder(cx).read(cx).phase() != Phase::Idle {
                return failed("busy", BUSY);
            }
            recorder(cx).update(cx, |it, cx| it.start(note.clone(), cx));
            tell(
                tr("Recording started"),
                from.as_deref(),
                Some(note.clone()),
                cx,
            );
            done(true, Some(note))
        });
        started.unwrap_or_else(|_| failed("failed", "Librelog could not do that."))
    })
}

fn pause(
    wanted: bool,
    note: Option<String>,
    from: Option<String>,
    cx: &mut Context<Agents>,
) -> Task<Outcome> {
    recorder(cx).update(cx, |it, cx| it.toggle_pause(cx));
    cx.spawn(async move |this, cx| {
        for _ in 0..LOOKS {
            let is_so = this.update(cx, |_, cx| {
                let is_so = recorder(cx).read(cx).paused() == wanted;
                if is_so {
                    let text = if wanted {
                        tr("Recording paused")
                    } else {
                        tr("Recording resumed")
                    };
                    tell(text, from.as_deref(), note.clone(), cx);
                }
                is_so
            });
            if let Ok(true) = is_so {
                return done(true, note);
            }
            cx.background_executor().timer(PAUSED_WITHIN).await;
        }
        failed("failed", "The recording could not change.")
    })
}
