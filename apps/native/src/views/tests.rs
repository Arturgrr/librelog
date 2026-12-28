use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::{Shell, bind_keys};
use crate::{
    store::{self, Page, Store},
    ui::theme::load_fonts,
};

const NEW_NOTE: &str = if cfg!(target_os = "macos") {
    "cmd-n"
} else {
    "ctrl-n"
};

fn open(
    cx: &mut TestAppContext,
) -> (
    tempfile::TempDir,
    Store,
    Entity<Shell>,
    &mut VisualTestContext,
) {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(&folder.path().join("app.db")).unwrap();
    cx.executor().allow_parking();
    cx.update(|cx| {
        load_fonts(cx).unwrap();
        bind_keys(cx);
        cx.set_global(store.clone());
    });
    let (shell, cx) = cx.add_window_view(Shell::new);
    (folder, store, shell, cx)
}

/// The database answers from its own threads, so this waits on what they change.
fn until<T>(
    cx: &mut VisualTestContext,
    what: &str,
    mut check: impl FnMut(&mut VisualTestContext) -> Option<T>,
) -> T {
    let start = Instant::now();
    loop {
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        if let Some(value) = check(cx) {
            return value;
        }
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "waiting for {what}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn notes(store: &Store) -> Vec<store::NoteItem> {
    store
        .block_on(|db| async move { store::load(&db).await })
        .unwrap()
        .notes
}

fn body(store: &Store, id: &str) -> Page {
    let id = id.to_owned();
    store
        .block_on(|db| async move { store::load_note(&db, &id).await })
        .unwrap()
        .pages
        .unwrap()
        .remove(0)
}

/// Makes a note with the keyboard and writes in it.
fn write_note(
    cx: &mut VisualTestContext,
    store: &Store,
    shell: &Entity<Shell>,
    title: &str,
    text: &str,
) -> String {
    let before = notes(store).len();
    cx.simulate_keystrokes(NEW_NOTE);
    let id = until(cx, "the new note", |cx| {
        let notes = notes(store);
        let shown = shell.read_with(cx, |shell, cx| {
            shell.open_text(cx)?;
            Some(shell.open_view()?.read(cx).id().to_owned())
        })?;
        (notes.len() == before + 1 && notes[0].id == shown).then_some(shown)
    });
    cx.simulate_input(title);
    cx.simulate_keystrokes("enter");
    cx.simulate_input(text);
    id
}

#[gpui::test]
fn what_is_written_is_saved_and_stays_with_its_note(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    let first = write_note(cx, &store, &shell, "First", "from the first");
    // Leaves before the pause that saves.
    let second = write_note(cx, &store, &shell, "Second", "from the second");
    assert_ne!(first, second);
    until(cx, "both notes to be saved", |_| {
        let saved = body(&store, &first).body.contains("from the first")
            && body(&store, &second).body.contains("from the second");
        saved.then_some(())
    });
    assert!(!body(&store, &second).body.contains("from the first"));
    until(cx, "both titles", |_| {
        let mut titles: Vec<_> = notes(&store).into_iter().map(|note| note.title).collect();
        titles.sort();
        (titles == ["First", "Second"]).then_some(())
    });
}

#[gpui::test]
fn a_change_made_elsewhere_reaches_the_open_note_and_keeps_what_was_typed(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    let id = write_note(cx, &store, &shell, "Shared", "mine");
    until(cx, "the first save", |_| {
        body(&store, &id).body.contains("mine").then_some(())
    });
    let page = body(&store, &id);
    let theirs: Arc<str> = page
        .body
        .replacen(
            r#""content":["#,
            r#""content":[{"type":"paragraph","content":[{"type":"text","text":"theirs"}]},"#,
            1,
        )
        .into();
    cx.simulate_input(" and more");
    let base = page.body.clone();
    store
        .block_on(|db| async move {
            store::save_page(
                &db,
                Page {
                    body: theirs,
                    ..page
                },
                base,
            )
            .await
        })
        .unwrap();
    until(cx, "both changes in the note", |cx| {
        let shown = shell.read_with(cx, |shell, cx| shell.open_text(cx))?;
        let stored = body(&store, &id).body;
        [&shown, &stored]
            .iter()
            .all(|text| text.contains("theirs") && text.contains("mine and more"))
            .then_some(())
    });
}

#[gpui::test]
fn a_note_that_could_not_be_saved_comes_back(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    let first = write_note(cx, &store, &shell, "First", "kept");
    until(cx, "the first save", |_| {
        body(&store, &first).body.contains("kept").then_some(())
    });
    let block = |sql: &'static str| {
        store
            .block_on(|db| async move { sqlx::query(sql).execute(db.pool()).await })
            .unwrap();
    };
    block(
        "CREATE TRIGGER refuse BEFORE UPDATE OF body ON session_documents
         WHEN new.body LIKE '%unsaved%' BEGIN SELECT RAISE(ABORT, 'refused'); END",
    );
    cx.simulate_input(" unsaved");
    let before = shell.read_with(cx, |shell, _| shell.open_view());
    cx.simulate_keystrokes(NEW_NOTE);
    until(cx, "the note to come back", |cx| {
        let (id, text) = shell.read_with(cx, |shell, cx| (shell.open_view(), shell.open_text(cx)));
        (notes(&store).len() == 2 && id == before && text?.contains("kept unsaved")).then_some(())
    });
    block("DROP TRIGGER refuse");
    before
        .unwrap()
        .update(cx, |note, cx| note.save(cx))
        .detach();
    until(cx, "the save after the failure", |_| {
        body(&store, &first).body.contains("unsaved").then_some(())
    });
}
