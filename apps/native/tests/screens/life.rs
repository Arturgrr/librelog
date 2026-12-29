//! What surrounds the app: the first setup and what comes after it.

use std::{path::PathBuf, rc::Rc, time::Duration};

use gpui::{AppContext as _, HeadlessAppContext, WindowHandle, px, size};
use librelog_native::{
    flags,
    notices::{self, Cards, Notice},
    preferences::preferences,
    store::Store,
    views::{
        Shell,
        settings::{Page, open_settings},
    },
};

use super::{capture, settle};

pub fn draw(
    cx: &mut HeadlessAppContext,
    window: WindowHandle<Shell>,
    picture: impl Fn(&mut HeadlessAppContext, &str),
) {
    notifications(cx, &picture);
    setup(cx, window, picture);
}

fn notifications(cx: &mut HeadlessAppContext, picture: impl Fn(&mut HeadlessAppContext, &str)) {
    for (name, page, row) in [
        ("notifications", Page::Notifications, None),
        ("start-and-stop", Page::Notes, Some("always-record-apps")),
    ] {
        cx.update(|cx| open_settings(page, row, cx));
        // The row stays lit for a moment.
        cx.advance_clock(Duration::from_secs(3));
        picture(cx, &format!("settings-{name}"));
    }
}

/// The notices, over whatever is behind them.
pub fn cards(cx: &mut HeadlessAppContext, path: impl Fn(&str) -> PathBuf) {
    let notice = |key: &str, title: &str, message: &str, action: &str| Notice {
        key: key.into(),
        title: title.to_owned().into(),
        message: message.to_owned().into(),
        lasts: Some(Duration::from_secs(30)),
        action: action.to_owned().into(),
        ends: false,
        footer: None,
        icon: None,
        answered: Rc::new(|_, _| {}),
    };
    let asks = Notice {
        icon: Some("notification-icons/zoom.svg".into()),
        footer: Some(("Ignore Zoom?".into(), "Yes".into())),
        ..notice(
            "asks",
            "Are you in a meeting?",
            "Zoom is using your microphone",
            "Start listening",
        )
    };
    let ends = Notice {
        ends: true,
        ..notice(
            "ends",
            "Did your meeting end?",
            "Librelog will stop listening in 30 seconds.",
            "Stop",
        )
    };
    let ready = notice(
        "ready",
        "Summary ready",
        "\"Weekly planning\" is ready to read.",
        "Open Librelog",
    );
    let window = cx.update(|cx| {
        for notice in [ready, ends, asks] {
            notices::show(notice, cx);
        }
        notices::notices(cx)
    });
    let shown = window.clone();
    let window = cx
        .open_window(size(px(384.), px(300.)), |_, cx| {
            cx.new(|cx| Cards::new(shown, cx))
        })
        .unwrap();
    settle(cx);
    capture(cx, window, &path("notices"));
    cx.update(|cx| notices::notices(cx).update(cx, |it, cx| it.clear(cx)));
    window
        .update(cx, |_, window, _| window.remove_window())
        .unwrap();
}

fn setup(
    cx: &mut HeadlessAppContext,
    window: WindowHandle<Shell>,
    picture: impl Fn(&mut HeadlessAppContext, &str),
) {
    let set = |cx: &mut HeadlessAppContext, on: bool| {
        cx.update(|cx| {
            let keys = ["dictation_enabled", "capture_enabled", "annotate_enabled"];
            preferences(cx).update(cx, |it, cx| it.set(keys.map(|key| (key, on.into())), cx));
        });
    };
    set(cx, true);
    let model = |cx: &mut HeadlessAppContext, provider: &'static str| {
        cx.update(|cx| {
            let value = [("current_llm_provider", provider.into())];
            preferences(cx).update(cx, |it, cx| it.set(value, cx));
        });
    };
    for step in [
        "transcription",
        "intelligence",
        "meetings",
        "dictation",
        "capture",
        "annotate",
        "final",
    ] {
        if step == "meetings" {
            model(cx, "custom");
        }
        cx.update(|cx| {
            let saved = serde_json::json!({ "step": step, "without_speech": true });
            flags::set(cx.global::<Store>().profile(), "NativeSetup", saved).unwrap();
        });
        window
            .update(cx, |shell, window, cx| shell.set_up(false, window, cx))
            .unwrap();
        picture(cx, &format!("setup-{step}"));
    }
    window
        .update(cx, |shell, _, cx| shell.leave_setup(cx))
        .unwrap();
    set(cx, false);
    model(cx, "");
}
