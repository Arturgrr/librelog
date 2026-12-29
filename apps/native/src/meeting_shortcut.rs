//! The shortcut that starts a meeting from any app, and ends the one recording.

use std::{sync::Arc, time::Duration};

use anlg_global_shortcuts::{ActionShortcut, Event};
use futures::{
    StreamExt as _,
    channel::{
        mpsc::{UnboundedSender, unbounded},
        oneshot,
    },
};
use gpui::App;

use crate::{
    dictation::words,
    hotkeys::Hotkeys,
    main_window,
    preferences::preferences,
    recorder::{Phase, recorder},
    store::{Settings, Store, shortcuts_of},
    tray,
};

const KEY: &str = "meeting_shortcut";
const ALTERNATIVE: &str = "alternative:meeting";

enum Change {
    Keys(Vec<String>),
    LetGo(bool, oneshot::Sender<()>),
}

enum Heard {
    Pressed,
    NotHeld(String),
}

fn keys(settings: &Settings) -> Vec<String> {
    shortcuts_of(settings, KEY, false)
}

/// Takes the keys that the settings say, and again whenever they change.
pub fn install(hotkeys: &Arc<Hotkeys>, cx: &mut App) {
    let (tell, mut heard) = unbounded();
    let pressed = tell.clone();
    hotkeys.listen(move |event| {
        let is_it = match event {
            Event::Meeting => true,
            Event::Action { id } => id == ALTERNATIVE,
            _ => false,
        };
        if is_it {
            let _ = pressed.unbounded_send(Heard::Pressed);
        }
    });
    let (changes, mut asked) = unbounded();
    let let_go = changes.clone();
    hotkeys.on_let_go(move |on, done| {
        let _ = let_go.unbounded_send(Change::LetGo(on, done));
    });
    let hotkeys = hotkeys.clone();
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
            let held = if is_let_go { Vec::new() } else { keys.clone() };
            if let Err(problem) = hold(&hotkeys, held).await {
                let _ = tell.unbounded_send(Heard::NotHeld(problem));
            }
            if let Some(done) = done {
                let _ = done.send(());
            }
        }
    });
    follow(changes, cx);
    cx.spawn(async move |cx| {
        while let Some(heard) = heard.next().await {
            cx.update(|cx| match heard {
                Heard::Pressed => toggle(cx),
                Heard::NotHeld(problem) => {
                    tracing::warn!(problem, "the meeting shortcut is not available");
                    say(words::in_language(&problem), cx);
                }
            });
        }
    })
    .detach();
}

fn follow(changes: UnboundedSender<Change>, cx: &mut App) {
    let mut held = keys(&preferences(cx).read(cx).settings());
    let _ = changes.unbounded_send(Change::Keys(held.clone()));
    cx.observe(&preferences(cx), move |it, cx| {
        let wanted = keys(&it.read(cx).settings());
        if held != wanted {
            held.clone_from(&wanted);
            let _ = changes.unbounded_send(Change::Keys(wanted));
        }
    })
    .detach();
}

async fn hold(hotkeys: &Hotkeys, keys: Vec<String>) -> Result<(), String> {
    let mut keys = keys.into_iter();
    let main = hotkeys.shortcuts.configure_meeting(keys.next()).await;
    let more = keys.map(|shortcut| ActionShortcut {
        id: ALTERNATIVE.into(),
        shortcut,
    });
    main.and(hotkeys.set_actions("meeting", more.collect()).await)
}

fn say(text: gpui::SharedString, cx: &mut App) {
    // The window may not be there yet when the app starts.
    cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_secs(1)).await;
        cx.update(|cx| {
            if let Some(main) = main_window::window(cx) {
                let _ = main.update(cx, |shell, _, cx| shell.say(text, true, cx));
            }
        });
    })
    .detach();
}

/// A recording that is still starting or finishing is left alone.
pub fn toggle(cx: &mut App) {
    match recorder(cx).read(cx).phase() {
        Phase::Idle => tray::start_meeting(cx),
        Phase::Recording => recorder(cx).update(cx, |recorder, cx| recorder.stop(cx)),
        _ => {}
    }
}
