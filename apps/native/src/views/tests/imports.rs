use std::{path::PathBuf, time::Duration};

use gpui::{ExternalPaths, FileDropEvent, TestAppContext, VisualTestContext, point, px};

use super::{choose_server, click, heard, open, said, until, write_note};
use crate::{
    audio::testing::{serve_speech, write_call},
    store,
    transcriber::transcriber,
};

fn drop_file(cx: &mut VisualTestContext, position: gpui::Point<gpui::Pixels>, file: PathBuf) {
    let paths = ExternalPaths([file].into_iter().collect());
    for event in [
        FileDropEvent::Entered { position, paths },
        FileDropEvent::Pending { position },
        FileDropEvent::Submit { position },
    ] {
        cx.simulate_event(event);
    }
}

#[gpui::test]
fn audio_dropped_on_a_note_is_its_recording_and_elsewhere_a_new_note(cx: &mut TestAppContext) {
    let (folder, store, shell, cx) = open(cx);
    let address = serve_speech(|| heard(&["From", "a", "file."])).unwrap();
    choose_server(&store, &address);
    let file = folder.path().join("Planning call.wav");
    write_call(&file, 2).unwrap();
    let note = write_note(cx, &store, &shell, "First", "a");
    let window = cx.update(|window, _| window.viewport_size());
    let text = point(window.width - px(200.), px(300.));
    drop_file(cx, text, file.clone());
    until(cx, "the transcript", |_| {
        (said(&store, &note) == "From a file.").then_some(())
    });
    assert!(store::recording(&store.files(), &note).unwrap().is_some());

    // The note keeps the recording it has.
    let kept = std::fs::read(store::recording(&store.files(), &note).unwrap().unwrap()).unwrap();
    drop_file(cx, point(px(40.), window.height - px(200.)), file);
    let new = until(cx, "the new note", |_| {
        let contents = store.block_on(|db| async move { store::load(&db).await.unwrap() });
        let new = contents
            .notes
            .iter()
            .find(|note| note.title == "Planning call");
        new.map(|note| note.id.clone())
    });
    until(cx, "its transcript", |_| {
        (said(&store, &new) == "From a file.").then_some(())
    });
    let now = std::fs::read(store::recording(&store.files(), &note).unwrap().unwrap()).unwrap();
    assert_eq!(kept, now);
    let ended = || {
        store.block_on(|db| async move {
            sqlx::query_as::<_, (String, String, String)>(
                "SELECT processing_status, summary_status, file_path FROM local_recording_import_jobs",
            )
            .fetch_all(db.pool())
            .await
            .unwrap()
        })
    };
    until(cx, "the import to end", |cx| {
        cx.executor().advance_clock(Duration::from_secs(5));
        let jobs = ended();
        (jobs.len() == 1 && jobs[0].0 == "done" && jobs[0].2.is_empty()).then_some(())
    });

    // The note asks before another file takes the place of its recording.
    let longer = folder.path().join("Longer.wav");
    write_call(&longer, 4).unwrap();
    for keys in ["enter", "tab enter"] {
        drop_file(cx, text, longer.clone());
        until(cx, "the question", |cx| cx.debug_bounds("dialog"));
        let now = std::fs::read(store::recording(&store.files(), &note).unwrap().unwrap());
        assert_eq!(kept, now.unwrap());
        cx.simulate_keystrokes(keys);
    }
    until(cx, "the other recording", |_| {
        let now = store::recording(&store.files(), &note).unwrap()?;
        (std::fs::read(now).ok()? != kept).then_some(())
    });
}

#[gpui::test]
fn a_recording_is_transcribed_again_with_another_language(cx: &mut TestAppContext) {
    let (folder, store, shell, cx) = open(cx);
    let mut words = ["One.", "Dois."].into_iter();
    let address = serve_speech(move || heard(&[words.next().unwrap()])).unwrap();
    choose_server(&store, &address);
    let file = folder.path().join("Call.wav");
    write_call(&file, 1).unwrap();
    let note = write_note(cx, &store, &shell, "First", "a");
    let window = cx.update(|window, _| window.viewport_size());
    drop_file(cx, point(window.width - px(200.), px(300.)), file);
    let reads = |cx: &mut VisualTestContext, text: &str| {
        until(cx, "the transcript", |_| {
            (said(&store, &note) == text).then_some(())
        });
    };
    reads(cx, "One.");
    until(cx, "the end of it", |cx| {
        let idle = |cx: &mut gpui::App| transcriber(cx).read(cx).is_working();
        (!cx.update(|_, cx| idle(cx))).then_some(())
    });
    until(cx, "the meeting", |cx| cx.debug_bounds("transcript"));
    click(cx, "note-more");
    click(cx, "menu-1");
    click(cx, "transcribe-language");
    cx.simulate_input("portug");
    cx.simulate_keystrokes("enter");
    click(cx, "transcribe-go");
    reads(cx, "Dois.");
}
