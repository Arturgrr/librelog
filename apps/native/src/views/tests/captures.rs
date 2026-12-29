use super::*;
use crate::capture::{CaptureKind, testing::FakeOutside as FakeScreen};
use crate::video::{Problem, testing::FakeMovies};
use anlg_capture_engine::CaptureEvent;

fn screen(cx: &mut VisualTestContext) -> FakeScreen {
    cx.update(|_, cx| cx.global::<Screen>().0.clone())
}

fn movies(cx: &mut VisualTestContext) -> FakeMovies {
    cx.update(|_, cx| cx.global::<FakeMovies>().clone())
}

fn wait_for_list(shell: &Entity<Shell>, cx: &mut VisualTestContext, titles: &[&str]) {
    until(cx, "the list", |cx| {
        let shown = shell.read_with(cx, |shell, cx| shell.captures().read(cx).shown());
        (shown == titles).then_some(())
    });
}

fn folders(store: &Store) -> Vec<String> {
    let folders = store
        .block_on(|db| async move { store::capture_folders(&db).await })
        .unwrap();
    folders.into_values().flatten().collect()
}

#[gpui::test]
fn captures_are_found_copied_filed_and_deleted(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    make_folders(&store, &["Work"]);
    store
        .block_on(|db| async move {
            store::set_setting(&db, "tag_captures_and_dictations", true.into()).await
        })
        .unwrap();
    let screen = screen(cx);
    let shot = screen.takes(CaptureKind::Screenshot, "Home", 1_000);
    let video = screen.takes(CaptureKind::Video, "Demo", 2_000);
    click(cx, "nav-captures");
    wait_for_list(&shell, cx, &["Demo", "Home"]);
    click(cx, "captures-search");
    cx.simulate_input("picture");
    wait_for_list(&shell, cx, &["Home"]);
    cx.simulate_keystrokes("backspace backspace backspace backspace backspace backspace backspace");
    wait_for_list(&shell, cx, &["Demo", "Home"]);

    click(cx, "capture-0");
    click(cx, "capture-play");
    until(cx, "the video", |cx| cx.debug_bounds("video-controls"));
    assert_eq!(movies(cx).reel().path, std::path::Path::new(&video.path));
    assert!(movies(cx).reel().plays && screen.desk().opened.is_empty());
    assert!(cx.debug_bounds("capture-edit").is_none());

    click(cx, "capture-1");
    until(cx, "the video to end with its page", |cx| {
        movies(cx).reel().closed.then_some(())
    });
    click(cx, "capture-picture");
    click(cx, "capture-copy");
    until(cx, "the copy", |_| {
        (screen.desk().copied == [shot.id.clone()]).then_some(())
    });
    click(cx, "capture-reveal");
    assert_eq!(
        screen.desk().revealed,
        [std::path::PathBuf::from(&shot.path)]
    );
    click(cx, "capture-add-folder");
    cx.simulate_input("wor");
    cx.simulate_keystrokes("enter");
    until(cx, "the folder", |_| {
        (folders(&store) == ["Work"]).then_some(())
    });
    cx.simulate_keystrokes("escape");
    until(cx, "its chip", |cx| cx.debug_bounds("capture-chip-Work"));

    click(cx, "capture-delete");
    until(cx, "the question", |cx| cx.debug_bounds("dialog"));
    // Enter alone keeps it.
    cx.simulate_keystrokes("enter");
    assert_eq!(screen.desk().taken.len(), 2);
    click(cx, "capture-delete");
    until(cx, "the question", |cx| cx.debug_bounds("dialog"));
    cx.simulate_keystrokes("tab enter");
    wait_for_list(&shell, cx, &["Demo"]);
    until(cx, "the page to go", |cx| {
        cx.debug_bounds("capture-delete").is_none().then_some(())
    });
}

#[gpui::test]
fn a_video_is_played_with_the_keys_and_the_pointer(cx: &mut TestAppContext) {
    let (_folder, _store, shell, cx) = open(cx);
    screen(cx).takes(CaptureKind::Video, "Demo", 1_000);
    click(cx, "nav-captures");
    wait_for_list(&shell, cx, &["Demo"]);
    click(cx, "capture-0");
    click(cx, "capture-play");
    until(cx, "some of it", |cx| {
        (movies(cx).reel().position > Duration::from_secs(1)).then_some(())
    });
    cx.simulate_keystrokes("space");
    let stopped = movies(cx).reel();
    assert!(!stopped.plays);
    cx.simulate_keystrokes("right m");
    let moved = movies(cx).reel();
    assert_eq!(moved.position, stopped.position + Duration::from_secs(5));
    assert_eq!(moved.volume, 0.);
    click(cx, "video-mute");
    assert_eq!(movies(cx).reel().volume, 1.);
    let line = cx.debug_bounds("video-place").unwrap();
    cx.simulate_click(line.center(), Modifiers::none());
    let half = movies(cx).reel().position;
    assert!(half.abs_diff(Duration::from_secs(5)) < Duration::from_millis(100));

    // At its end it stops, and starts over.
    cx.simulate_keystrokes("space");
    until(cx, "its end", |cx| (!movies(cx).reel().plays).then_some(()));
    assert_eq!(movies(cx).reel().position, Duration::from_secs(10));
    click(cx, "video-play");
    assert!(movies(cx).reel().position < Duration::from_secs(9));
}

#[gpui::test]
fn a_video_that_cant_be_decoded_opens_in_the_players_of_the_system(cx: &mut TestAppContext) {
    let (_folder, _store, shell, cx) = open(cx);
    let screen = screen(cx);
    let video = screen.takes(CaptureKind::Video, "Demo", 1_000);
    *movies(cx).problem.borrow_mut() = Some(Problem::Lacking("no decoder".into()));
    click(cx, "nav-captures");
    wait_for_list(&shell, cx, &["Demo"]);
    click(cx, "capture-0");
    click(cx, "capture-play");
    until(cx, "the other player", |_| {
        (screen.desk().opened == [std::path::PathBuf::from(&video.path)]).then_some(())
    });
    assert!(cx.debug_bounds("video").is_none());
    assert!(cx.debug_bounds("capture-play").is_some());
}

#[gpui::test]
fn a_capture_without_its_file_says_so(cx: &mut TestAppContext) {
    let (_folder, _store, shell, cx) = open(cx);
    let screen = screen(cx);
    let shot = screen.takes(CaptureKind::Screenshot, "Home", 1_000);
    std::fs::remove_file(&shot.path).unwrap();
    click(cx, "nav-captures");
    wait_for_list(&shell, cx, &["Home"]);
    click(cx, "capture-0");
    until(cx, "why", |cx| cx.debug_bounds("capture-missing"));
    click(cx, "capture-reveal");
    assert!(screen.desk().revealed.is_empty());
}

#[gpui::test]
fn the_captures_of_a_meeting_are_in_its_note_until_they_are_removed(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    let note = write_note(cx, &store, &shell, "Meeting", "words");
    let screen = screen(cx);
    let video = screen.takes(CaptureKind::Video, "Demo", 1_000);
    let shot = screen.takes(CaptureKind::Screenshot, "Home", 2_000);
    for entry in [&video, &shot] {
        screen.happens(CaptureEvent::Attach {
            entry: entry.clone(),
            meeting: note.clone(),
        });
    }
    until(cx, "both", |cx| cx.debug_bounds("meeting-capture-1"));
    click(cx, "meeting-capture-play-0");
    until(cx, "the video", |cx| cx.debug_bounds("video-controls"));
    // Its own copy, in the folder of the note.
    let copy = movies(cx).reel().path;
    assert!(copy != std::path::Path::new(&video.path));
    assert_eq!(std::fs::read(&copy).unwrap(), b"a video");

    click(cx, "meeting-capture-remove-0");
    until(cx, "one to go", |cx| {
        let one = cx.debug_bounds("meeting-capture-1").is_none();
        (one && cx.debug_bounds("meeting-capture-0").is_some()).then_some(())
    });
    until(cx, "the pin of its card", |_| {
        let attached = screen.desk().attached.clone();
        (attached.last() == Some(&(video.id.clone(), false))).then_some(())
    });
    assert!(!copy.exists());
    click(cx, "meeting-capture-remove-0");
    until(cx, "the section to go", |cx| {
        cx.debug_bounds("meeting-captures").is_none().then_some(())
    });
    assert!(body(&store, &note).body.contains("words"));
}
