use std::{
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};

use gpui::{HeadlessAppContext, WindowHandle};
use librelog_native::{
    preferences::preferences,
    providers::{
        self,
        testing::{FakeVault, serve_pull},
    },
    subscriptions::{
        self, Standing,
        testing::{FakePrograms, serve_sign_in},
    },
    ui::theme::Appearance,
    views::{
        Shell,
        settings::{Page, open_settings},
    },
};

use serde_json::json;

use super::{capture, click, press, scroll, settle};

/// The pages of the models with what signs in.
pub fn pages(
    cx: &mut HeadlessAppContext,
    window: WindowHandle<Shell>,
    appearance: Appearance,
    out: &Path,
) {
    let picture = |cx: &mut HeadlessAppContext, name: &str| {
        settle(cx);
        let path = out.join(format!("{name}-{}.png", appearance.name()));
        capture(cx, window, &path);
    };
    let sign_in = serve_sign_in().unwrap();
    cx.update(|cx| {
        let programs = FakePrograms::new(Standing::SignedOut);
        subscriptions::install(sign_in.world(programs), cx);
        providers::install(Arc::new(FakeVault::default()), cx);
        open_settings(Page::Intelligence, None, cx);
    });
    picture(cx, "models");
    // Only the subscriptions, with the device code of Copilot.
    click(cx, window, 745., 360.);
    settle(cx);
    click(cx, window, 700., 585.);
    settle(cx);
    scroll(cx, window, 800., 600., -3000.);
    picture(cx, "models-plans");
    click(cx, window, 584., 606.);
    picture(cx, "models-connect");
    press(cx, window, "escape");
    click(cx, window, 700., 448.);
    settle(cx);
    scroll(cx, window, 800., 600., -3000.);
    picture(cx, "models-antigravity");
    // The comparison, and what Ollama downloads.
    let pull = serve_pull(Arc::new(AtomicBool::new(false))).unwrap();
    let ollama = json!({ "base_url": pull, "api_key": "" });
    let settings = [
        ("ai_provider:llm:ollama", ollama),
        ("current_llm_provider", "ollama".into()),
        ("current_llm_model", "llama3.2:3b".into()),
        ("current_stt_provider", "gguf".into()),
        ("current_stt_model", "gguf-parakeet-tdt-0.6b-v3".into()),
        ("local_stt_speed_test", true.into()),
    ];
    cx.update(|cx| {
        preferences(cx).update(cx, |it, cx| it.set(settings, cx));
        open_settings(Page::Notes, None, cx);
    });
    settle(cx);
    cx.update(|cx| open_settings(Page::Intelligence, None, cx));
    settle(cx);
    cx.update(|cx| {
        providers::providers(cx).update(cx, |it, cx| it.pull("qwen3:4b".into(), cx));
    });
    scroll(cx, window, 1000., 600., -900.);
    picture(cx, "models-pull");
    cx.update(|cx| open_settings(Page::Transcription, None, cx));
    settle(cx);
    settle(cx);
    scroll(cx, window, 900., 650., -1500.);
    picture(cx, "models-compare");
    scroll(cx, window, 900., 650., -9000.);
    picture(cx, "models-speed");
}
