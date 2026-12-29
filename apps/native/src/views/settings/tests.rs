use anlg_audio::{SpeakerSourceKind, SpeakerSourceOption};
use std::sync::{Arc, Mutex};

use anlg_dictation_sounds::SoundSet;
use anlg_meeting_detect::detect::InstalledApp;
use futures::{FutureExt as _, future::BoxFuture};
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use super::{
    AskedPlace, Computer, Found, Page, Place, SettingsView, ThisComputer, add_to_dictionary, index,
    open_settings,
    pages::{assistant::add_skill, dictation::set_prompt_shortcut, servers::import},
    record_shortcut,
    recorder::Slot,
    settings_link,
};
use crate::{
    assistant::{SavedPrompt, Skill, servers::testing::echo},
    hotkeys::{Kind, Recordable, RecordableKeys},
    store::{self, Settings, Store, set_setting},
    updates::{Place as Runs, Source},
    views::tests::{open, until},
};

/// What was asked of the keys and of the sounds of the computer.
#[derive(Clone, Default)]
struct FakeComputer(Arc<Mutex<Vec<String>>>);

impl FakeComputer {
    fn note(&self, what: impl Into<String>) {
        self.0.lock().unwrap().push(what.into());
    }

    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut self.0.lock().unwrap())
    }
}

impl Computer for FakeComputer {
    fn look(&self, _: Option<String>) -> BoxFuture<'static, Found> {
        async {
            Found {
                microphones: vec!["Desk".into(), "Headset".into()],
                speakers: vec!["Speakers".into()],
                apps: vec!["Editor".into()],
                sources: vec![SpeakerSourceOption {
                    kind: SpeakerSourceKind::App,
                    id: "com.example.call".into(),
                    name: "Call".into(),
                }],
                opened: Some(("Desk".into(), 2)),
            }
        }
        .boxed()
    }

    fn preview(&self, set: SoundSet, _: f32) {
        self.note(format!("{set:?}"));
    }

    fn installed(&self) -> BoxFuture<'static, Vec<InstalledApp>> {
        let app = |id: &str, name: &str| InstalledApp {
            id: id.into(),
            name: name.into(),
        };
        let apps = vec![app("obs", "OBS Studio"), app("zoom", "Zoom")];
        std::future::ready(apps).boxed()
    }
}

impl Recordable for FakeComputer {
    fn let_go(&self, on: bool) -> BoxFuture<'static, ()> {
        self.note(if on { "let go" } else { "taken back" });
        async {}.boxed()
    }

    fn check(&self, _: Kind, shortcut: &str) -> Result<(), String> {
        if shortcut.contains("KeyQ") {
            Err("Quits the app.".into())
        } else {
            Ok(())
        }
    }
}

fn stored(store: &Store, key: &str) -> Option<Value> {
    store
        .block_on(|db| async move { Settings::load(&db).await })
        .unwrap()
        .chosen(key)
}

pub(super) struct Opened<'a> {
    _folder: tempfile::TempDir,
    pub store: Store,
    pub view: Entity<SettingsView>,
    computer: FakeComputer,
    pub cx: &'a mut VisualTestContext,
}

pub(super) fn opened(cx: &mut TestAppContext) -> Opened<'_> {
    let (folder, store, shell, cx) = open(cx);
    let computer = FakeComputer::default();
    let fake = Arc::new(computer.clone());
    cx.update(|_, cx| {
        cx.set_global(ThisComputer(fake.clone()));
        cx.set_global(RecordableKeys(fake));
    });
    let view = shell.read_with(cx, |shell, _| shell.settings().clone());
    Opened {
        _folder: folder,
        store,
        view,
        computer,
        cx,
    }
}

impl Opened<'_> {
    pub fn go(&mut self, page: Page, row: Option<&str>) {
        self.cx.update(|_, cx| open_settings(page, row, cx));
        self.cx.run_until_parked();
    }

    /// Opens the page of a row and waits for it to be on the screen.
    pub fn go_to(&mut self, row: &str) {
        self.go(Page::General, Some(row));
        let view = self.view.clone();
        until(self.cx, row, |cx| {
            view.read_with(cx, |view, _| {
                view.lit.as_ref().is_some_and(|(lit, _)| lit == row)
            })
            .then_some(())
        });
        self.cx.update(|window, _| window.refresh());
        self.cx.run_until_parked();
    }

    pub fn click(&mut self, what: &str) {
        let bounds = self
            .cx
            .debug_bounds(Box::leak(what.to_owned().into_boxed_str()))
            .unwrap_or_else(|| panic!("{what} is not on the screen"));
        self.cx
            .simulate_click(bounds.center(), Modifiers::default());
        self.cx.run_until_parked();
    }

    pub fn wait_for(&mut self, key: &str, value: Value) {
        let store = self.store.clone();
        until(self.cx, key, |_| {
            (stored(&store, key).as_ref() == Some(&value)).then_some(())
        });
    }
}

#[gpui::test]
fn a_switch_is_stored_and_follows_what_changes_elsewhere(cx: &mut TestAppContext) {
    let mut it = opened(cx);
    it.go_to("faster-live-text");
    let settings = it.cx.update(|_, cx| crate::preferences::preferences(cx));
    let is_on = |cx: &VisualTestContext| {
        settings.read_with(cx, |it, _| {
            it.settings().is_on("dictation_faster_live_text")
        })
    };
    let before = is_on(it.cx);
    it.click("switch-faster-live-text");
    assert_eq!(is_on(it.cx), !before);
    it.wait_for("dictation_faster_live_text", (!before).into());
    it.store
        .block_on(|db| async move {
            set_setting(&db, "dictation_faster_live_text", before.into()).await
        })
        .unwrap();
    until(it.cx, "the change made elsewhere", |cx| {
        (is_on(cx) == before).then_some(())
    });
}

#[gpui::test]
fn what_is_typed_is_stored_when_the_page_is_left(cx: &mut TestAppContext) {
    let mut it = opened(cx);
    it.cx.update(|_, cx| {
        crate::preferences::preferences(cx).update(cx, |it, cx| {
            it.set([("network_proxy", "custom".into())], cx)
        });
    });
    it.go_to("network-proxy");
    it.click("field-proxy-address");
    it.cx.simulate_input("http://proxy.example:80");
    it.go(Page::Privacy, None);
    it.wait_for("network_proxy_url", "http://proxy.example:80".into());
}

#[gpui::test]
fn a_shortcut_is_read_from_the_keys_with_the_others_let_go(cx: &mut TestAppContext) {
    let it = opened(cx);
    it.cx
        .update(|_, cx| record_shortcut("annotate-shortcut", cx));
    let view = it.view.clone();
    until(it.cx, "the recorder", |cx| {
        view.read_with(cx, |view, _| view.recording.is_some())
            .then_some(())
    });
    it.cx.run_until_parked();
    assert_eq!(it.computer.asked(), ["let go"]);
    it.cx.simulate_keystrokes("ctrl-alt-q");
    view.read_with(it.cx, |view, _| {
        assert!(view.recording.is_some());
        assert!(view.refused.is_some());
    });
    it.cx.simulate_keystrokes("ctrl-alt-j");
    view.read_with(it.cx, |view, _| assert!(view.recording.is_none()));
    assert_eq!(it.computer.asked(), ["taken back"]);
    let store = it.store.clone();
    until(it.cx, "the shortcut", |_| {
        stored(&store, "annotate_shortcut")?
            .as_str()?
            .contains("KeyJ")
            .then_some(())
    });
}

#[gpui::test]
fn the_recorder_leaves_the_keys_as_they_were(cx: &mut TestAppContext) {
    let mut it = opened(cx);
    it.cx
        .update(|_, cx| record_shortcut("annotate-shortcut", cx));
    let view = it.view.clone();
    until(it.cx, "the recorder", |cx| {
        view.read_with(cx, |view, _| view.recording.is_some())
            .then_some(())
    });
    it.go(Page::General, None);
    assert_eq!(it.computer.asked(), ["let go", "taken back"]);
    assert_eq!(stored(&it.store, "annotate_shortcut"), None);
}

#[gpui::test]
fn search_opens_the_row(cx: &mut TestAppContext) {
    let mut it = opened(cx);
    it.cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-,"
    } else {
        "ctrl-,"
    });
    it.cx.run_until_parked();
    let (view, query) = (it.view.clone(), "faster live");
    it.cx.update(|_, cx| {
        let field = view.read(cx).query.clone();
        field.update(cx, |field, cx| field.set_text(query.to_owned(), cx));
        view.update(cx, |_, cx| cx.notify());
    });
    it.cx.run_until_parked();
    it.click("found-faster-live-text");
    view.read_with(it.cx, |view, _| {
        assert_eq!((view.page, view.part), (Page::Dictation, Some("general")));
        assert!(view.drawn.contains("faster-live-text"));
    });
}

#[gpui::test]
fn every_row_of_the_index_is_on_its_page(cx: &mut TestAppContext) {
    let mut it = opened(cx);
    // What makes the rows that depend on others show.
    let on = [
        ("capture_enabled", Value::from(true)),
        ("screen_memory_enabled", true.into()),
        ("dictation_cleanup", true.into()),
        ("dictation_context", true.into()),
        ("dictation_voice_edit", true.into()),
        ("dictation_live_preview", true.into()),
        ("dictation_history_keep_audio", true.into()),
        ("dictation_send_after_paste", "all".into()),
        ("dictation_sounds", true.into()),
        (
            "dictation_presets",
            r#"[{"id":"a","language":"en","provider":"p","model":"m"},{"id":"b","language":"pt","provider":"p","model":"n"}]"#.into(),
        ),
        ("dictation_warm_microphone", false.into()),
        ("dictation_hud_position", "bottom".into()),
        ("automatic_updates", true.into()),
    ];
    it.store
        .block_on(|db| async move {
            for (key, value) in on {
                set_setting(&db, key, value).await?;
            }
            anyhow::Ok(())
        })
        .unwrap();
    // Of another system, or of a dictation that goes to a file.
    let hidden = if cfg!(target_os = "linux") {
        vec![
            "avoid-bluetooth-microphone",
            "voice-isolation",
            "dictation-output-file",
        ]
    } else {
        vec!["noise-reduction", "dictation-output-file"]
    };
    let left = crate::bridge::tests::made(crate::bridge::tests::Left::new());
    let library = crate::bridge::Current::find(left.data.path());
    it.cx
        .update(|_, cx| cx.set_global(crate::bridge::CurrentLibrary(library)));
    let image = left.data.path().join("Librelog.AppImage");
    let updates = Source {
        feed: String::new(),
        key: String::new(),
        place: Runs::AppImage(image),
        restart: |_, _| (),
    };
    it.cx.update(|_, cx| crate::updates::install(updates, cx));
    let mut missing = Vec::new();
    for entry in index::ENTRIES {
        it.go(Page::General, Some(entry.id));
        let view = it.view.clone();
        for _ in 0..40 {
            it.cx.run_until_parked();
            if view.read_with(it.cx, |view, _| view.drawn.contains(entry.id)) {
                break;
            }
            it.cx
                .executor()
                .advance_clock(std::time::Duration::from_millis(100));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let there = view.read_with(it.cx, |view, _| view.drawn.contains(entry.id));
        if !there && !hidden.contains(&entry.id) {
            missing.push(entry.id);
        }
    }
    assert_eq!(missing, [""; 0]);
}

#[gpui::test]
fn a_prompt_gets_a_shortcut_of_its_own(cx: &mut TestAppContext) {
    let mut it = opened(cx);
    let prompts = r#"[{"id":"p1","name":"Email","prompt":"As an email","shortcut":""}]"#;
    let key = "dictation_cleanup_prompts";
    it.store
        .block_on(|db| async move { set_setting(&db, key, prompts.into()).await })
        .unwrap();
    it.go_to("cleanup-prompts");
    until(it.cx, "the prompt", |cx| {
        cx.debug_bounds("add-prompt-0").map(|_| ())
    });
    let view = it.view.clone();
    it.cx.update(|window, cx| {
        view.update(cx, |view, cx| view.record_keys(Slot::Prompt(0), window, cx));
    });
    it.cx.run_until_parked();
    it.cx.simulate_keystrokes("ctrl-q");
    it.view
        .read_with(it.cx, |view, _| assert!(view.refused.is_some()));
    it.cx.simulate_keystrokes("ctrl-alt-e");
    let of = |store: &Store| {
        let list = stored(store, key).unwrap_or_default();
        let list: Vec<Value> = serde_json::from_str(list.as_str().unwrap_or("[]")).unwrap();
        list[0]["shortcut"].as_str().unwrap_or_default().to_owned()
    };
    let store = it.store.clone();
    let keys = until(it.cx, "the shortcut", |_| {
        Some(of(&store)).filter(|keys| !keys.is_empty())
    });
    assert!(keys.ends_with("KeyE"), "{keys}");
    it.cx.update(|_, cx| set_prompt_shortcut(0, "", cx));
    until(it.cx, "no shortcut", |_| {
        of(&store).is_empty().then_some(())
    });
}

#[gpui::test]
fn the_selected_text_is_offered_as_a_term(cx: &mut TestAppContext) {
    let it = opened(cx);
    it.cx.update(|_, cx| add_to_dictionary(" Ana  Lima ", cx));
    it.cx.run_until_parked();
    it.view.read_with(it.cx, |view, cx| {
        assert_eq!(view.page, Page::Dictionary);
        assert_eq!(view.typed_in("term", cx), "Ana Lima");
    });
}

#[gpui::test]
fn a_mode_keeps_what_the_dialog_does_not_know(cx: &mut TestAppContext) {
    let mut it = opened(cx);
    let modes = r#"[{"id":"m1","name":"Chat","apps":["slack"],"later":7}]"#;
    it.store
        .block_on(|db| async move { set_setting(&db, "dictation_modes", modes.into()).await })
        .unwrap();
    it.go_to("spoken-mode-switch");
    let view = it.view.clone();
    until(it.cx, "the mode", |cx| {
        cx.debug_bounds("edit-Mode-0").map(|_| ())
    });
    it.click("edit-Mode-0");
    it.cx.simulate_keystrokes("escape");
    view.read_with(it.cx, |view, _| assert!(view.kept.draft.is_none()));
    it.click("edit-Mode-0");
    it.click("field-draft-trigger");
    it.cx.simulate_input("chat");
    it.click("save-draft");
    view.read_with(it.cx, |view, _| assert!(view.kept.draft.is_none()));
    let store = it.store.clone();
    let mode = until(it.cx, "the changed mode", |_| {
        let modes: Vec<Value> =
            serde_json::from_str(stored(&store, "dictation_modes")?.as_str()?).ok()?;
        (modes[0]["trigger"] == "chat").then(|| modes[0].clone())
    });
    assert_eq!(mode["later"], 7);
    assert_eq!(mode["apps"][0], "slack");
    assert_eq!(mode["name"], "Chat");
}

#[gpui::test]
fn the_app_opens_where_it_was(cx: &mut TestAppContext) {
    let it = opened(cx);
    let profile = it.store.profile().to_owned();
    it.store
        .block_on(|db| async move { store::set_setting(&db, "home_screen", "last".into()).await })
        .unwrap();
    let settings = it.cx.update(|_, cx| crate::preferences::preferences(cx));
    until(it.cx, "the setting", |cx| {
        settings
            .read_with(cx, |it, _| it.settings().text("home_screen") == "last")
            .then_some(())
    });
    it.cx
        .update(|_, cx| crate::view_state::install(&profile, cx));
    let bounds = it.cx.debug_bounds("nav-dictations").unwrap();
    it.cx.simulate_click(bounds.center(), Modifiers::default());
    it.cx.run_until_parked();
    let kept = it.cx.update(|_, cx| crate::view_state::last_screen(cx));
    assert_eq!(kept.unwrap().kind, "dictations");
}

#[gpui::test]
fn links_find_the_settings_that_moved(cx: &mut TestAppContext) {
    let asked = |page: &str, setting: Option<&str>, cx: &mut TestAppContext| {
        cx.update(|cx| {
            settings_link(page, setting, cx);
            AskedPlace::take(cx).unwrap()
        })
    };
    let place = |page, row: Option<&str>| Place {
        page,
        part: None,
        row: row.map(str::to_owned),
        record: false,
    };
    assert_eq!(asked("dictionary", None, cx), place(Page::Dictionary, None));
    assert_eq!(asked("unknown", None, cx), place(Page::General, None));
    assert_eq!(
        asked("app", Some("tag-captures-and-dictations"), cx),
        place(Page::Notes, Some("folders-of-captures-and-dictations"))
    );
}

#[test]
fn search_takes_every_word_without_accents() {
    let ids = |query: &str| -> Vec<_> {
        index::search(&index::fold(query))
            .into_iter()
            .map(|entry| entry.id)
            .collect()
    };
    assert!(ids("").is_empty());
    assert_eq!(ids("Home scréen")[0], "home-screen");
    assert!(ids("home nothing-like-this").is_empty());
}

#[gpui::test]
fn prompts_and_skills_of_the_assistant_are_kept(cx: &mut TestAppContext) {
    let mut it = opened(cx);
    it.go_to("saved-prompts");
    it.click("new-prompt");
    it.click("field-prompt-name");
    it.cx.simulate_input("/Too Long");
    it.click("save-prompt");
    assert_eq!(stored(&it.store, "chat_saved_prompts"), None);
    it.click("field-prompt-text");
    it.cx.simulate_input("Say it in three points.");
    it.click("save-prompt");
    let prompts = |it: &Opened| -> Vec<SavedPrompt> {
        let list = stored(&it.store, "chat_saved_prompts").unwrap_or_default();
        serde_json::from_str(list.as_str().unwrap_or("[]")).unwrap()
    };
    until(it.cx, "the prompt", |cx| {
        cx.debug_bounds("edit-prompt-too-long")
    });
    let store = it.store.clone();
    until(it.cx, "it to be stored", |_| {
        stored(&store, "chat_saved_prompts")
    });
    assert_eq!(prompts(&it)[0].name, "too-long");
    assert_eq!(prompts(&it)[0].text, "Say it in three points.");

    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("SKILL.md");
    for description in ["First", "Second"] {
        let text = format!("---\nname: Weekly\ndescription: {description}\n---\nDo it.");
        std::fs::write(&file, text).unwrap();
        it.view.update(it.cx, |_, cx| add_skill(file.clone(), cx));
        // Under the same name it takes the place of the first.
        until(it.cx, description, |_| {
            let list = stored(&store, "chat_skills")?;
            let list: Vec<Skill> = serde_json::from_str(list.as_str()?).unwrap();
            (list.len() == 1 && list[0].description == description).then_some(())
        });
    }
}

#[cfg(unix)]
#[gpui::test]
fn mcp_servers_are_added_imported_and_turned_on(cx: &mut TestAppContext) {
    let mut it = opened(cx);
    let store = it.store.clone();
    let servers = || -> Vec<Value> {
        let list = stored(&store, "chat_mcp_servers").unwrap_or_default();
        serde_json::from_str(list.as_str().unwrap_or("[]")).unwrap()
    };
    it.cx
        .simulate_resize(gpui::size(gpui::px(1200.), gpui::px(2400.)));
    it.cx.run_until_parked();
    it.go_to("mcp-servers");
    it.click("add-server");
    it.click("save-server");
    for problem in ["server-name-problem", "server-target-problem"] {
        assert!(it.cx.debug_bounds(problem).is_some(), "{problem}");
    }
    it.click("field-server-name");
    it.cx.simulate_input("Files");
    it.click("server-address");
    it.click("field-server-target");
    it.cx.simulate_input("example.com");
    it.click("save-server");
    assert!(it.cx.debug_bounds("server-target-problem").is_some());
    it.click("server-command");
    it.click("field-server-target");
    it.cx.simulate_input("npx -y \"my server\"");
    it.click("field-server-extra");
    it.cx.simulate_input("API_KEY=a:b");
    it.click("save-server");
    until(it.cx, "the server", |cx| {
        cx.debug_bounds("remove-server-Files")
            .filter(|_| servers().len() == 1)
    });
    let transport = json!({"kind": "stdio", "command": "npx", "args": ["-y", "my server"], "env": {"API_KEY": "a:b"}});
    assert_eq!(servers()[0]["transport"], transport);
    assert_eq!(servers()[0]["enabled"], false);

    // Those of the other apps come once, turned off.
    let home = tempfile::tempdir().unwrap();
    let other =
        json!({"mcpServers": {"notes": {"type": "http", "url": "https://example.com/mcp"}}});
    std::fs::write(home.path().join(".claude.json"), other.to_string()).unwrap();
    for _ in 0..2 {
        it.view
            .update(it.cx, |view, cx| import(home.path(), view, cx));
        until(it.cx, "what was imported", |cx| {
            cx.debug_bounds("remove-server-notes")
                .filter(|_| servers().len() == 2)
        });
        assert_eq!(servers().len(), 2);
        assert_eq!(servers()[1]["enabled"], false);
    }
    it.click("remove-server-notes");
    until(it.cx, "it to go", |_| (servers().len() == 1).then_some(()));

    let mut echo = echo("linear", &home.path().join("asked"));
    echo.enabled = false;
    let list = json!([echo]).to_string();
    it.store
        .block_on(|db| async move { set_setting(&db, "chat_mcp_servers", list.into()).await })
        .unwrap();
    until(it.cx, "the other server", |cx| {
        cx.debug_bounds("use-server-Linear Tools")
    });
    it.cx
        .simulate_resize(gpui::size(gpui::px(1200.), gpui::px(2400.)));
    it.cx.run_until_parked();
    it.click("use-server-Linear Tools");
    until(it.cx, "its tools", |cx| {
        cx.debug_bounds("use-tool-Linear Tools-write")
    });
    it.click("use-tool-Linear Tools-write");
    until(it.cx, "the tool to be off", |_| {
        (servers()[0]["disabledTools"] == json!(["write"])).then_some(())
    });
    it.click("ask-always-Linear Tools");
    until(it.cx, "it to ask always", |_| {
        (servers()[0]["ask"] == "always").then_some(())
    });
}

#[gpui::test]
fn the_screen_memory_and_the_replay_have_their_parts_of_the_captures(cx: &mut TestAppContext) {
    let mut it = opened(cx);
    it.go_to("enable-replay");
    assert!(it.cx.debug_bounds("show-replays").is_none());
    it.click("switch-enable-replay");
    it.wait_for("replay_enabled", true.into());
    it.cx.run_until_parked();
    assert!(it.cx.debug_bounds("show-replays").is_some());

    it.go_to("enable-screen-memory");
    assert!(it.cx.debug_bounds("field-left-out-apps").is_none());
    it.click("switch-enable-screen-memory");
    it.wait_for("screen_memory_enabled", true.into());
    for row in [
        "screen-memory-daily-recap",
        "screen-memory-any-browser",
        "screen-memory-keep-days",
        "screen-memory-max-size",
        "replay-shortcut",
        "screen-memory-shortcut",
    ] {
        it.go_to(row);
    }
}

#[gpui::test]
fn a_file_is_shown_before_it_changes_the_dictionary(cx: &mut TestAppContext) {
    let mut it = opened(cx);
    let file = it._folder.path().join("words.csv");
    std::fs::write(&file, "Term,Sounds like\nKubernetes,cooper netties\nx,\n").unwrap();
    it.go(Page::Dictionary, None);
    let read = |it: &mut Opened, file: std::path::PathBuf| {
        let view = it.view.clone();
        it.cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.look_at_file(file, super::pages::dictionary::Of::Terms, cx);
            });
        });
    };
    read(&mut it, file.clone());
    until(it.cx, "what it adds", |cx| {
        cx.debug_bounds("import-preview").map(|_| ())
    });
    let key = "personalization_dictionary_terms";
    assert_eq!(stored(&it.store, key), None);
    it.click("import-file");
    it.wait_for(key, json!(r#"["Kubernetes"]"#));
    it.wait_for(
        "personalization_dictionary_sounds_like",
        json!(r#"[{"term":"Kubernetes","soundsLike":["cooper netties"]}]"#),
    );
    // What is there already isn't offered again.
    read(&mut it, file);
    until(it.cx, "that nothing is new", |cx| {
        cx.debug_bounds("dictionary-file-said").map(|_| ())
    });
    assert!(it.cx.debug_bounds("import-preview").is_none());
}

#[gpui::test]
fn a_dictation_is_tried_as_text_and_taught(cx: &mut TestAppContext) {
    let mut it = opened(cx);
    it.store
        .block_on(|db| async move { set_setting(&db, "dictation_cleanup", true.into()).await })
        .unwrap();
    it.go_to("clean-up-with-ai");
    until(it.cx, "where to type", |cx| {
        cx.debug_bounds("field-try-cleanup").map(|_| ())
    });
    let type_in = |it: &mut Opened, id: &'static str, text: &str| {
        let (view, text) = (it.view.clone(), text.to_owned());
        it.cx.update(|window, cx| {
            view.update(cx, |view, cx| view.type_in(id, text, window, cx));
        });
        it.cx.run_until_parked();
    };
    type_in(&mut it, "try-cleanup", "hello acme");
    let view = it.view.clone();
    it.cx.update(|_, cx| {
        view.update(cx, super::pages::dictionary::attempt);
    });
    until(it.cx, "what would be typed", |cx| {
        cx.debug_bounds("teach-fix").map(|_| ())
    });
    let press = |it: &mut Opened, teach| {
        let view = it.view.clone();
        it.cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                super::pages::dictionary::open_lesson(view, teach, cx)
            });
        });
        it.cx.run_until_parked();
    };
    press(&mut it, super::pages::dictionary::Teach::Fix);
    until(it.cx, "the replacement", |cx| {
        cx.debug_bounds("field-fix-text").map(|_| ())
    });
    type_in(&mut it, "fix-text", "Hello, ACME!");
    it.cx.simulate_keystrokes("enter");
    it.wait_for(
        "personalization_dictionary_replacements",
        json!(r#"[{"from":"hello acme","to":"Hello, ACME!"}]"#),
    );
    press(&mut it, super::pages::dictionary::Teach::Term);
    until(it.cx, "the term", |cx| {
        cx.debug_bounds("field-fix-term").map(|_| ())
    });
    type_in(&mut it, "fix-term", "ACME");
    it.cx.simulate_keystrokes("enter");
    it.wait_for("personalization_dictionary_terms", json!(r#"["ACME"]"#));
}
