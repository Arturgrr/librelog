//! The shortcut that speaks a task for a coding agent. The words then wait in
//! its page, where the person corrects them and runs them: nothing runs from
//! speech alone.

use std::sync::Arc;

use anlg_global_shortcuts::{ActionShortcut, Event};
use anlg_local_api::transcription_api::{
    DictationControlAction as Action, DictationControlOutcome as Outcome,
};
use futures::{
    StreamExt as _,
    channel::{mpsc::unbounded, oneshot},
};
use gpui::{App, Global, SharedString};

use super::{Draft, prepare};
use crate::{
    dictation::{self, Reply, dictation, words},
    hotkeys::Hotkeys,
    i18n::tr,
    main_window,
    preferences::preferences,
    store::{Settings, Store, shortcuts_of},
};

pub const SHORTCUT: &str = "coding_task_shortcut";
const ID: &str = "coding-task";

enum Change {
    Keys(Vec<String>),
    LetGo(bool, oneshot::Sender<()>),
}

fn keys(settings: &Settings) -> Vec<String> {
    if settings.is_on("dictation_enabled") {
        shortcuts_of(settings, SHORTCUT, false)
    } else {
        Vec::new()
    }
}

/// Takes the keys that the settings say, and again whenever they change.
pub fn install(hotkeys: &Arc<Hotkeys>, cx: &mut App) {
    let (tell, mut heard) = unbounded();
    let pressed = tell.clone();
    hotkeys.listen(move |event| {
        if matches!(event, Event::Action { id } if id == ID) {
            let _ = pressed.unbounded_send(None);
        }
    });
    let (changes, mut asked) = unbounded();
    let let_go = changes.clone();
    hotkeys.on_let_go(move |on, done| {
        let _ = let_go.unbounded_send(Change::LetGo(on, done));
    });
    let held = hotkeys.clone();
    cx.global::<Store>().runtime().spawn(async move {
        let (mut keys, mut is_let_go) = (Vec::new(), false);
        while let Some(change) = asked.next().await {
            let done = match change {
                Change::Keys(new) => {
                    keys = new;
                    None
                }
                Change::LetGo(on, done) => {
                    is_let_go = on;
                    Some(done)
                }
            };
            let wanted = if is_let_go { &[][..] } else { &keys };
            let wanted = wanted.iter().map(|shortcut| ActionShortcut {
                id: ID.into(),
                shortcut: shortcut.clone(),
            });
            if let Err(problem) = held.set_actions(ID, wanted.collect()).await {
                let _ = tell.unbounded_send(Some(problem));
            }
            if let Some(done) = done {
                let _ = done.send(());
            }
        }
    });
    let mut now = keys(&preferences(cx).read(cx).settings());
    let _ = changes.unbounded_send(Change::Keys(now.clone()));
    cx.observe(&preferences(cx), move |it, cx| {
        let wanted = keys(&it.read(cx).settings());
        if now != wanted {
            now.clone_from(&wanted);
            let _ = changes.unbounded_send(Change::Keys(wanted));
        }
    })
    .detach();
    cx.spawn(async move |cx| {
        while let Some(problem) = heard.next().await {
            cx.update(|cx| match problem {
                None => toggle(cx),
                Some(problem) => {
                    tracing::warn!(problem, "the shortcut of spoken tasks is not available");
                    say(words::in_language(&problem), true, cx);
                }
            });
        }
    })
    .detach();
}

/// The dictation that is a task.
struct Speaking;

impl Global for Speaking {}

fn say(text: SharedString, failed: bool, cx: &mut App) {
    if let Some(main) = main_window::window(cx) {
        let _ = main.update(cx, |shell, _, cx| shell.say(text, failed, cx));
    }
}

/// Starts to listen to a task, or stops.
pub fn toggle(cx: &mut App) {
    if !dictation::is_installed(cx) {
        return;
    }
    let dictation = dictation(cx);
    if cx.has_global::<Speaking>() {
        dictation.update(cx, |it, cx| it.control(Action::Stop, false, None, cx));
        return;
    }
    if dictation.read(cx).control_state().capturing {
        say(tr("Finish dictating before you speak a task."), false, cx);
        return;
    }
    let reply = dictation.update(cx, |it, cx| it.control(Action::Start, true, None, cx));
    match reply {
        Reply::Now(outcome) => heard(outcome, cx),
        Reply::Later { text, .. } => {
            cx.set_global(Speaking);
            cx.spawn(async move |cx| {
                let outcome = text.await;
                cx.update(|cx| {
                    cx.remove_global::<Speaking>();
                    if let Ok(outcome) = outcome {
                        heard(outcome, cx);
                    }
                });
            })
            .detach();
        }
    }
}

fn heard(outcome: Outcome, cx: &mut App) {
    match outcome {
        Outcome::Printed { text, .. } => {
            let draft = Draft {
                task: text,
                note: None,
            };
            prepare(draft, cx);
        }
        Outcome::Failed { code, message } if code != "cancelled" => {
            say(words::in_language(&message), true, cx);
        }
        _ => {}
    }
}
