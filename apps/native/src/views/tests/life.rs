use super::*;
use crate::{
    backup::{Outcome, backups},
    lock, main_window,
    preferences::preferences,
    retention,
};

fn set(key: &'static str, value: serde_json::Value, cx: &mut VisualTestContext) {
    cx.update(|_, cx| preferences(cx).update(cx, |it, cx| it.set([(key, value)], cx)));
    cx.run_until_parked();
}

#[gpui::test]
fn the_app_opens_only_after_the_person_confirms(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    write_note(cx, &store, &shell, "Secret", "between us");
    let replies: Rc<std::cell::RefCell<Vec<lock::Reply>>> = Rc::default();
    let asked = replies.clone();
    cx.update(|_, cx| {
        let ask: Ask = Rc::new(move |_, reply| asked.borrow_mut().push(reply));
        cx.set_global(Locks::new(Some(ask)));
    });
    assert!(!cx.read(lock::is_app_locked));
    set("lock_app", true.into(), cx);
    assert!(cx.read(lock::is_app_locked));
    assert!(cx.debug_bounds("app-unlock").is_some());
    // The keyboard reaches nothing behind.
    cx.simulate_keystrokes(NEW_NOTE);
    cx.run_until_parked();
    assert_eq!(notes(&store).len(), 1);

    let press = |cx: &mut VisualTestContext| {
        let unlock = center(cx, "app-unlock");
        cx.simulate_click(unlock, Modifiers::default());
        cx.run_until_parked();
    };
    press(cx);
    // Locked again before the answer: it opens nothing.
    cx.update(|_, cx| assert!(lock::lock_app(cx)));
    replies.borrow_mut().remove(0)(true);
    cx.run_until_parked();
    assert!(cx.read(lock::is_app_locked));
    press(cx);
    replies.borrow_mut().remove(0)(false);
    cx.run_until_parked();
    assert!(cx.read(lock::is_app_locked));
    press(cx);
    replies.borrow_mut().remove(0)(true);
    cx.run_until_parked();
    assert!(!cx.read(lock::is_app_locked));
    assert!(cx.debug_bounds("app-unlock").is_none());
}

#[gpui::test]
fn a_locked_app_asks_when_its_window_opens(cx: &mut TestAppContext) {
    let (_folder, _store, shell, cx) = open(cx);
    set("lock_app", true.into(), cx);
    cx.update(|_, cx| {
        main_window::install(
            |cx| {
                cx.open_window(Default::default(), |window, cx| {
                    gpui::AppContext::new(cx, |cx| Shell::new(window, cx))
                })
            },
            cx,
        );
        main_window::show(|_, _, _| {}, cx);
    });
    let _ = shell;
    // The computer of the tests says yes at once.
    cx.run_until_parked();
    assert!(!cx.read(lock::is_app_locked));
}

/// A meeting of 40 days ago, with its text and its recording.
fn meeting(store: &Store) -> (String, std::path::PathBuf) {
    let files = store.files();
    store.block_on(|db| async move {
        let note = store::create_note(&db, "").await.unwrap();
        let old = chrono::Utc::now() - chrono::Duration::days(40);
        for (query, value) in [
            (
                "UPDATE sessions SET created_at = ?1, ended_at = ?1 WHERE id = ?2",
                old.to_rfc3339(),
            ),
            (
                "INSERT INTO transcripts (id, words_json, session_id) VALUES ('t' || random(), ?, ?)",
                r#"[{"id":"w","text":"hi","start_ms":0,"end_ms":1}]"#.into(),
            ),
        ] {
            sqlx::query(query)
                .bind(value)
                .bind(&note)
                .execute(db.pool())
                .await
                .unwrap();
        }
        let folder = files.resolve_session_dir(&note).unwrap();
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("audio.wav");
        crate::audio::testing::write_call(&path, 1).unwrap();
        store::list_missing_recordings(&db, &files).await.unwrap();
        store::text_is_complete(&db, &note).await.unwrap();
        (note, path)
    })
}

#[gpui::test]
fn old_recordings_are_deleted_only_when_asked_and_not_in_use(cx: &mut TestAppContext) {
    let (_folder, store, _shell, cx) = open(cx);
    let (_, old) = meeting(&store);
    let (used, _) = meeting(&store);
    let files = store.files();
    let held = || store::recording(&files, &used).unwrap().is_some();
    cx.update(|_, cx| recorder(cx).update(cx, |recorder, cx| recorder.start(used.clone(), cx)));
    cx.update(|_, cx| retention::install(cx));
    let wait = |cx: &mut VisualTestContext| {
        for _ in 0..40 {
            cx.executor().advance_clock(Duration::from_secs(2));
            cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    wait(cx);
    assert!(old.exists() && held());
    set("audio_retention", "oneMonth".into(), cx);
    until(cx, "the old one to go", |_| (!old.exists()).then_some(()));
    wait(cx);
    assert!(held());
    assert_eq!(notes(&store).len(), 2);
    stop_recording(cx);
}

#[gpui::test]
fn old_transcripts_go_and_the_recording_stays(cx: &mut TestAppContext) {
    let (_folder, store, _shell, cx) = open(cx);
    let (note, recording) = meeting(&store);
    cx.update(|_, cx| retention::install(cx));
    set("transcript_retention", "oneMonth".into(), cx);
    until(cx, "the transcript to go", |_| {
        let note = note.clone();
        let has = store.block_on(|db| async move { store::has_transcript(&db, &note, None).await });
        (!has.unwrap()).then_some(())
    });
    assert!(recording.exists());
}

#[gpui::test]
fn a_backup_brings_back_what_is_missing(cx: &mut TestAppContext) {
    let (folder, store, shell, cx) = open(cx);
    let id = write_note(cx, &store, &shell, "Plan", "the text");
    until(cx, "the text to be stored", |_| {
        body(&store, &id).body.contains("the text").then_some(())
    });
    let (_, recording) = meeting(&store);
    let file = folder.path().join("one.librelog-backup");
    let save = file.clone();
    cx.update(|_, cx| backups(cx).update(cx, |it, cx| it.save(save, true, true, cx)));
    let outcome = until(cx, "the backup", |cx| {
        cx.update(|_, cx| backups(cx).read(cx).outcome.clone())
    });
    assert!(
        matches!(outcome, Outcome::Saved { notes: 2, .. }),
        "{outcome:?}"
    );
    // As if another computer had it.
    store.block_on(|db| async move {
        for table in [
            "session_documents",
            "session_attachments",
            "transcripts",
            "sessions",
        ] {
            let query = sqlx::AssertSqlSafe(format!("DELETE FROM {table}"));
            sqlx::query(query).execute(db.pool()).await.unwrap();
        }
    });
    std::fs::remove_file(&recording).unwrap();
    let from = file.clone();
    let preview = cx.update(|_, cx| backups(cx).update(cx, |it, cx| it.preview(from, cx)));
    let preview = finish(cx, preview).unwrap();
    assert_eq!(preview.plan.to_add.notes, 2);
    let restored = cx.update(|_, cx| backups(cx).update(cx, |it, cx| it.restore(file, cx)));
    let restored = finish(cx, restored).unwrap();
    assert_eq!(
        (restored.added.notes, restored.failures.len()),
        (2, 0),
        "{restored:?}"
    );
    assert!(body(&store, &id).body.contains("the text"));
    assert!(recording.exists());
}

fn finish<T: 'static>(cx: &mut VisualTestContext, task: gpui::Task<T>) -> T {
    let done: Rc<std::cell::RefCell<Option<T>>> = Rc::default();
    let kept = done.clone();
    cx.update(|_, cx| {
        cx.spawn(async move |_| {
            let value = task.await;
            *kept.borrow_mut() = Some(value);
        })
        .detach();
    });
    until(cx, "the work", |_| done.borrow_mut().take())
}

const PALETTE: &str = if cfg!(target_os = "macos") {
    "cmd-shift-k"
} else {
    "ctrl-shift-k"
};

fn choose(cx: &mut VisualTestContext, keys: &str, text: &str) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
    cx.simulate_input(text);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
}

#[gpui::test]
fn the_palette_does_what_the_app_can_do(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    write_note(cx, &store, &shell, "Weekly", "text");
    let is_on = |cx: &mut VisualTestContext, key: &str| {
        cx.read(|cx| preferences(cx).read(cx).settings().is_on(key))
    };
    assert!(!is_on(cx, "privacy_mode"));
    choose(cx, PALETTE, "privacy mode");
    assert!(is_on(cx, "privacy_mode"));
    choose(cx, PALETTE, "turn off privacy mode");
    assert!(!is_on(cx, "privacy_mode"));

    // Other keys, which are read in a text as well.
    set("command_palette_shortcut", "Control+Alt+KeyP".into(), cx);
    choose(cx, PALETTE, "privacy mode");
    assert!(!is_on(cx, "privacy_mode"));
    cx.simulate_keystrokes("escape");
    choose(cx, "ctrl-alt-p", "privacy mode");
    assert!(is_on(cx, "privacy_mode"));

    choose(cx, "ctrl-alt-p", "start meeting");
    let recorder = cx.read(recorder);
    until(cx, "the recording", |cx| {
        recorder.read_with(cx, |it, _| (it.phase() == Phase::Recording).then_some(()))
    });
    choose(cx, "ctrl-alt-p", "stop meeting");
    until(cx, "the end", |cx| {
        recorder.read_with(cx, |it, _| (it.phase() == Phase::Idle).then_some(()))
    });

    let shows = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, cx| {
            shell.chat().read(cx).mode() != crate::views::chat::Mode::Closed
        })
    };
    assert!(!shows(cx));
    choose(cx, "ctrl-alt-p", "how do i");
    assert!(shows(cx));
    choose(cx, "ctrl-alt-p", "run diagnostics");
    until(cx, "the settings", |cx| cx.debug_bounds("test-microphone"));
}

#[gpui::test]
fn the_shortcut_of_meetings_starts_and_ends_one(cx: &mut TestAppContext) {
    let (_folder, store, _shell, cx) = open(cx);
    let recorder = cx.read(recorder);
    let phase = |cx: &mut VisualTestContext, wanted: Phase| {
        until(cx, "the recorder", |cx| {
            recorder.read_with(cx, |it, _| (it.phase() == wanted).then_some(()))
        });
    };
    cx.update(|_, cx| crate::meeting_shortcut::toggle(cx));
    phase(cx, Phase::Recording);
    cx.update(|_, cx| crate::meeting_shortcut::toggle(cx));
    phase(cx, Phase::Idle);
    assert_eq!(notes(&store).len(), 1);
}

#[gpui::test]
fn the_last_notes_are_remembered(cx: &mut TestAppContext) {
    let (folder, store, shell, cx) = open(cx);
    let first = write_note(cx, &store, &shell, "First", "text");
    let second = write_note(cx, &store, &shell, "Second", "text");
    let recent = until(cx, "the last notes", |_| {
        let text: String = crate::flags::get(folder.path(), crate::flags::RECENT)?;
        let recent: Vec<String> = serde_json::from_str(&text).unwrap();
        (recent.len() == 2).then_some(recent)
    });
    assert_eq!(recent, [second, first]);
    let (again, cx) = cx.add_window_view(Shell::new);
    assert_eq!(again.read_with(cx, |shell, _| shell.recent_notes()), recent);
}

#[gpui::test]
fn the_page_of_a_version_goes_when_something_opens(cx: &mut TestAppContext) {
    let (_folder, _store, shell, cx) = open(cx);
    let version = crate::views::changelog::versions()[0];
    let show = |cx: &mut VisualTestContext| {
        shell.update(cx, |shell, cx| shell.show_changelog(version.into(), cx));
        cx.run_until_parked();
        assert!(cx.debug_bounds("close-changelog").is_some());
    };
    show(cx);
    let close = center(cx, "close-changelog");
    cx.simulate_click(close, Modifiers::default());
    cx.run_until_parked();
    assert!(cx.debug_bounds("close-changelog").is_none());
    show(cx);
    let trash = center(cx, "nav-trash");
    cx.simulate_click(trash, Modifiers::default());
    cx.run_until_parked();
    assert!(cx.debug_bounds("close-changelog").is_none());
}

#[gpui::test]
fn insights_show_a_card_to_share(cx: &mut TestAppContext) {
    let (_folder, store, _shell, cx) = open(cx);
    meeting(&store);
    let insights = center(cx, "nav-insights");
    cx.simulate_click(insights, Modifiers::default());
    until(cx, "the figures", |cx| cx.debug_bounds("share-insights"));
    let week = center(cx, "range-Week");
    cx.simulate_click(week, Modifiers::default());
    cx.run_until_parked();
    let share = center(cx, "share-insights");
    cx.simulate_click(share, Modifiers::default());
    until(cx, "the card", |cx| cx.debug_bounds("share-preview"));
}

#[gpui::test]
fn a_new_note_leaves_the_focus_to_what_is_over_it(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    shell.update_in(cx, |shell, window, cx| shell.new_note(false, window, cx));
    cx.simulate_keystrokes(PALETTE);
    until(cx, "the note", |cx| {
        cx.read(|cx| shell.read(cx).note_in_sight(cx))
    });
    for _ in 0..20 {
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    cx.simulate_input("privacy mode");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(cx.read(|cx| preferences(cx).read(cx).settings().is_on("privacy_mode")));
    cx.simulate_input("Plan");
    until(cx, "the title", |_| {
        (notes(&store)[0].title == "Plan").then_some(())
    });
}

#[gpui::test]
fn a_sensitive_meeting_loses_its_recording(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    let (note, recording) = meeting(&store);
    cx.update(|_, cx| retention::install(cx));
    until(cx, "the note", |cx| {
        let row: &'static str = format!("note-row-{note}").leak();
        click(cx, "nav-notes");
        cx.debug_bounds(row).map(|_| click(cx, row))
    });
    until(cx, "it to open", |cx| {
        shell.read_with(cx, |shell, _| shell.open_note_view().map(|_| ()))
    });
    click(cx, "note-more");
    // Under it there is only the one that deletes the note.
    cx.simulate_keystrokes("up up enter");
    until(cx, "the question", |cx| cx.debug_bounds("dialog"));
    assert!(recording.exists());
    cx.simulate_keystrokes("tab enter");
    until(cx, "it to go", |_| (!recording.exists()).then_some(()));
    assert!(notes(&store)[0].sensitive);
    click(cx, "note-more");
    cx.simulate_keystrokes("up up enter");
    until(cx, "the mark to go", |_| {
        (!notes(&store)[0].sensitive).then_some(())
    });
}

#[gpui::test]
fn tab_goes_from_one_control_to_the_next(cx: &mut TestAppContext) {
    let (_folder, _store, _shell, cx) = open(cx);
    let focused = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| window.focused(cx))
    };
    cx.simulate_keystrokes("tab");
    let first = focused(cx).unwrap();
    cx.simulate_keystrokes("tab");
    let second = focused(cx).unwrap();
    assert!(first != second);
    cx.simulate_keystrokes("shift-tab");
    assert!(focused(cx) == Some(first));
    // Enter presses what it is on, and the search is the first of the sidebar.
    for _ in 0..12 {
        if cx.debug_bounds("palette").is_some() {
            break;
        }
        cx.simulate_keystrokes("enter");
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: gpui::Keystroke::parse("enter").unwrap(),
        });
        cx.run_until_parked();
        if cx.debug_bounds("palette").is_none() {
            cx.simulate_keystrokes("tab");
        }
    }
    assert!(cx.debug_bounds("palette").is_some());
    cx.simulate_keystrokes("escape");
    // A click gives the keyboard back to the window.
    click(cx, "nav-tasks");
    let after = focused(cx).unwrap();
    cx.simulate_keystrokes("enter");
    assert!(focused(cx) == Some(after));
}
