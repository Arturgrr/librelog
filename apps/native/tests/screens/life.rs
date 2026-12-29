//! What surrounds the app: the first setup and what comes after it.

use gpui::{HeadlessAppContext, WindowHandle};
use librelog_native::{flags, preferences::preferences, store::Store, views::Shell};

pub fn draw(
    cx: &mut HeadlessAppContext,
    window: WindowHandle<Shell>,
    picture: impl Fn(&mut HeadlessAppContext, &str),
) {
    setup(cx, window, picture);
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
