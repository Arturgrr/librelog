use std::{
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

use gpui::TestAppContext;
use serde_json::{Value, json};

use super::{agents, install, testing::FakeOutside};
use crate::{
    annotate,
    audio::testing::{Answer, FakeSound, serve_model, serve_speech},
    dictation::{self, testing::FakeDesktop},
    hooks,
    models::{
        self, Model,
        testing::{FakeComputer, SPEECH, heard_here},
    },
    preferences::preferences,
    recorder::{self, Phase, recorder},
    store::{self, Store},
    transcriber,
};

struct Open<'a> {
    folder: tempfile::TempDir,
    store: Store,
    outside: FakeOutside,
    screen: annotate::testing::FakeOutside,
    cx: &'a mut TestAppContext,
}

fn free_port() -> u16 {
    let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    socket.local_addr().unwrap().port()
}

fn set(store: &Store, settings: Vec<(&'static str, Value)>) {
    let settings = settings.into_iter().map(|(key, it)| (key.to_owned(), it));
    let settings: Vec<_> = settings.collect();
    store
        .block_on(|db| async move { store::set_settings(&db, settings).await })
        .unwrap();
}

/// A computer with a model that hears these words, and the local API on.
fn open<'a>(
    heard: &str,
    mut settings: Vec<(&'static str, Value)>,
    cx: &'a mut TestAppContext,
) -> Open<'a> {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(folder.path()).unwrap();
    cx.executor().allow_parking();
    let computer = FakeComputer::default();
    {
        let mut shelf = computer.shelf();
        shelf.here.insert(Model::Speech(SPEECH));
        let heard = heard_here(heard);
        shelf.speech = Some(serve_speech(move || (200, heard.clone())).unwrap());
    }
    settings.extend([
        ("local_transcription_api_enabled", true.into()),
        ("local_transcription_api_port", free_port().into()),
        ("current_stt_provider", "gguf".into()),
        ("current_stt_model", SPEECH.cli_name().into()),
    ]);
    set(&store, settings);
    let (outside, screen) = (
        FakeOutside::default(),
        annotate::testing::FakeOutside::default(),
    );
    screen.records_in(folder.path().to_owned());
    cx.update(|cx| {
        let audio = Arc::new(FakeSound { works: true });
        let keys: store::Keys = Arc::new(|_| Ok(None));
        cx.set_global(store.clone());
        crate::preferences::install(cx).unwrap();
        models::install(computer.found(), cx).unwrap();
        recorder::install(audio.clone(), keys.clone(), cx).unwrap();
        transcriber::install(keys.clone(), cx).unwrap();
        hooks::install(cx);
        let desktop = FakeDesktop::default();
        let keyboard = desktop.clone();
        dictation::install(
            audio,
            keys.clone(),
            Arc::new(desktop),
            |_, messages| keyboard.keyboard(messages),
            cx,
        )
        .unwrap();
        annotate::install(keys.clone(), |_, messages| screen.listen(messages), cx).unwrap();
        install(keys, Arc::new(outside.clone()), cx).unwrap();
    });
    let mut open = Open {
        folder,
        store,
        outside,
        screen,
        cx,
    };
    open.until("the API", |it| it.address());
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
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "waiting for {what}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Where the API is and what lets one in, as the CLI finds out.
    fn address(&self) -> Option<(String, String)> {
        let file = self.folder.path().join("transcription-api.json");
        let found: Value = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
        let text = |key: &str| Some(found[key].as_str()?.to_owned());
        Some((text("url")?, text("token")?))
    }

    /// Asks while the app goes on.
    fn ask(&mut self, path: &str, body: Option<Value>) -> (u16, Value) {
        let (url, token) = self.address().unwrap();
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let request = match body {
            Some(body) => client.post(format!("{url}{path}")).json(&body),
            None => client.get(format!("{url}{path}")),
        };
        self.answer(request.bearer_auth(token))
    }

    fn answer(&mut self, request: reqwest::RequestBuilder) -> (u16, Value) {
        let (sender, answered) = mpsc::channel();
        self.store.runtime().spawn(async move {
            let answer = request.send().await.unwrap();
            let status = answer.status().as_u16();
            let body = answer.text().await.unwrap();
            let _ = sender.send((status, serde_json::from_str(&body).unwrap_or_default()));
        });
        self.until("an answer", |_| answered.try_recv().ok())
    }

    fn note(&self, sensitive: bool) -> String {
        self.store
            .block_on(|db| async move {
                let id = store::create_note(&db, "").await?;
                sqlx::query("UPDATE sessions SET title = 'Plans', sensitive = ? WHERE id = ?")
                    .bind(sensitive)
                    .bind(&id)
                    .execute(db.pool())
                    .await?;
                anyhow::Ok(id)
            })
            .unwrap()
    }

    fn phase(&mut self) -> Phase {
        self.cx.update(|cx| recorder(cx).read(cx).phase())
    }
}

#[gpui::test]
fn the_api_is_there_only_while_it_is_on_and_only_for_who_has_its_token(cx: &mut TestAppContext) {
    let mut it = open("", vec![], cx);
    let (url, token) = it.address().unwrap();
    let kept = it.outside.computer().secrets["transcription-api-token"].clone();
    assert_eq!(kept, token);

    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let models = format!("{url}/v1/models");
    let (status, _) = it.answer(client.get(&models).bearer_auth("other"));
    assert_eq!(status, 401);
    let web = client.get(&models).header("Origin", "https://example.com");
    assert_eq!(it.answer(web.bearer_auth(&token)).0, 403);
    let (status, models) = it.ask("/v1/models", None);
    assert_eq!(status, 200);
    assert_eq!(models["data"][0]["id"], SPEECH.cli_name());

    let new = it.cx.update(|cx| {
        let agents = agents(cx).unwrap();
        agents.read(cx).new_token(super::Server::Api, cx)
    });
    let new = it.cx.foreground_executor().block_test(new).unwrap();
    assert_ne!(new, token);
    assert_eq!(it.address().unwrap().1, new);
    assert_eq!(it.ask("/v1/models", None).0, 200);

    it.cx.update(|cx| {
        preferences(cx).update(cx, |preferences, cx| {
            preferences.set([("local_transcription_api_enabled", false.into())], cx);
        });
    });
    it.until("the end of the API", |it| {
        it.address().is_none().then_some(())
    });
}

#[gpui::test]
fn a_text_is_processed_as_a_dictation(cx: &mut TestAppContext) {
    let model = serve_model(|_| Answer::Write("Hello there, Ana.".into())).unwrap();
    let settings = vec![
        ("current_llm_provider", "ollama".into()),
        ("current_llm_model", "llama".into()),
        (
            "ai_provider:llm:ollama",
            json!({ "type": "llm", "base_url": model }),
        ),
        (
            "personalization_dictionary_replacements",
            r#"[{"from":"anna","to":"Ana"}]"#.into(),
        ),
    ];
    let mut it = open("", settings, cx);
    let process = |processing: &str| {
        let text = "so um hello there anna";
        Some(json!({ "text": text, "processing": processing }))
    };
    let (status, rules) = it.ask("/v1/text/process", process("rules"));
    assert_eq!(status, 200, "{rules}");
    let text = rules["text"].as_str().unwrap();
    assert!(text.contains("Ana") && text.contains("hello"), "{rules}");
    let (_, clean) = it.ask("/v1/text/process", process("cleanup"));
    assert_eq!(clean["text"], "Hello there, Ana.", "{clean}");
}

#[gpui::test]
fn a_file_is_transcribed_with_the_model_of_this_computer(cx: &mut TestAppContext) {
    let mut it = open("hello from afar", vec![], cx);
    let (url, token) = it.address().unwrap();
    let voice = include_bytes!("../../../../crates/data/src/english_1/audio_part2_16000hz.wav");
    let body = {
        let mut body = Vec::new();
        let mut part = |head: &str, data: &[u8]| {
            body.extend_from_slice(format!("--mark\r\n{head}\r\n\r\n").as_bytes());
            body.extend_from_slice(data);
            body.extend_from_slice(b"\r\n");
        };
        part(
            "Content-Disposition: form-data; name=\"file\"; filename=\"a.wav\"",
            voice,
        );
        part("Content-Disposition: form-data; name=\"model\"", b"x");
        body.extend_from_slice(b"--mark--\r\n");
        body
    };
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let request = client
        .post(format!("{url}/v1/audio/transcriptions"))
        .bearer_auth(token)
        .header("Content-Type", "multipart/form-data; boundary=mark")
        .body(body);
    let (status, heard) = it.answer(request);
    assert_eq!(status, 200, "{heard}");
    assert_eq!(heard["text"], "hello from afar");
}

#[gpui::test]
fn a_meeting_is_recorded_for_who_asks_and_the_hooks_hear_of_it(cx: &mut TestAppContext) {
    let mut it = open("we met", vec![], cx);
    let log = it.folder.path().join("hooks.log");
    let hook = format!(
        "printf '%s %s\\n' \"$LIBRELOG_EVENT\" \"$LIBRELOG_MEETING_TITLE\" >> '{}'",
        log.display()
    );
    set(
        &it.store,
        vec![
            ("external_hooks_enabled", true.into()),
            ("hook_before_meeting", hook.into()),
        ],
    );
    let missing = it.ask("/v1/meeting/start", Some(json!({ "session_id": "none" })));
    assert_eq!(missing.0, 404, "{missing:?}");
    let note = it.note(false);
    let ask = json!({ "session_id": note, "from": "Codex" });
    let (status, started) = it.ask("/v1/meeting/start", Some(ask.clone()));
    assert_eq!(status, 200, "{started}");
    it.until("the recording", |it| {
        (it.phase() == Phase::Recording).then_some(())
    });
    assert_eq!(it.ask("/v1/meeting/start", Some(ask)).0, 409);
    let status = it.until("the status", |it| {
        let (_, status) = it.ask("/v1/meeting/status", None);
        (status["meeting"]["phase"] == "recording").then_some(status)
    });
    assert_eq!(status["meeting"]["sessionId"], *note, "{status}");
    let (_, muted) = it.ask("/v1/meeting/mute", Some(json!({})));
    assert_eq!(muted["changed"], true, "{muted}");
    let (_, again) = it.ask("/v1/meeting/mute", Some(json!({})));
    assert_eq!(again["changed"], false);
    it.ask("/v1/meeting/stop", Some(json!({})));
    it.until("the end", |it| (it.phase() == Phase::Idle).then_some(()));
    let heard = it.until("the hook", |_| std::fs::read_to_string(&log).ok());
    assert_eq!(heard, "before_meeting Plans\n");
}

#[gpui::test]
fn no_sound_of_a_sensitive_note_leaves(cx: &mut TestAppContext) {
    let mut it = open("", vec![], cx);
    let clips = json!({ "clips": [{ "start_ms": 0, "end_ms": 500 }] });
    let mut code = |sensitive: bool| {
        let note = it.note(sensitive);
        let path = format!("/v1/meetings/{note}/clips");
        let (status, answer) = it.ask(&path, Some(clips.clone()));
        (status, answer["error"]["code"].clone())
    };
    let (sensitive, open) = (code(true), code(false));
    assert_eq!(sensitive.0, 404);
    assert_ne!(sensitive.1, open.1);
}

#[gpui::test]
fn what_another_program_changes_is_read_again(cx: &mut TestAppContext) {
    let mut it = open("", vec![], cx);
    let mut changes = it.store.changes();
    it.ask("/v1/data/changed", Some(json!({ "tables": ["sessions"] })));
    let tables = it.until("the change", |_| changes.try_recv().ok());
    assert!(tables.contains("sessions"));
}

#[gpui::test]
fn dictation_that_is_off_says_so(cx: &mut TestAppContext) {
    let mut it = open("", vec![], cx);
    let (status, off) = it.ask("/v1/dictation/start", Some(json!({})));
    assert_ne!(status, 200);
    assert!(off.to_string().contains("dictation_off"), "{off}");
    let (status, state) = it.ask("/v1/dictation/status", None);
    assert_eq!(status, 200);
    assert!(state.to_string().contains("\"enabled\":false"), "{state}");
}

#[gpui::test]
fn an_agent_asks_to_be_shown_something(cx: &mut TestAppContext) {
    let settings = vec![("annotate_enabled", true.into())];
    let mut it = open("this button", settings, cx);
    it.until("the settings", |it| {
        (!it.screen.desk().kept.is_empty()).then_some(())
    });
    let asked = Arc::new(Mutex::new(0));
    let ask = |it: &mut Open| {
        *asked.lock().unwrap() += 1;
        let ask = json!({ "message": "Show me the bug", "from": "Codex" });
        let (status, request) = it.ask("/v1/annotations/requests", Some(ask));
        assert!(status < 300, "{request}");
        it.until("the question", |it| {
            it.cx.update(|cx| {
                let agents = agents(cx).unwrap();
                agents.read(cx).asked().cloned()
            })
        })
    };
    let state = |it: &mut Open, id: &str| {
        let (_, state) = it.ask(&format!("/v1/annotations/requests/{id}"), None);
        state["request"]["state"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    };
    let first = ask(&mut it);
    assert_eq!(first.message, "Show me the bug");
    assert_eq!(state(&mut it, &first.id), "asked");
    let decline = |cx: &mut gpui::App| {
        let agents = agents(cx).unwrap();
        agents.update(cx, |agents, cx| agents.decline(first.id.clone(), cx));
    };
    it.cx.update(decline);
    assert_eq!(state(&mut it, &first.id), "declined");
    assert!(
        it.cx
            .update(|cx| agents(cx).unwrap().read(cx).asked().is_none())
    );

    let second = ask(&mut it);
    it.cx.update(|cx| {
        agents(cx)
            .unwrap()
            .update(cx, |agents, cx| agents.show_it(cx))
    });
    it.until("it to record", |it| {
        (state(it, &second.id) == "recording").then_some(())
    });
    it.cx.update(|cx| {
        annotate::annotate(cx).update(cx, |annotate, cx| annotate.toggle(cx));
    });
    it.until("it to be ready", |it| {
        (state(it, &second.id) == "done").then_some(())
    });
}

/// Stands for the CLI: says where it is and waits.
#[cfg(unix)]
#[gpui::test]
fn the_mcp_server_runs_with_a_token_of_its_own(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;
    let mut it = open("", vec![], cx);
    let cli = it.folder.path().join("cli");
    let log = it.folder.path().join("asked");
    let script = format!(
        "#!/bin/sh\necho \"$LIBRELOG_MCP_TOKEN $*\" > '{}'\necho '{{\"url\":\"http://127.0.0.1:1/mcp\"}}'\ncat > /dev/null\n",
        log.display()
    );
    std::fs::write(&cli, script).unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
    let turn = |it: &mut Open, on: bool| {
        it.cx.update(|cx| {
            preferences(cx).update(cx, |it, cx| it.set([("mcp_http_enabled", on.into())], cx));
        });
    };
    let status = |it: &mut Open| {
        it.cx
            .update(|cx| agents(cx).unwrap().read(cx).mcp().cloned())
    };
    turn(&mut it, true);
    let without = it.until("an error", |it| status(it)?.error);
    assert!(without.contains("not included"));
    turn(&mut it, false);
    it.outside.computer().cli = Some(cli);
    turn(&mut it, true);
    let url = it.until("the server", |it| status(it)?.url);
    assert_eq!(url, "http://127.0.0.1:1/mcp");
    let asked = std::fs::read_to_string(&log).unwrap();
    let token = it.outside.computer().secrets["mcp-http-token"].clone();
    assert!(asked.starts_with(&token) && asked.contains("--port 47821"));
    assert!(asked.contains("app.db"));
    assert_ne!(Some(token), it.address().map(|(_, token)| token));
    turn(&mut it, false);
    it.until("its end", |it| (!status(it)?.running).then_some(()));
}
