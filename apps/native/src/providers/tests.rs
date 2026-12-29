use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use gpui::{Entity, TestAppContext};
use regex::Regex;
use serde_json::json;

use super::{
    Kind, Provider, Providers, ProvidersEvent, Setup, install, provider, providers,
    testing::{FakeProvider, FakeVault, serve_provider},
};
use crate::store::{self, Settings, Store};

struct Open<'a> {
    _folder: tempfile::TempDir,
    store: Store,
    vault: FakeVault,
    providers: Entity<Providers>,
    connected: Arc<Mutex<Vec<&'static str>>>,
    cx: &'a mut TestAppContext,
}

fn open(cx: &mut TestAppContext) -> Open<'_> {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(folder.path()).unwrap();
    cx.executor().allow_parking();
    let vault = FakeVault::default();
    let connected = Arc::<Mutex<Vec<_>>>::default();
    let providers = cx.update(|cx| {
        cx.set_global(store.clone());
        install(Arc::new(vault.clone()), cx);
        let providers = providers(cx);
        let connected = connected.clone();
        cx.subscribe(&providers, move |_, event, _| {
            if let ProvidersEvent::Connected(_, id) = event {
                connected.lock().unwrap().push(*id);
            }
        })
        .detach();
        providers
    });
    let mut open = Open {
        _folder: folder,
        store,
        vault,
        providers,
        connected,
        cx,
    };
    open.until("the settings", |it| {
        it.cx
            .update(|cx| it.providers.read(cx).loaded(cx).then_some(()))
    });
    open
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

    fn type_in(&mut self, kind: Kind, id: &str, address: &str, key: &str) {
        let provider = provider(kind, id).unwrap();
        self.providers.update(self.cx, |providers, cx| {
            providers.look(kind, provider, cx);
            providers.typed(kind, provider, address.into(), key.into(), cx);
        });
    }

    fn problem(&mut self, kind: Kind, id: &'static str) -> String {
        self.until("a problem", |it| {
            it.providers.read_with(it.cx, |providers, _| {
                let connection = providers.connection(kind, id)?;
                connection.problem.clone().map(String::from)
            })
        })
    }

    fn settings(&self) -> Settings {
        self.store
            .block_on(|db| async move { Settings::load(&db).await })
            .unwrap()
    }
}

fn openai() -> FakeProvider {
    let models = ["gpt-5.6", "gpt-4o-transcribe"].map(|id| json!({ "id": id }));
    serve_provider("right", json!({ "data": models })).unwrap()
}

#[gpui::test]
fn a_key_that_works_is_saved_and_its_models_listed(cx: &mut TestAppContext) {
    let mut open = open(cx);
    let server = openai();
    let address = format!("{}/chat/completions", server.address);
    open.type_in(Kind::Text, "openai", &address, " right ");
    let listed = open.until("the models", |it| {
        it.providers.read_with(it.cx, |providers, _| {
            let connection = providers.connection(Kind::Text, "openai")?;
            assert_eq!(connection.problem, None);
            connection.models.clone()
        })
    });
    let good = listed.iter().filter(|model| model.reasons.is_empty());
    assert_eq!(good.map(|it| &*it.id).collect::<Vec<_>>(), ["gpt-5.6"]);
    assert_eq!(open.vault.keys()["llm:openai"], "right");
    let saved = open.settings();
    let row = saved.provider("llm", "openai").unwrap();
    // Without the end of the request, and never with the key.
    assert_eq!(row["base_url"], server.address);
    assert_eq!(row["api_key"], "");
    assert_eq!(*open.connected.lock().unwrap(), ["openai"]);
    // It isn't where OpenAI is, so it had to refuse a wrong key first.
    let asked = server.asked.lock().unwrap().clone();
    assert!(asked.iter().any(|(_, right)| !right), "{asked:?}");
}

#[gpui::test]
fn a_key_that_is_refused_is_not_saved(cx: &mut TestAppContext) {
    let mut open = open(cx);
    let server = openai();
    open.type_in(Kind::Text, "openai", &server.address, "wrong");
    let why = open.problem(Kind::Text, "openai");
    assert!(why.starts_with("The provider rejected this key"), "{why}");
    let any = serve_provider("", json!({ "data": [] })).unwrap();
    open.type_in(Kind::Text, "openai", &any.address, "right");
    let why = open.problem(Kind::Text, "openai");
    assert!(
        why.contains("doesn’t support API key verification"),
        "{why}"
    );
    assert!(open.vault.keys().is_empty());
    assert_eq!(open.settings().provider("llm", "openai"), None);
    assert!(open.connected.lock().unwrap().is_empty());
}

#[gpui::test]
fn a_provider_that_is_forgotten_stops_being_used(cx: &mut TestAppContext) {
    let mut open = open(cx);
    let server = serve_provider("right", json!({ "projects": [] })).unwrap();
    open.type_in(Kind::Speech, "deepgram", &server.address, "right");
    let ready = |it: &mut Open| {
        it.providers.read_with(it.cx, |providers, _| {
            providers.setup(Kind::Speech, provider(Kind::Speech, "deepgram").unwrap())
        })
    };
    open.until("the key", |it| (ready(it) == Setup::Ready).then_some(()));
    open.store.block_on(|db| async move {
        for (name, value) in [
            ("current_stt_provider", "deepgram"),
            ("current_stt_model", "nova-3"),
            ("dictation_stt_provider", "openai"),
        ] {
            store::set_setting(&db, name, value.into()).await.unwrap();
        }
    });
    open.until("the choice", |it| {
        it.cx.update(|cx| {
            let settings = it.providers.read(cx).settings(cx);
            (settings.text("dictation_stt_provider") == "openai").then_some(())
        })
    });
    let deepgram = provider(Kind::Speech, "deepgram").unwrap();
    open.providers.update(open.cx, |providers, cx| {
        providers.reset(Kind::Speech, deepgram, cx);
    });
    open.until("the end", |it| {
        matches!(ready(it), Setup::Missing { key: true, .. }).then_some(())
    });
    assert!(open.vault.keys().is_empty());
    let settings = open.settings();
    assert_eq!(settings.provider("stt", "deepgram"), None);
    assert_eq!(settings.text("current_stt_provider"), "");
    assert_eq!(settings.text("dictation_stt_provider"), "openai");
}

/// The id, the name and the address of each provider of the current app.
fn providers_of(source: &str) -> Vec<(String, String, String)> {
    let start = Regex::new(r#"(?m)^    id: "(\w+)","#).unwrap();
    let name = Regex::new(r#"displayName: "([^"]+)""#).unwrap();
    let address = Regex::new(r#"baseUrl:\s*"([^"]*)""#).unwrap();
    let starts: Vec<_> = start.captures_iter(source).collect();
    let entries = starts.iter().enumerate().map(|(at, id)| {
        let from = id.get(0).unwrap().end();
        let next = starts
            .get(at + 1)
            .map_or(source.len(), |next| next.get(0).unwrap().start());
        let entry = &source[from..next];
        let first = |pattern: &Regex| {
            let found = pattern.captures(entry);
            found.map_or(String::new(), |found| found[1].to_owned())
        };
        (id[1].to_owned(), first(&name), first(&address))
    });
    entries.collect()
}

#[test]
fn the_providers_are_the_ones_of_the_current_app() {
    // What signs in is only in the current app.
    const ELSEWHERE: &[&str] = &[
        "antigravity",
        "apple_foundation",
        "chatgpt",
        "claude",
        "github_copilot",
        "grok",
    ];
    for (kind, source) in [
        (
            Kind::Speech,
            include_str!("../../../desktop/src/settings/ai/stt/shared.tsx"),
        ),
        (
            Kind::Text,
            include_str!("../../../desktop/src/settings/ai/llm/shared.tsx"),
        ),
    ] {
        let current = providers_of(source);
        assert!(current.len() > 30);
        for (id, name, address) in &current {
            if kind == Kind::Text && ELSEWHERE.contains(&&**id) {
                assert!(provider(kind, id).is_none());
                continue;
            }
            let ours: &Provider = provider(kind, id).unwrap_or_else(|| panic!("no {id}"));
            assert_eq!(ours.name, name);
            assert_eq!(ours.address(kind).unwrap_or_default(), address, "{id}");
        }
        let known = |id: &str| current.iter().any(|(current, ..)| current == id);
        assert!(kind.providers().iter().all(|it| known(it.id)));
    }
}
