use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use gpui::{Entity, TestAppContext};

use super::{
    For, Model, Models, ModelsEvent, install, models, models_of_current_apps,
    testing::{FakeComputer, SPEECH, TEXT, serve_files},
};
use crate::store::{self, Store};

struct Open<'a> {
    _folder: tempfile::TempDir,
    store: Store,
    computer: FakeComputer,
    models: Entity<Models>,
    /// Lets the second half of each file go.
    gate: Arc<AtomicBool>,
    events: Arc<std::sync::Mutex<Vec<String>>>,
    cx: &'a mut TestAppContext,
}

fn open<'a>(settings: &[(&str, serde_json::Value)], cx: &'a mut TestAppContext) -> Open<'a> {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(folder.path()).unwrap();
    store.block_on(|db| async move {
        for (key, value) in settings {
            store::set_setting(&db, key, value.clone()).await.unwrap();
        }
    });
    cx.executor().allow_parking();
    let gate = Arc::new(AtomicBool::new(false));
    let (files, sha256) = serve_files(vec![7; 1 << 20], gate.clone()).unwrap();
    let computer = FakeComputer::default();
    computer.shelf().files = files;
    computer.shelf().sha256 = sha256;
    let events = Arc::<std::sync::Mutex<Vec<String>>>::default();
    let models = cx.update(|cx| {
        cx.set_global(store.clone());
        install(computer.found(), cx).unwrap();
        let events = events.clone();
        let models = models(cx);
        cx.subscribe(&models, move |models, event, cx| {
            let models = models.read(cx);
            events.lock().unwrap().push(match event {
                ModelsEvent::Downloaded(model) => format!("has {}", models.display_name(model)),
                ModelsEvent::Failed(model, _) => format!("lacks {}", models.display_name(model)),
            });
        })
        .detach();
        models
    });
    let mut open = Open {
        _folder: folder,
        store,
        computer,
        models,
        gate,
        events,
        cx,
    };
    open.until("the catalog", |it| it.read(|models| models.loaded()));
    open
}

impl Open<'_> {
    fn until(&mut self, what: &str, mut check: impl FnMut(&mut Self) -> bool) {
        let start = Instant::now();
        loop {
            self.cx.run_until_parked();
            if check(self) {
                return;
            }
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "waiting for {what}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn read<T>(&mut self, look: impl FnOnce(&Models) -> T) -> T {
        self.models.read_with(self.cx, |models, _| look(models))
    }

    fn download(&mut self, model: &Model, whose: For) {
        self.models.update(self.cx, |models, cx| {
            models.download(model.clone(), whose, cx);
        });
    }

    fn setting(&self, key: &str) -> String {
        let key = key.to_owned();
        let settings = self
            .store
            .block_on(|db| async move { store::Settings::load(&db).await });
        settings.unwrap().text(&key)
    }

    fn files(&self) -> Vec<String> {
        let folder = self.store.profile().join("models");
        std::fs::read_dir(folder)
            .into_iter()
            .flatten()
            .map(|file| file.unwrap().file_name().into_string().unwrap())
            .collect()
    }
}

#[gpui::test]
fn a_model_is_downloaded_and_becomes_the_chosen_one(cx: &mut TestAppContext) {
    let mut it = open(&[], cx);
    let speech = Model::Speech(SPEECH);
    it.download(&speech, For::Dictation);
    assert!(it.read(|models| models.is_wanted(&speech, For::Dictation)));
    it.until("some of it", |it| {
        it.read(|models| {
            models
                .progress(&speech)
                .is_some_and(|done| done > 0 && done < 100)
        })
    });
    assert!(it.setting("dictation_stt_model").is_empty());
    it.gate.store(true, Ordering::Relaxed);
    it.until("all of it", |it| it.read(|models| models.is_here(&speech)));
    assert_eq!(it.read(|models| models.progress(&speech)), None);
    it.until("the choice", |it| {
        it.setting("dictation_stt_model") == SPEECH.cli_name()
    });
    assert_eq!(it.setting("dictation_stt_provider"), "gguf");
    assert!(it.setting("current_stt_model").is_empty());

    let text = Model::Text(TEXT);
    it.download(&text, For::Notes);
    it.until("the text model", |it| {
        it.setting("current_llm_model") == "qwen3-4b"
    });
    assert_eq!(it.setting("current_llm_provider"), "builtin");
    it.until("both", |it| it.events.lock().unwrap().len() == 2);
    assert_eq!(
        *it.events.lock().unwrap(),
        ["has Whisper tiny", "has Qwen3 4B"]
    );

    let models = it.models.clone();
    models.update(it.cx, |models, cx| models.delete(speech.clone(), cx));
    it.until("it to go", |it| !it.read(|models| models.is_here(&speech)));
    it.until("its file to go", |it| it.files() == ["qwen3-4b"]);
}

#[gpui::test]
fn a_download_can_be_stopped_and_a_broken_file_is_not_kept(cx: &mut TestAppContext) {
    let mut it = open(&[], cx);
    let speech = Model::Speech(SPEECH);
    it.download(&speech, For::Notes);
    it.until("some of it", |it| {
        it.read(|models| models.progress(&speech).is_some_and(|done| done > 0))
    });
    let models = it.models.clone();
    models.update(it.cx, |models, cx| models.cancel(speech.clone(), cx));
    assert_eq!(it.read(|models| models.progress(&speech)), None);
    // The next piece tells the download that it was stopped.
    it.gate.store(true, Ordering::Relaxed);
    it.until("no files", |it| it.files().is_empty());
    assert!(it.events.lock().unwrap().is_empty());
    assert_eq!(it.read(|models| models.failure(&speech).cloned()), None);

    it.computer.shelf().sha256 = "0".repeat(64);
    it.download(&speech, For::Notes);
    it.until("the failure", |it| {
        it.read(|models| models.failure(&speech).is_some())
    });
    assert!(it.files().is_empty());
    assert_eq!(*it.events.lock().unwrap(), ["lacks Whisper tiny"]);
    assert!(!it.read(|models| models.is_wanted(&speech, For::Notes)));
    assert!(it.setting("current_stt_model").is_empty());
}

#[gpui::test]
fn the_model_follows_the_languages_and_the_engine_the_device(cx: &mut TestAppContext) {
    let base = "gguf-whisper-base";
    let mut it = open(
        &[
            ("current_stt_provider", "gguf".into()),
            ("current_stt_model", base.into()),
            ("stt_auto_model_per_language", true.into()),
            ("ai_language", "pt".into()),
        ],
        cx,
    );
    let turbo = anlg_local_stt_engine::GgufModel::WhisperLargeV3Turbo;
    let turbo = anlg_local_stt_engine::LocalModel::Gguf(turbo);
    it.computer.shelf().devices = vec![anlg_local_stt_engine::SttDevice {
        id: "gpu".into(),
        name: "GPU".into(),
        kind: anlg_local_stt_engine::SttDeviceKind::Gpu,
        backend: "vulkan".into(),
        failed: false,
    }];
    it.computer.shelf().here.insert(Model::Speech(turbo));
    let models = it.models.clone();
    models.update(it.cx, |models, cx| models.reload(cx));
    it.until("the better one", |it| {
        it.setting("current_stt_model") == "gguf-whisper-large-v3-turbo"
    });

    it.store.block_on(|db| async move {
        store::set_setting(&db, "local_stt_device", "cpu".into())
            .await
            .unwrap();
    });
    it.until("the engine to start again", |it| {
        it.computer.shelf().restarted == 1
    });
}

#[test]
fn the_models_of_the_current_app_are_found() {
    let folders = models_of_current_apps(std::path::Path::new("data"));
    for app in [
        "librelog",
        "com.arturgrr.librelog",
        "com.arturgrr.librelog.nightly",
    ] {
        assert!(folders.contains(&std::path::Path::new("data").join(app).join("models")));
    }
}
