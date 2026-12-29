//! The pages that choose the models, each alone in a window.

use std::{
    path::Path,
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

use gpui::{
    AnyView, App, AppContext as _, Context, HeadlessAppContext, Render, Window, div, prelude::*,
    px, size,
};
use librelog_native::{
    models::{
        self, For, Model,
        testing::{FakeComputer, SPEECH, TEXT, serve_files},
    },
    providers::{
        self,
        testing::{FakeVault, serve_provider},
    },
    store::{Store, set_setting},
    ui::theme::{Appearance, SANS, theme},
    views::settings::ai::{IntelligencePage, OtherModelsPage, TranscriptionPage},
};
use serde_json::json;

use super::{capture, click, settle};

const SPEECH_NAME: &str = "gguf-whisper-tiny";

/// The settings' column.
struct Column(AnyView);

impl Render for Column {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("column")
            .size_full()
            .overflow_y_scroll()
            .p_8()
            .font_family(SANS)
            .bg(theme(window).bg_base)
            .child(self.0.clone())
    }
}

pub fn install(cx: &mut App) {
    let computer = FakeComputer::default();
    // It stops half way.
    let (files, sha256) = serve_files(vec![7; 1 << 20], Arc::new(AtomicBool::new(false))).unwrap();
    {
        let mut shelf = computer.shelf();
        shelf.files = files;
        shelf.sha256 = sha256;
        shelf.here.insert(Model::Speech(SPEECH));
        shelf.here.insert(Model::Text(TEXT));
        shelf.shared.insert(Model::Text(TEXT));
    }
    models::install(computer.found(), cx).unwrap();
    let vault = FakeVault::default();
    let names = ["gpt-5.6", "gpt-5.5", "gpt-5.4-mini", "gpt-4o", "whisper-1"];
    let models = names.map(|id| json!({ "id": id }));
    let text = serve_provider("key", json!({ "data": models })).unwrap();
    let speech = serve_provider("key", json!({ "projects": [] })).unwrap();
    for name in ["llm:openai", "stt:deepgram"] {
        vault.keys().insert(name.into(), "key".into());
    }
    providers::install(Arc::new(vault), cx);
    let nowhere = json!({ "base_url": "http://127.0.0.1:9/v1", "api_key": "" });
    let store = cx.global::<Store>().clone();
    store
        .block_on(|db| async move {
            for (provider, address) in [("llm:openai", text), ("stt:deepgram", speech)] {
                let row = json!({ "base_url": address.address, "api_key": "" });
                set_setting(&db, &format!("ai_provider:{provider}"), row).await?;
            }
            for provider in ["ollama", "lmstudio", "unsloth"] {
                let row = nowhere.clone();
                set_setting(&db, &format!("ai_provider:llm:{provider}"), row).await?;
            }
            anyhow::Ok(())
        })
        .unwrap();
}

fn choose(cx: &mut HeadlessAppContext, settings: &[(&'static str, &'static str)]) {
    let store = cx.update(|cx| cx.global::<Store>().clone());
    let settings = settings.to_vec();
    store
        .block_on(|db| async move {
            for (name, value) in settings {
                set_setting(&db, name, value.into()).await?;
            }
            anyhow::Ok(())
        })
        .unwrap();
}

pub fn pages(cx: &mut HeadlessAppContext, appearance: Appearance, out: &Path) {
    let picture = |cx: &mut HeadlessAppContext, window: gpui::WindowHandle<Column>, name: &str| {
        for _ in 0..3 {
            std::thread::sleep(Duration::from_millis(300));
            settle(cx);
        }
        let name = format!("ai-{name}-{}.png", appearance.name());
        capture(cx, window, &out.join(name));
    };
    let open = |cx: &mut HeadlessAppContext, page: fn(&mut App) -> AnyView| {
        cx.open_window(size(px(960.), px(1500.)), |_, cx| {
            let page = page(cx);
            cx.new(|_| Column(page))
        })
        .unwrap()
    };
    choose(
        cx,
        &[
            ("current_stt_provider", "gguf"),
            ("current_stt_model", SPEECH_NAME),
            ("dictation_stt_provider", "deepgram"),
            ("dictation_stt_model", "nova-3-general"),
            ("current_llm_provider", "openai"),
            ("current_llm_model", "gpt-5.6"),
        ],
    );
    let transcription = |cx: &mut App| cx.new(TranscriptionPage::new).into();
    let window = open(cx, transcription);
    settle(cx);
    cx.update(|cx| {
        let models = models::models(cx);
        let next = models.read(cx).catalog().speech[1].info.key.clone();
        models.update(cx, |models, cx| {
            models.download(Model::Speech(next), For::Notes, cx);
        });
    });
    picture(cx, window, "transcription");
    // Dictation, which uses a provider.
    click(cx, window, 480., 165.);
    picture(cx, window, "transcription-provider");
    let window = open(cx, |cx| cx.new(IntelligencePage::new).into());
    picture(cx, window, "intelligence");
    choose(
        cx,
        &[
            ("current_llm_provider", "builtin"),
            ("current_llm_model", "qwen3-4b"),
        ],
    );
    picture(cx, window, "intelligence-here");
    let window = open(cx, |cx| cx.new(OtherModelsPage::new).into());
    picture(cx, window, "other");
    choose(
        cx,
        &[
            ("current_stt_provider", "openai_compatible"),
            ("current_stt_model", "whisper"),
            ("dictation_stt_provider", ""),
            ("dictation_stt_model", ""),
            ("current_llm_provider", ""),
            ("current_llm_model", "tiny"),
        ],
    );
}
