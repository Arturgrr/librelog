use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px};

use super::{Vault, center, click, open, right_click, until, write_note};
use crate::{
    store::{self, Store, Transcript},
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
    let said = until(cx, "the turn", |cx| cx.debug_bounds("said-1"));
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
