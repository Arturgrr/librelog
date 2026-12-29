use super::*;
use crate::{
    audio::testing::QuietRoom,
    calls::testing::{FakeOutside as Computer, app},
    notices::{Answer, notices},
    preferences::preferences,
};

fn computer(cx: &VisualTestContext) -> Computer {
    cx.read(|cx| cx.global::<OnCalls>().0.clone())
}

fn choose(cx: &mut VisualTestContext, values: Vec<(&'static str, serde_json::Value)>) {
    cx.update(|_, cx| preferences(cx).update(cx, |it, cx| it.set(values, cx)));
    cx.run_until_parked();
}

fn card(cx: &mut VisualTestContext, title: &str) -> Option<String> {
    cx.update(|_, cx| {
        let notices = notices(cx);
        let card = notices.read(cx).list().find(|it| it.title == title)?;
        Some(card.key.clone())
    })
}

fn wait_for_card(cx: &mut VisualTestContext, title: &str) -> String {
    until(cx, title, |cx| card(cx, title))
}

fn answer(cx: &mut VisualTestContext, title: &str, answer: Answer) {
    let key = wait_for_card(cx, title);
    cx.update(|_, cx| notices(cx).update(cx, |it, cx| it.answer(&key, answer, cx)));
    cx.run_until_parked();
}

fn phase(cx: &VisualTestContext) -> Phase {
    cx.read(|cx| recorder(cx).read(cx).phase())
}

fn wait_for(cx: &mut VisualTestContext, wanted: Phase) {
    until(cx, &format!("{wanted:?}"), |cx| {
        (phase(cx) == wanted).then_some(())
    });
}

fn pass(cx: &mut VisualTestContext, seconds: u64) {
    for _ in 0..seconds * 4 {
        cx.executor().advance_clock(Duration::from_millis(250));
        cx.run_until_parked();
    }
}

const ASKED: &str = "Are you in a meeting?";

#[gpui::test]
fn a_call_is_recorded_when_the_person_says_yes_and_ends_with_it(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    let computer = computer(cx);
    computer.joins(app("zoom", "Zoom"));
    answer(cx, ASKED, Answer::Accepted);
    wait_for(cx, Phase::Recording);
    let note = notes(&store).remove(0);
    let shown = cx.read(|cx| shell.read(cx).note_in_sight(cx));
    assert_eq!(shown.as_deref(), Some(&*note.id));

    computer.leaves(app("zoom", "Zoom"));
    wait_for(cx, Phase::Idle);
    assert_eq!(card(cx, "Did your meeting end?"), None);
    until(cx, "the app of the call", |_| {
        let apps: String = store.block_on(|db| async move {
            sqlx::query_scalar("SELECT source_apps_json FROM sessions")
                .fetch_one(db.pool())
                .await
                .unwrap()
        });
        apps.contains(r#""platform":"Zoom""#).then_some(())
    });
}

#[gpui::test]
fn a_recording_started_by_hand_asks_before_it_ends(cx: &mut TestAppContext) {
    let (_folder, _store, shell, cx) = open(cx);
    let computer = computer(cx);
    let zoom = app("zoom", "Zoom");
    computer.desk().microphone.push(zoom.clone());
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| shell.new_note(true, window, cx));
    });
    wait_for(cx, Phase::Recording);
    computer.leaves(zoom.clone());
    answer(cx, "Did your meeting end?", Answer::Dismissed);
    pass(cx, 40);
    assert_eq!(phase(cx), Phase::Recording);

    // Back in the call: the question goes away.
    computer.leaves(zoom.clone());
    wait_for_card(cx, "Did your meeting end?");
    computer.joins(zoom.clone());
    until(cx, "no question", |cx| {
        card(cx, "Did your meeting end?").is_none().then_some(())
    });
    assert_eq!(phase(cx), Phase::Recording);

    computer.leaves(zoom);
    wait_for_card(cx, "Did your meeting end?");
    pass(cx, 31);
    wait_for(cx, Phase::Idle);
}

#[gpui::test]
fn a_chosen_app_is_recorded_without_asking(cx: &mut TestAppContext) {
    let (_folder, _store, _shell, cx) = open(cx);
    choose(
        cx,
        vec![("auto_record_meeting_apps", r#"["slack"]"#.into())],
    );
    let computer = computer(cx);
    computer.joins(app("zoom", "Zoom"));
    answer(cx, ASKED, Answer::TimedOut);
    assert_eq!(phase(cx), Phase::Idle);
    computer.joins(app("slack", "Slack"));
    wait_for(cx, Phase::Recording);
    wait_for_card(cx, "Recording your Slack call");
    stop_recording(cx);
}

#[gpui::test]
fn a_recording_that_started_by_itself_goes_away_when_nobody_spoke(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    let keys: store::Keys = Arc::new(|_| Ok(None));
    cx.update(|_, cx| install(Arc::new(QuietRoom), keys, cx).unwrap());
    let recording = |note: &str| store::recording(&store.files(), note).unwrap();
    let recorded = |cx: &mut VisualTestContext, by_itself: bool, body: &str| {
        let note = write_note(cx, &store, &shell, "", body);
        // What was written is saved.
        pass(cx, 1);
        cx.update(|_, cx| {
            recorder(cx).update(cx, |it, cx| match by_itself {
                true => it.start_by_itself(note.clone(), cx),
                false => it.start(note.clone(), cx),
            });
        });
        wait_for(cx, Phase::Recording);
        std::thread::sleep(Duration::from_millis(1500));
        cx.update(|_, cx| recorder(cx).update(cx, |it, cx| it.stop(cx)));
        wait_for(cx, Phase::Idle);
        recording(&note).is_some()
    };
    assert!(!recorded(cx, true, ""));
    assert!(recorded(cx, true, "a line"));
    assert!(recorded(cx, false, ""));
}

#[gpui::test]
fn nothing_is_asked_in_privacy_mode_or_of_an_ignored_app(cx: &mut TestAppContext) {
    let (_folder, _store, _shell, cx) = open(cx);
    let computer = computer(cx);
    assert!(computer.counts("zoom"));
    computer.joins(app("zoom", "Zoom"));
    answer(cx, ASKED, Answer::Footer);
    until(cx, "the app to be ignored", |_| {
        (!computer.counts("zoom")).then_some(())
    });
    choose(cx, vec![("privacy_mode", true.into())]);
    computer.joins(app("teams", "Teams"));
    pass(cx, 2);
    assert_eq!(card(cx, ASKED), None);
}

#[gpui::test]
fn an_open_note_that_was_not_recorded_starts_by_itself(cx: &mut TestAppContext) {
    let (_folder, _store, shell, cx) = open(cx);
    choose(cx, vec![("forgot_to_record_autostart", true.into())]);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| shell.new_note(false, window, cx));
    });
    until(cx, "the note", |cx| {
        cx.read(|cx| shell.read(cx).note_in_sight(cx))
    });
    let banner = |cx: &VisualTestContext| {
        cx.read(|cx| {
            let calls = crate::calls::calls(cx).unwrap();
            calls.read(cx).banner().cloned()
        })
    };
    let computer = computer(cx);
    computer.joins(app("zoom", "Zoom"));
    until(cx, "the offer", |cx| banner(cx));
    cx.update(|_, cx| {
        crate::calls::calls(cx)
            .unwrap()
            .update(cx, |calls, cx| calls.press_banner(cx));
    });
    pass(cx, 6);
    assert_eq!((phase(cx), banner(cx)), (Phase::Idle, None));

    computer.joins(app("teams", "Teams"));
    until(cx, "the offer again", |cx| banner(cx));
    wait_for(cx, Phase::Recording);
    assert_eq!(banner(cx), None);
    stop_recording(cx);
}

#[gpui::test]
fn a_camera_that_turns_on_asks_once(cx: &mut TestAppContext) {
    let (_folder, _store, _shell, cx) = open(cx);
    let computer = computer(cx);
    let title = "Your camera turned on. Are you in a meeting?";
    computer.desk().camera = Some(vec![app("cheese", "Cheese")]);
    choose(cx, vec![("camera_meeting_detect", true.into())]);
    // The look runs on another thread.
    std::thread::sleep(Duration::from_millis(50));
    pass(cx, 11);
    assert_eq!(card(cx, title), None);
    let both = vec![app("cheese", "Cheese"), app("chrome", "Chrome")];
    computer.desk().camera = Some(both);
    answer(cx, title, Answer::Dismissed);
    pass(cx, 21);
    assert_eq!(card(cx, title), None);
}

#[gpui::test]
fn a_summary_is_told_about_when_the_window_is_not_in_front(cx: &mut TestAppContext) {
    let (_folder, store, _shell, cx) = open(cx);
    cx.update(|_, cx| crate::finished::install(cx));
    let note = store.block_on(|db| async move { store::create_note(&db, "Plans").await.unwrap() });
    let written = |cx: &mut VisualTestContext| {
        let event = summarizer::SummarizerEvent::Written {
            note: note.clone(),
            page: String::new(),
        };
        cx.update(|_, cx| summarizer::summarizer(cx).update(cx, |_, cx| cx.emit(event)));
        cx.run_until_parked();
    };
    cx.deactivate_window();
    written(cx);
    wait_for_card(cx, "Summary ready");
    answer(cx, "Summary ready", Answer::Dismissed);
    choose(cx, vec![("notification_summary_complete", false.into())]);
    written(cx);
    pass(cx, 1);
    assert_eq!(card(cx, "Summary ready"), None);
}
