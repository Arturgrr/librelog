use std::{
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, Instant},
};

use gpui::{
    AnyView, AppContext as _, Context, Modifiers, Render, TestAppContext, VisualTestContext,
    Window, div, prelude::*, px, size,
};
use serde_json::{Value, json};

use super::{IntelligencePage, OtherModelsPage, TranscriptionPage};
use crate::{
    audio::testing::FakeSound,
    models::{
        self, Model,
        testing::{FakeComputer, SPEECH, TEXT, serve_files},
    },
    providers::{
        self,
        testing::{FakeVault, serve_provider},
    },
    recorder,
    store::{self, Keys, Settings, Store},
    transcriber,
    ui::theme::load_fonts,
    views::bind_keys,
};

struct Page(AnyView);

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.0.clone())
    }
}

struct Open<'a> {
    _folder: tempfile::TempDir,
    store: Store,
    computer: FakeComputer,
    vault: FakeVault,
    cx: &'a mut VisualTestContext,
}

fn open<'a, V: Render>(
    settings: &[(&str, Value)],
    page: impl FnOnce(&mut Context<V>) -> V,
    cx: &'a mut TestAppContext,
) -> Open<'a> {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(folder.path()).unwrap();
    store.block_on(|db| async move {
        for (name, value) in settings {
            store::set_setting(&db, name, value.clone()).await.unwrap();
        }
        // Nothing of the real computer is asked.
        for id in ["ollama", "lmstudio", "unsloth"] {
            let row = json!({ "base_url": "http://127.0.0.1:9/v1", "api_key": "" });
            let name = format!("ai_provider:llm:{id}");
            store::set_setting(&db, &name, row).await.unwrap();
        }
    });
    cx.executor().allow_parking();
    let computer = FakeComputer::default();
    let (files, sha256) = serve_files(vec![7; 1 << 20], Arc::new(AtomicBool::new(true))).unwrap();
    computer.shelf().files = files;
    computer.shelf().sha256 = sha256;
    let vault = FakeVault::default();
    if settings
        .iter()
        .any(|(name, _)| *name == "ai_provider:llm:openai")
    {
        vault.keys().insert("llm:openai".into(), "right".into());
    }
    cx.update(|cx| {
        load_fonts(cx).unwrap();
        bind_keys(cx);
        cx.set_global(store.clone());
        let keys: Keys = Arc::new(|_| Ok(None));
        models::install(computer.found(), cx).unwrap();
        crate::preferences::install(cx).unwrap();
        recorder::install(Arc::new(FakeSound { works: true }), keys.clone(), cx).unwrap();
        transcriber::install(keys, cx).unwrap();
        providers::install(Arc::new(vault.clone()), cx);
    });
    let (_, cx) = cx.add_window_view(|_, cx: &mut Context<Page>| {
        let page = cx.new(page);
        Page(page.into())
    });
    // All of it is in view.
    cx.simulate_resize(size(px(1000.), px(20_000.)));
    Open {
        _folder: folder,
        store,
        computer,
        vault,
        cx,
    }
}

impl Open<'_> {
    fn until<T>(&mut self, what: &str, mut check: impl FnMut(&mut Self) -> Option<T>) -> T {
        let start = Instant::now();
        loop {
            self.cx.executor().advance_clock(Duration::from_millis(100));
            self.cx.run_until_parked();
            if let Some(value) = check(self) {
                return value;
            }
            let waited = start.elapsed();
            assert!(waited < Duration::from_secs(20), "waiting for {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn click(&mut self, id: &'static str) {
        let (mut last, mut still) = (None, 0);
        // What was just stored can still move the rows.
        let at = self.until(id, |it| {
            let now = it.cx.debug_bounds(id);
            still = if now.is_some() && last == now {
                still + 1
            } else {
                0
            };
            last = now;
            now.filter(|_| still > 10)
        });
        self.cx.simulate_click(at.center(), Modifiers::default());
    }

    /// Waits until the settings have these values and the page shows them.
    fn chose(&mut self, wanted: &[(&str, &str)]) {
        self.until(&format!("{wanted:?}"), |it| {
            let stored = it.settings();
            let shown = it.cx.update(|_, cx| {
                let providers = providers::providers(cx);
                providers.read(cx).settings(cx)
            });
            let same = |(name, value): &(&str, &str)| {
                stored.text(name) == *value && shown.text(name) == *value
            };
            wanted.iter().all(same).then_some(())
        });
        self.cx.run_until_parked();
    }

    fn settings(&self) -> Settings {
        self.store
            .block_on(|db| async move { Settings::load(&db).await })
            .unwrap()
    }

    fn type_in(&mut self, id: &'static str, text: &str) {
        self.click(id);
        self.cx.simulate_input(text);
    }
}

#[gpui::test]
fn a_provider_is_connected_and_becomes_the_one_in_use(cx: &mut TestAppContext) {
    let server = serve_provider("right", json!({ "projects": [] })).unwrap();
    let mut open = open(&[], TranscriptionPage::new, cx);
    open.click("provider-deepgram");
    open.click("advanced");
    open.until("the address", |it| it.cx.debug_bounds("provider-address"));
    open.click("provider-address");
    open.cx.simulate_keystrokes("ctrl-a");
    open.cx.simulate_input(&server.address);
    open.type_in("provider-key", "wrong");
    open.until("the refusal", |_| {
        let asked = server.asked.lock().unwrap();
        (!asked.is_empty()).then_some(())
    });
    assert!(open.vault.keys().is_empty());
    open.click("provider-key");
    open.cx.simulate_keystrokes("ctrl-a");
    open.cx.simulate_input("right");
    open.until("the key", |it| {
        (it.vault.keys().get("stt:deepgram")? == "right").then_some(())
    });
    // Nothing was in use, so it is now.
    open.chose(&[("current_stt_provider", "deepgram")]);
    // Dictation gets a model of its own.
    open.click("for-dictation");
    open.click("model-nova-3-medical");
    open.chose(&[
        ("dictation_stt_provider", "deepgram"),
        ("dictation_stt_model", "nova-3-medical"),
    ]);
    open.click("same-as-notes");
    open.chose(&[("dictation_stt_provider", ""), ("dictation_stt_model", "")]);
}

#[gpui::test]
fn a_speech_model_is_downloaded_used_and_deleted(cx: &mut TestAppContext) {
    let mut open = open(&[], TranscriptionPage::new, cx);
    open.click("provider-gguf");
    open.click("download-gguf-whisper-tiny");
    open.chose(&[
        ("current_stt_provider", "gguf"),
        ("current_stt_model", "gguf-whisper-tiny"),
    ]);
    open.click("delete-gguf-whisper-tiny");
    open.until("the question", |it| it.cx.debug_bounds("dialog"));
    assert!(open.computer.shelf().here.contains(&Model::Speech(SPEECH)));
    open.click("dialog-confirm");
    open.until("the end", |it| {
        (!it.computer.shelf().here.contains(&Model::Speech(SPEECH))).then_some(())
    });
}

#[gpui::test]
fn a_model_of_the_current_app_is_used_and_never_deleted(cx: &mut TestAppContext) {
    let mut open = open(&[], IntelligencePage::new, cx);
    open.computer.shelf().here.insert(Model::Text(TEXT));
    open.computer.shelf().shared.insert(Model::Text(TEXT));
    open.cx.update(|_, cx| {
        let models = models::models(cx);
        models.update(cx, |models, cx| models.reload(cx));
    });
    open.click("provider-builtin");
    open.until("the model", |it| {
        it.cx
            .debug_bounds("download-qwen3-4b")
            .is_none()
            .then_some(())
    });
    open.click("model-qwen3-4b");
    open.chose(&[
        ("current_llm_provider", "builtin"),
        ("current_llm_model", "qwen3-4b"),
    ]);
    assert!(open.cx.debug_bounds("delete-qwen3-4b").is_none());
}

#[gpui::test]
fn the_model_that_writes_is_chosen_with_its_limits(cx: &mut TestAppContext) {
    let models = ["gpt-5.6", "gpt-5.5"].map(|id| json!({ "id": id }));
    let server = serve_provider("right", json!({ "data": models })).unwrap();
    let address = json!({ "base_url": server.address, "api_key": "" });
    let mut open = open(
        &[
            // Or the real one would be asked.
            ("ai_provider:llm:openai", address),
            ("current_llm_provider", "openai".into()),
            ("current_llm_model", "gpt-5.6".into()),
        ],
        IntelligencePage::new,
        cx,
    );
    open.vault
        .keys()
        .insert("llm:openai".into(), "right".into());
    open.click("model-gpt-5.5");
    open.chose(&[("current_llm_model", "gpt-5.5")]);
    open.click("effort-high");
    open.chose(&[("current_llm_reasoning_effort", "high")]);
    // The model in use was asked for a word.
    open.until("the greeting", |_| {
        let asked = server.asked.lock().unwrap();
        asked
            .iter()
            .any(|(path, right)| path.ends_with("/responses") && *right)
            .then_some(())
    });
    open.click("limits");
    open.type_in("temperature", "9");
    open.click("save-limits");
    assert_eq!(open.settings().text("llm_model_parameters"), "{}");
    open.click("temperature");
    open.cx.simulate_keystrokes("ctrl-a");
    open.cx.simulate_input("0.5");
    open.click("save-limits");
    open.chose(&[(
        "llm_model_parameters",
        r#"{"openai:gpt-5.5":{"temperature":0.5}}"#,
    )]);
    open.type_in("unlisted", "gpt-next");
    open.click("use-model");
    open.chose(&[
        ("current_llm_model", "gpt-next"),
        ("current_llm_reasoning_effort", "default"),
    ]);
}

#[gpui::test]
fn the_small_models_are_turned_on(cx: &mut TestAppContext) {
    let mut open = open(&[], OtherModelsPage::new, cx);
    open.click("meeting_noise_cleanup");
    open.until("the setting", |it| {
        it.settings().is_on("meeting_noise_cleanup").then_some(())
    });
}
