use super::*;
use crate::store::{Dictation, DictationQuery, FinishedDictation};

fn dictation(id: &str, minutes: i64) -> FinishedDictation {
    let created_at = chrono::Utc::now() - chrono::Duration::minutes(minutes);
    FinishedDictation {
        id: id.into(),
        created_at: created_at.to_rfc3339(),
        duration_ms: 1000,
        app: None,
        provider: None,
        model: Some("nova-3".into()),
        language: None,
        raw_text: format!("um {id}"),
        final_text: format!("{id}."),
        inserted: true,
        audio: None,
        raw: false,
        cancelled: false,
        transcribe_ms: None,
        refine_ms: None,
    }
}

fn record(store: &Store, entry: FinishedDictation, sound: bool) {
    let folder = tempfile::tempdir().unwrap();
    let audio = sound.then(|| {
        let path = folder.path().join("dictation.wav");
        write_call(&path, 2).unwrap();
        path
    });
    let entry = FinishedDictation { audio, ..entry };
    let profile = store.profile().to_owned();
    let kept = store
        .block_on(|db| async move { store::record_dictation(&db, &profile, entry).await })
        .unwrap();
    assert_eq!(kept, sound);
}

fn listed(store: &Store) -> Vec<Dictation> {
    let query = DictationQuery {
        limit: 50,
        ..Default::default()
    };
    store
        .block_on(|db| async move { store::load_dictations(&db, &query).await })
        .unwrap()
        .list
}

fn wait_for_list(shell: &Entity<Shell>, cx: &mut VisualTestContext, ids: &[&str]) {
    until(cx, "the list", |cx| {
        let shown = shell.read_with(cx, |shell, cx| shell.dictations().read(cx).shown(cx));
        (shown == ids).then_some(())
    });
}

fn copied(cx: &mut VisualTestContext) -> Option<String> {
    cx.read_from_clipboard()?.text()
}

#[gpui::test]
fn dictations_are_read_marked_pinned_and_deleted(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    for (id, minutes) in [("three", 3), ("two", 2), ("one", 1)] {
        record(&store, dictation(id, minutes), false);
    }
    click(cx, "nav-dictations");
    wait_for_list(&shell, cx, &["one", "two", "three"]);
    click(cx, "dictation-1");
    click(cx, "dictation-heard");
    click(cx, "dictation-copy");
    assert_eq!(copied(cx).as_deref(), Some("um two"));
    click(cx, "dictation-pin");
    until(cx, "the pin", |_| {
        (listed(&store)[0].id == "two").then_some(())
    });

    // The pinned one is the first now, above the other two.
    wait_for_list(&shell, cx, &["two", "one", "three"]);
    for row in ["dictation-1", "dictation-2"] {
        let at = center(cx, row);
        let held = cx.update(|_, cx| Modifiers::secondary_key(cx));
        cx.simulate_click(at, held);
    }
    click(cx, "selected-copy");
    assert_eq!(copied(cx).as_deref(), Some("three.\n\none."));
    click(cx, "selected-delete");
    until(cx, "the question", |cx| cx.debug_bounds("dialog"));
    // Enter alone keeps them.
    cx.simulate_keystrokes("enter");
    assert_eq!(listed(&store).len(), 3);
    click(cx, "selected-delete");
    until(cx, "the question", |cx| cx.debug_bounds("dialog"));
    cx.simulate_keystrokes("tab enter");
    until(cx, "them to go", |_| {
        (listed(&store).len() == 1).then_some(())
    });

    click(cx, "dictation-note");
    until(cx, "the note", |cx| {
        shell.read_with(cx, |shell, cx| {
            shell.open_text(cx)?.contains("two.").then_some(())
        })
    });
    assert_eq!(notes(&store)[0].title, "two.");

    click(cx, "nav-dictations");
    click(cx, "dictation-delete");
    until(cx, "the question", |cx| cx.debug_bounds("dialog"));
    cx.simulate_keystrokes("tab enter");
    until(cx, "the page to go", |cx| {
        cx.debug_bounds("dictation-delete").is_none().then_some(())
    });
    assert!(listed(&store).is_empty());
}

#[gpui::test]
fn a_search_finds_dictations_that_are_not_on_the_first_page(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    for minutes in 0..52 {
        record(
            &store,
            dictation(&format!("take-{minutes}"), minutes),
            false,
        );
    }
    click(cx, "nav-dictations");
    let shown = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, cx| shell.dictations().read(cx).shown(cx))
    };
    until(cx, "the first page", |cx| {
        (shown(cx).len() == 50).then_some(())
    });
    click(cx, "dictations-search");
    cx.simulate_input("take-51");
    until(cx, "what was searched", |cx| {
        (shown(cx) == ["take-51"]).then_some(())
    });
}

#[gpui::test]
fn a_dictation_is_heard_and_transcribed_again(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    let (answer, answers) = std::sync::mpsc::channel();
    let address = serve_speech(move || answers.recv().unwrap()).unwrap();
    choose_server(&store, &address);
    let failed = FinishedDictation {
        raw_text: String::new(),
        final_text: String::new(),
        ..dictation("failed", 1)
    };
    record(&store, failed, true);
    click(cx, "nav-dictations");
    click(cx, "dictation-0");
    until(cx, "why it failed", |cx| {
        cx.debug_bounds("dictation-failed")
    });

    click(cx, "dictation-again");
    until(cx, "the work", |cx| cx.debug_bounds("dictation-working"));
    answer.send((400, "{}".into())).unwrap();
    until(cx, "what went wrong", |cx| {
        cx.debug_bounds("dictation-again-failed")
    });
    store
        .block_on(|db| async move {
            store::set_setting(&db, "dictation_history_keep_audio", true.into()).await
        })
        .unwrap();
    click(cx, "dictation-again");
    answer
        .send(heard(&[
            "Buy",
            "milk.",
            "Sous-titrage",
            "Société",
            "Radio-Canada",
        ]))
        .unwrap();
    until(cx, "the text", |cx| {
        (copied(cx).as_deref() == Some("Buy milk.")).then_some(())
    });
    until(cx, "the page", |cx| {
        cx.debug_bounds("dictation-failed").is_none().then_some(())
    });

    let player = shell.read_with(cx, |shell, cx| {
        let page = shell.dictations().read(cx).open_page().unwrap();
        page.read(cx).audio().unwrap().read(cx).player().clone()
    });
    click(cx, "rate");
    cx.simulate_keystrokes("up enter");
    assert_eq!(player.read_with(cx, |player, _| player.rate()), 3.);
    click(cx, "dictation-play");
    until(cx, "the end of it", |cx| {
        player.read_with(cx, |player, _| {
            let ended = player.state() == State::Stopped;
            (ended && player.position() == Duration::from_secs(2)).then_some(())
        })
    });

    click(cx, "dictation-again");
    until(cx, "the work", |cx| cx.debug_bounds("dictation-working"));
    click(cx, "dictation-stop");
    until(cx, "it to stop", |cx| cx.debug_bounds("dictation-again"));
    answer.send(heard(&["Not", "this."])).unwrap();
    click(cx, "dictation-again");
    answer.send(heard(&["Buy", "bread."])).unwrap();
    let entry = until(cx, "the other text", |_| {
        let entry = listed(&store).remove(0);
        (entry.shown_text() == "Buy bread.").then_some(entry)
    });
    let versions: Vec<_> = entry.versions.iter().map(|it| &*it.final_text).collect();
    assert_eq!(versions, ["Buy milk."]);
    assert_eq!(entry.text.model.as_deref(), Some("whisper"));
    // Only what a failed one says is copied by itself.
    assert_eq!(copied(cx).as_deref(), Some("Buy milk."));
    click(cx, "restore-0");
    until(cx, "the version", |_| {
        (listed(&store)[0].shown_text() == "Buy milk.").then_some(())
    });
}
