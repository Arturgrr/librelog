use std::{cell::Cell, rc::Rc};

use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px};

use super::{Vault, center, click, open, right_click, settled, until, write_note};
use crate::{
    audio::testing::write_call,
    store::{self, Store, Transcript},
    transcriber::{TranscriberEvent, transcriber},
    views::settings::{Page, open_settings},
};

const FIND: &str = if cfg!(target_os = "macos") {
    "cmd-f"
} else {
    "ctrl-f"
};

/// Two voices of the other side of a call.
fn add_transcript(store: &Store, note: &str) {
    let note = note.to_owned();
    store.block_on(|db| async move {
        sqlx::query(
            r#"INSERT INTO transcripts (id, session_id, started_at_ms, words_json, speaker_hints_json)
               VALUES ('t1', ?, 1000, '[
                 {"id":"a","text":"Good","start_ms":0,"end_ms":400,"channel":1},
                 {"id":"b","text":"morning.","start_ms":500,"end_ms":900,"channel":1},
                 {"id":"c","text":"Hello","start_ms":4000,"end_ms":4400,"channel":1},
                 {"id":"d","text":"there","start_ms":4500,"end_ms":4900,"channel":1},
                 {"id":"e","text":"everyone.","start_ms":5000,"end_ms":5900,"channel":1},
                 {"id":"f","text":"Bye.","start_ms":9000,"end_ms":9400,"channel":1}]',
                '[{"word_id":"a","type":"provider_speaker_index","value":{"channel":1,"speaker_index":0}},
                  {"word_id":"b","type":"provider_speaker_index","value":{"channel":1,"speaker_index":0}},
                  {"word_id":"c","type":"provider_speaker_index","value":{"channel":1,"speaker_index":1}},
                  {"word_id":"d","type":"provider_speaker_index","value":{"channel":1,"speaker_index":1}},
                  {"word_id":"e","type":"provider_speaker_index","value":{"channel":1,"speaker_index":1}},
                  {"word_id":"f","type":"provider_speaker_index","value":{"channel":1,"speaker_index":0}}]')"#,
        )
        .bind(note)
        .execute(db.pool())
        .await
        .unwrap();
    });
}

fn load(store: &Store, note: &str) -> Transcript {
    let note = note.to_owned();
    store
        .block_on(|db| async move { store::load_transcript(&db, &note, false, "en").await })
        .unwrap()
}

/// Waits until each turn reads as `who: what`.
fn reads(cx: &mut VisualTestContext, store: &Store, note: &str, wanted: &[&str]) {
    let mut last = Vec::new();
    let start = std::time::Instant::now();
    loop {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
        cx.run_until_parked();
        let turns: Vec<String> = load(store, note)
            .turns
            .iter()
            .map(|turn| format!("{}: {}", turn.speaker.as_ref().unwrap().label, turn.text))
            .collect();
        if turns == wanted {
            break;
        }
        assert!(
            start.elapsed().as_secs() < 20,
            "{turns:?} instead of {wanted:?}, was {last:?}"
        );
        last = turns;
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

fn open_transcript(cx: &mut VisualTestContext) {
    click(cx, "transcript");
    until(cx, "the turns", |cx| cx.debug_bounds("said-2"));
}

#[gpui::test]
fn a_voice_is_named_and_its_name_goes_to_all_it_says(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    let note = write_note(cx, &store, &shell, "Weekly", "notes");
    add_transcript(&store, &note);
    open_transcript(cx);
    click(cx, "speaker-0");
    until(cx, "the people", |cx| cx.debug_bounds("speaker-picker"));
    cx.simulate_input("Ana");
    cx.simulate_keystrokes("enter enter");
    let wanted = [
        "Ana: Good morning.",
        "Speaker 1: Hello there everyone.",
        "Ana: Bye.",
    ];
    reads(cx, &store, &note, &wanted);

    // Only what is chosen, when the name doesn't go to all.
    click(cx, "speaker-2");
    until(cx, "the people", |cx| cx.debug_bounds("speaker-picker"));
    cx.simulate_input("Bia");
    cx.simulate_keystrokes("enter");
    click(cx, "everywhere");
    click(cx, "speaker-confirm");
    let wanted = [
        "Ana: Good morning.",
        "Speaker 1: Hello there everyone.",
        "Bia: Bye.",
    ];
    reads(cx, &store, &note, &wanted);
}

#[gpui::test]
fn the_text_is_corrected_where_it_is_and_split_between_two(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    let note = write_note(cx, &store, &shell, "Weekly", "notes");
    add_transcript(&store, &note);
    open_transcript(cx);
    click(cx, "transcript");
    let edit = until(cx, "the text to correct", |cx| cx.debug_bounds("edit-0"));
    let end = point(edit.right() - px(4.), edit.center().y);
    cx.simulate_click(end, Modifiers::none());
    cx.simulate_input(" Welcome.");
    click(cx, "transcript");
    let first = "Speaker 1: Good morning. Welcome.";
    let wanted = [first, "Speaker 2: Hello there everyone.", "Speaker 1: Bye."];
    reads(cx, &store, &note, &wanted);

    // What comes after a word goes to someone else.
    let said = settled(cx, "said-1");
    let y = said.center().y;
    let from = point(said.left() + px(42.), y);
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(
        point(said.left() + px(120.), y),
        MouseButton::Left,
        Modifiers::none(),
    );
    cx.simulate_mouse_up(
        point(said.left() + px(120.), y),
        MouseButton::Left,
        Modifiers::none(),
    );
    cx.simulate_keystrokes("down down enter");
    until(cx, "the people", |cx| cx.debug_bounds("speaker-picker"));
    cx.simulate_input("Caio");
    cx.simulate_keystrokes("enter enter");
    let wanted = [
        first,
        "Speaker 2: Hello",
        "Caio: there everyone.",
        "Speaker 1: Bye.",
    ];
    reads(cx, &store, &note, &wanted);
}

#[gpui::test]
fn turns_are_chosen_joined_and_deleted(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    let note = write_note(cx, &store, &shell, "Weekly", "notes");
    add_transcript(&store, &note);
    open_transcript(cx);
    let choose = |cx: &mut VisualTestContext, turn: &'static str| {
        let at = center(cx, turn);
        let modifiers = cx.update(|_, cx| Modifiers::secondary_key(cx));
        cx.simulate_click(at, modifiers);
    };
    choose(cx, "turn-0");
    choose(cx, "turn-1");
    click(cx, "chosen-merge");
    reads(
        cx,
        &store,
        &note,
        &["Speaker 1: Good morning. Hello there everyone. Bye."],
    );
}

#[gpui::test]
fn a_part_is_marked_found_and_the_transcript_comes_back_after_it_is_cleared(
    cx: &mut TestAppContext,
) {
    let (_folder, store, shell, cx) = open(cx);
    let note = write_note(cx, &store, &shell, "Weekly", "notes");
    add_transcript(&store, &note);
    open_transcript(cx);
    let said = center(cx, "said-1");
    right_click(cx, said);
    cx.simulate_keystrokes("down down down enter");
    until(cx, "the question", |cx| cx.debug_bounds("mark-dialog"));
    cx.simulate_input("ask again");
    click(cx, "mark-save");
    until(cx, "the mark", |cx| cx.debug_bounds("marks-0"));
    let mark = load(&store, &note).marks.remove(0);
    assert_eq!((mark.start, mark.end), (4_000, 5_900));
    assert_eq!(mark.text, "Hello there everyone.");
    assert_eq!(mark.comment, "ask again");

    cx.simulate_keystrokes(FIND);
    until(cx, "the bar", |cx| cx.debug_bounds("find"));
    cx.simulate_input("o");
    let bar = shell.read_with(cx, |shell, cx| {
        shell.open_view().unwrap().read(cx).find_bar().unwrap()
    });
    assert_eq!(bar.read_with(cx, |bar, _| bar.total()), 5);
    cx.simulate_keystrokes("shift-enter");
    assert_eq!(bar.read_with(cx, |bar, _| bar.at()), 4);
    cx.simulate_keystrokes("escape");
    until(cx, "the bar to close", |cx| {
        cx.debug_bounds("find").is_none().then_some(())
    });

    let tab = center(cx, "transcript");
    right_click(cx, tab);
    cx.simulate_keystrokes("up enter");
    until(cx, "the question", |cx| cx.debug_bounds("dialog"));
    cx.simulate_keystrokes("tab enter");
    until(cx, "the transcript to go", |cx| {
        cx.debug_bounds("said-1").is_none().then_some(())
    });
    assert_eq!(load(&store, &note).versions.len(), 1);
    click(cx, "transcript");
    let tab = center(cx, "transcript");
    right_click(cx, tab);
    cx.simulate_keystrokes("up enter");
    click(cx, "version-restore-0");
    until(cx, "the transcript", |cx| cx.debug_bounds("said-1"));
}

#[gpui::test]
fn a_named_voice_is_known_until_it_is_forgotten(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    let note = write_note(cx, &store, &shell, "Weekly", "notes");
    add_transcript(&store, &note);
    cx.update(|_, cx| {
        let vault = &cx.global::<Vault>().0;
        let sample = "AACAPwAAAAA=";
        vault
            .keys()
            .insert("voiceprint_candidates/c1".into(), sample.into());
    });
    let of = note.clone();
    store.block_on(|db| async move {
        let workspace: String =
            sqlx::query_scalar("UPDATE transcripts SET workspace_id = (SELECT workspace_id FROM sessions WHERE id = session_id) WHERE id = 't1' RETURNING workspace_id")
                .fetch_one(db.pool())
                .await
                .unwrap();
        sqlx::query(
            "INSERT INTO session_attachments (id, workspace_id, session_id, source_type)
             VALUES ('a1', ?, ?, 'session_audio')",
        )
        .bind(&workspace)
        .bind(&of)
        .execute(db.pool())
        .await
        .unwrap();
        anlg_db_app::insert_voiceprint_candidate(
            db.pool(),
            anlg_db_app::NewVoiceprintCandidate {
                id: "c1",
                workspace_id: &workspace,
                keyring_key: "c1",
                model_provider: "pyannote",
                model_version: "wespeaker-embedding-onnx-1",
                capture_domain: "system_audio",
                source_session_id: &of,
                source_transcript_id: "t1",
                source_attachment_id: "a1",
                source_speaker_label: "ch1:s0",
                speaker_channel: 1,
                speaker_index: Some(0),
                source_start_ms: 0,
                source_end_ms: 900,
                quality_score: 0.9,
                expires_at: "2999-01-01T00:00:00.000Z",
            },
        )
        .await
        .unwrap();
    });
    open_transcript(cx);
    click(cx, "speaker-0");
    until(cx, "the people", |cx| cx.debug_bounds("speaker-picker"));
    cx.simulate_input("Ana");
    cx.simulate_keystrokes("enter enter");
    let samples = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            let keys = cx.global::<Vault>().0.keys();
            let of = |scope: &str| keys.keys().filter(|key| key.starts_with(scope)).count();
            (of("voiceprint_candidates/"), of("voiceprint_exemplars/"))
        })
    };
    until(cx, "the voice", |cx| (samples(cx) == (0, 1)).then_some(()));

    cx.update(|_, cx| open_settings(Page::Notes, Some("remember-speakers"), cx));
    click(cx, "forget-voice-0");
    until(cx, "nothing", |cx| (samples(cx) == (0, 0)).then_some(()));
    until(cx, "an empty list", |cx| {
        cx.debug_bounds("ask-forget-voices").is_none().then_some(())
    });
}

/// Puts a file as the recording of a note, whose words are `every` so many
/// milliseconds.
fn add_words(store: &Store, note: &str, count: u64, every: u64) {
    let words: Vec<_> = (0..count)
        .map(|index| {
            serde_json::json!({
                "id": format!("w{index}"), "text": format!(" word{index}"), "channel": 0,
                "start_ms": index * every, "end_ms": (index + 1) * every,
            })
        })
        .collect();
    let note = note.to_owned();
    store.block_on(|db| async move {
        sqlx::query(
            "INSERT INTO transcripts (id, session_id, started_at_ms, words_json, speaker_hints_json)
             VALUES ('t1', ?, 1000, ?, '[]')",
        )
        .bind(note)
        .bind(serde_json::to_string(&words).unwrap())
        .execute(db.pool())
        .await
        .unwrap();
    });
}

fn length(store: &Store, note: &str) -> u64 {
    store::recorded_before(&store.files(), note).unwrap()
}

#[gpui::test]
fn a_recording_is_cut_undone_and_clipped(cx: &mut TestAppContext) {
    let (folder, store, shell, cx) = open(cx);
    let note = write_note(cx, &store, &shell, "Weekly", "notes");
    let recordings = store.files().resolve_session_dir(&note).unwrap();
    std::fs::create_dir_all(&recordings).unwrap();
    write_call(&recordings.join("audio.wav"), 6).unwrap();
    add_transcript(&store, &note);
    open_transcript(cx);
    until(cx, "the player", |cx| cx.debug_bounds("wave"));

    let meeting = until(cx, "the length", |cx| {
        shell.read_with(cx, |shell, cx| {
            let meeting = shell.open_view()?.read(cx).meeting_view()?.clone();
            let player = meeting.read(cx).player()?.read(cx);
            (!player.duration().is_zero()).then_some(meeting)
        })
    });
    let ask = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| meeting.update(cx, |meeting, cx| meeting.ask_trim(window, cx)));
        until(cx, "the dialog", |cx| cx.debug_bounds("trim"));
    };
    let write_end = |cx: &mut VisualTestContext, text: &str| {
        click(cx, "trim-end");
        cx.simulate_keystrokes(if cfg!(target_os = "macos") {
            "cmd-a"
        } else {
            "ctrl-a"
        });
        cx.simulate_input(text);
    };
    ask(cx);
    // All of it is nothing to cut.
    until(cx, "why not", |cx| cx.debug_bounds("trim-wrong"));
    write_end(cx, "0:02");
    until(cx, "no more trouble", |cx| {
        cx.debug_bounds("trim-wrong").is_none().then_some(())
    });

    let clip = folder.path().join("clip.mp3");
    click(cx, "trim-clip");
    let chosen = clip.clone();
    cx.simulate_new_path_selection(|_| Some(chosen));
    until(cx, "the clip", |_| clip.exists().then_some(()));
    assert_eq!(length(&store, &note), 6000);

    click(cx, "trim-go");
    until(cx, "the way back", |cx| cx.debug_bounds("trim-undo"));
    let cut = length(&store, &note);
    assert!((1900..2200).contains(&cut), "{cut}");
    click(cx, "trim-undo");
    until(cx, "all of it", |cx| cx.debug_bounds("trim-go"));
    assert_eq!(length(&store, &note), 6000);

    let ready = |cx: &mut VisualTestContext, wanted: u64| {
        until(cx, "the new length", |cx| {
            meeting.read_with(cx, |meeting, cx| {
                let length = meeting.player()?.read(cx).duration().as_millis() as u64;
                (length.abs_diff(wanted) < 200).then_some(())
            })
        });
    };
    ready(cx, 6000);
    click(cx, "trim-go");
    click(cx, "trim-keep");
    until(cx, "the dialog to close", |cx| {
        cx.debug_bounds("trim").is_none().then_some(())
    });
    ready(cx, 2000);
    assert!(!store::is_trimmed(&store.files(), &note).unwrap());
    // What was cut and kept can't come back.
    ask(cx);
    until(cx, "the times again", |cx| cx.debug_bounds("trim-go"));
}

#[gpui::test]
fn the_voices_of_an_old_meeting_are_told_apart(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    let note = write_note(cx, &store, &shell, "Weekly", "notes");
    let recordings = store.files().resolve_session_dir(&note).unwrap();
    std::fs::create_dir_all(&recordings).unwrap();
    let recording = recordings.join("audio.wav");
    let many = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../crates/data/src/korean_2/audio.wav"
    );
    write_call(&recording, 6).unwrap();
    add_words(&store, &note, 96, 500);
    let separate = |cx: &mut VisualTestContext| {
        let only = load(&store, &note).only.unwrap();
        cx.update(|_, cx| {
            transcriber(cx).update(cx, |transcriber, cx| {
                transcriber.separate(note.clone(), only, cx);
                assert!(transcriber.is_separating(&note));
            });
        });
        until(cx, "the model", |cx| {
            cx.update(|_, cx| {
                let transcriber = transcriber(cx).read(cx);
                transcriber.progress(&note).is_none().then_some(())
            })
        });
    };
    let alone = Rc::new(Cell::new(false));
    let heard = alone.clone();
    cx.update(|_, cx| {
        cx.subscribe(&transcriber(cx), move |_, event, _| {
            heard.set(matches!(event, TranscriberEvent::OneVoice));
        })
        .detach();
    });
    separate(cx);
    assert!(alone.get());
    assert_eq!(load(&store, &note).only.as_deref(), Some("t1"));

    std::fs::copy(many, &recording).unwrap();
    separate(cx);
    let told = load(&store, &note);
    assert_ne!(told.only.as_deref(), Some("t1"));
    assert!(told.voices().len() > 1);
    let said: Vec<_> = told.turns.iter().flat_map(|turn| &turn.words).collect();
    assert_eq!(said.len(), 96);
    assert!(said.iter().all(|word| word.id.starts_with('w')));
}
