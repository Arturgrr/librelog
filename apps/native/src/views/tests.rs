mod automations;
mod calls;
mod captures;
mod chat;
mod dictations;
mod filing;
mod float;
mod folders;
mod imports;
mod life;
mod screen_memory;
mod transcripts;
mod tray;
mod writing;

use std::{
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use gpui::{Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px};

use super::{Shell, bind_keys};
use crate::{
    annotate::{self, testing::FakeOutside},
    assistant,
    audio::{
        Player, State,
        testing::{
            Answer, FakeSound, say_live, serve_live, serve_model, serve_speech, silent, write_call,
        },
    },
    dictation::{self, testing::FakeDesktop},
    lock::{Ask, Locks},
    main_window, meaning,
    models::{
        self, For, Model,
        testing::{FakeComputer, SPEECH, TEXT, heard_here},
    },
    preferences, providers,
    recorder::{Phase, install, recorder},
    store::{self, Page, PageKind, Store, TemplateIcon},
    summarizer::{self, LeftOut, SummarizerEvent},
    transcriber,
    ui::theme::load_fonts,
};

const NEW_NOTE: &str = if cfg!(target_os = "macos") {
    "cmd-n"
} else {
    "ctrl-n"
};

/// The made up screen of a test.
struct Screen(crate::capture::testing::FakeOutside);

impl gpui::Global for Screen {}

/// The made up apps of its calls.
struct OnCalls(crate::calls::testing::FakeOutside);

impl gpui::Global for OnCalls {}

/// The screen that the replay and the memory of a test see.
struct History(crate::screen_history::testing::FakeOutside);

impl gpui::Global for History {}

/// The made up keychain of a test.
struct Vault(providers::testing::FakeVault);

impl gpui::Global for Vault {}

/// What the agents find on the made up computer.
pub(super) struct OnAgents(pub(super) crate::agents::testing::FakeOutside);

impl gpui::Global for OnAgents {}

pub(crate) fn open(
    cx: &mut TestAppContext,
) -> (
    tempfile::TempDir,
    Store,
    Entity<Shell>,
    &mut VisualTestContext,
) {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(folder.path()).unwrap();
    cx.executor().allow_parking();
    cx.update(|cx| {
        load_fonts(cx).unwrap();
        bind_keys(cx);
        cx.set_global(store.clone());
        preferences::install(cx).unwrap();
        let yes: Ask = Rc::new(|_, reply| reply(true));
        cx.set_global(Locks::new(Some(yes)));
        cx.set_global(silent());
        crate::video::testing::FakeMovies::default().install(cx);
        let keys: store::Keys = Arc::new(|_| Ok(None));
        let computer = FakeComputer::default();
        models::install(computer.found(), cx).unwrap();
        cx.set_global(computer);
        install(Arc::new(FakeSound { works: true }), keys.clone(), cx).unwrap();
        let desktop = FakeDesktop::default();
        let (sound, desk) = (FakeSound { works: true }, desktop.clone());
        dictation::install(
            Arc::new(sound),
            keys.clone(),
            Arc::new(desk),
            |_, messages| desktop.keyboard(messages),
            cx,
        )
        .unwrap();
        let outside = FakeOutside::default();
        annotate::install(keys.clone(), |_, messages| outside.listen(messages), cx).unwrap();
        let screen = crate::capture::testing::FakeOutside::default();
        screen.keeps_in(store.profile().join("captures"));
        crate::capture::install(|_, messages| screen.listen(messages), cx).unwrap();
        cx.set_global(Screen(screen));
        let history = crate::screen_history::testing::FakeOutside::default();
        crate::screen_history::install(|_, messages| history.listen(messages), cx).unwrap();
        cx.set_global(History(history));
        transcriber::install(keys.clone(), cx).unwrap();
        summarizer::install(keys.clone(), cx).unwrap();
        assistant::install(keys.clone(), cx).unwrap();
        crate::automations::install(cx);
        let agents = crate::agents::testing::FakeOutside::default();
        cx.set_global(OnAgents(agents.clone()));
        crate::agents::install(keys.clone(), Arc::new(agents), cx).unwrap();
        meaning::testing::put_model(store.profile());
        meaning::install(meaning::testing::engine("", ""), cx);
        let vault = providers::testing::FakeVault::default();
        cx.set_global(Vault(vault.clone()));
        crate::voiceprints::install(Arc::new(vault.clone()), cx);
        providers::install(Arc::new(vault), cx);
        crate::importer::install(cx);
        models::follow_meetings(keys, cx);
        let computer = crate::calls::testing::FakeOutside::default();
        crate::calls::install(Arc::new(computer.clone()), cx).unwrap();
        cx.set_global(OnCalls(computer));
    });
    let (shell, cx) = cx.add_window_view(Shell::new);
    cx.update(|window, cx| {
        let main = window.window_handle().downcast().expect("it is the shell");
        main_window::follow(main, cx);
    });
    (folder, store, shell, cx)
}

/// The database answers from its own threads, so this waits on what they change.
pub(crate) fn until<T>(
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
        .block_on(|db| async move { store::load_note(&db, &id, true).await })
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

#[gpui::test]
fn the_search_finds_what_a_note_says_and_what_it_is_about(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    let first = write_note(cx, &store, &shell, "First", "the budget is ten");
    let locked = write_note(cx, &store, &shell, "Second", "the budget is twenty");
    until(cx, "both to be saved", |_| {
        let saved = body(&store, &first).body.contains("ten")
            && body(&store, &locked).body.contains("twenty");
        saved.then_some(())
    });
    write_note(cx, &store, &shell, "Elsewhere", "");
    store
        .block_on(|db| async move {
            store::set_setting(&db, "semantic_search", true.into()).await?;
            sqlx::query("UPDATE sessions SET locked = 1 WHERE id = ?")
                .bind(locked)
                .execute(db.pool())
                .await?;
            anyhow::Ok(())
        })
        .unwrap();
    until(cx, "the index", |cx| {
        cx.update(|_, cx| {
            let meaning = meaning::meaning(cx).unwrap();
            let found = meaning.read(cx).status()?.index.indexed_meetings;
            (found == 2).then_some(())
        })
    });
    let search = if cfg!(target_os = "macos") {
        "cmd-k"
    } else {
        "ctrl-k"
    };
    // One has the words, and the other is only about them.
    for query in ["budget is", "money"] {
        cx.simulate_keystrokes(search);
        cx.simulate_input(query);
        until(cx, query, |cx| cx.debug_bounds("passage-0"));
        assert!(cx.debug_bounds("passage-1").is_none(), "{query}");
        click(cx, "passage-0");
        until(cx, "the note", |cx| {
            let open = shell.read_with(cx, |shell, cx| {
                shell.open_view().map(|note| note.read(cx).id().to_owned())
            });
            (open.as_deref() == Some(&*first)).then_some(())
        });
    }
}

fn contents(store: &Store) -> store::Contents {
    store
        .block_on(|db| async move { store::load(&db).await })
        .unwrap()
}

/// Where it is, once what was just stored doesn't move it anymore.
fn settled(cx: &mut VisualTestContext, selector: &'static str) -> gpui::Bounds<gpui::Pixels> {
    let (mut last, mut still) = (None, 0);
    until(cx, selector, |cx| {
        let now = cx.debug_bounds(selector);
        still = if last == now { still + 1 } else { 0 };
        last = now;
        now.filter(|_| still > 10)
    })
}

fn center(cx: &mut VisualTestContext, selector: &'static str) -> gpui::Point<gpui::Pixels> {
    settled(cx, selector).center()
}

fn right_click(cx: &mut VisualTestContext, at: gpui::Point<gpui::Pixels>) {
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
}

fn make_folders(store: &Store, paths: &'static [&'static str]) {
    let files = store.files();
    store.block_on(|db| async move {
        for path in paths {
            store::create_folder(&db, &files, path).await.unwrap();
        }
    });
}

#[gpui::test]
fn a_folder_is_dragged_into_another_and_joined_only_after_asking(cx: &mut TestAppContext) {
    let (_folder, store, _shell, cx) = open(cx);
    make_folders(&store, &["a", "b", "b/a", "c"]);
    let drag = |cx: &mut VisualTestContext, from, to| {
        let (from, to) = (center(cx, from), center(cx, to));
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(
            from + point(px(8.), px(0.)),
            MouseButton::Left,
            Modifiers::default(),
        );
        cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    };
    drag(cx, "folder-c", "folder-a");
    until(cx, "the move", |_| {
        (contents(&store).folders == ["a", "a/c", "b", "b/a"]).then_some(())
    });
    until(cx, "the row there", |cx| cx.debug_bounds("folder-a/c"));
    drag(cx, "folder-a", "folder-b");
    until(cx, "the question", |cx| cx.debug_bounds("dialog"));
    assert_eq!(contents(&store).folders, ["a", "a/c", "b", "b/a"]);
    cx.simulate_keystrokes("enter");
    until(cx, "the two as one", |_| {
        (contents(&store).folders == ["b", "b/a", "b/a/c"]).then_some(())
    });
}

#[gpui::test]
fn a_folder_is_renamed_and_deleted_from_its_menu(cx: &mut TestAppContext) {
    let (_folder, store, _shell, cx) = open(cx);
    make_folders(&store, &["work", "work/a"]);
    let row = center(cx, "folder-work");
    right_click(cx, row);
    cx.simulate_keystrokes("down down enter");
    until(cx, "the name", |cx| cx.debug_bounds("dialog"));
    cx.simulate_input("x/y");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(cx.debug_bounds("dialog").is_some());
    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    });
    cx.simulate_input("job");
    cx.simulate_keystrokes("enter");
    until(cx, "the new name", |_| {
        (contents(&store).folders == ["job", "job/a"]).then_some(())
    });
    let row = center(cx, "folder-job");
    right_click(cx, row);
    cx.simulate_keystrokes("up enter");
    until(cx, "the warning", |cx| cx.debug_bounds("dialog"));
    // Enter alone cancels what can't be undone.
    cx.simulate_keystrokes("enter");
    until(cx, "the warning to go", |cx| {
        cx.debug_bounds("dialog").is_none().then_some(())
    });
    assert_eq!(contents(&store).folders.len(), 2);
    right_click(cx, row);
    cx.simulate_keystrokes("up enter");
    until(cx, "the warning again", |cx| cx.debug_bounds("dialog"));
    cx.simulate_keystrokes("tab enter");
    until(cx, "the folder to go", |_| {
        contents(&store).folders.is_empty().then_some(())
    });
}

#[gpui::test]
fn a_deleted_note_keeps_what_was_just_written(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    let id = write_note(cx, &store, &shell, "Draft", "last words");
    shell.update(cx, |shell, cx| shell.trash_note(&id, "Draft", cx));
    until(cx, "the note to leave", |cx| {
        let closed = shell.read_with(cx, |shell, _| shell.open_view().is_none());
        (closed && contents(&store).trash.len() == 1).then_some(())
    });
    let undo = center(cx, "notice-action");
    cx.simulate_click(undo, Modifiers::default());
    until(cx, "the note to come back", |_| {
        (notes(&store).len() == 1).then_some(())
    });
    assert!(body(&store, &id).body.contains("last words"));
}

#[gpui::test]
fn a_task_is_edited_where_it_is(cx: &mut TestAppContext) {
    let (_folder, store, _shell, cx) = open(cx);
    store
        .block_on(|db| async move { store::add_task(&db, "call", &store::Place::Nowhere).await })
        .unwrap();
    let edit = center(
        cx,
        format!("edit-0-{}", contents(&store).tasks[0].id).leak(),
    );
    cx.simulate_click(edit, Modifiers::default());
    until(cx, "the form", |cx| cx.debug_bounds("task-edit"));
    cx.simulate_input(" Lia");
    let place = center(cx, "task-place");
    cx.simulate_click(place, Modifiers::default());
    cx.simulate_input("home/bills");
    cx.simulate_keystrokes("enter");
    until(cx, "the new folder", |_| {
        (contents(&store).tasks[0].own_folders == ["home/bills"]).then_some(())
    });
    let save = center(cx, "task-save");
    cx.simulate_click(save, Modifiers::default());
    until(cx, "the new text", |_| {
        (contents(&store).tasks[0].text == "call Lia").then_some(())
    });
}

#[gpui::test]
fn a_person_is_added_and_stored_as_the_fields_are_written(cx: &mut TestAppContext) {
    let (_folder, store, _shell, cx) = open(cx);
    let people = || {
        store
            .block_on(|db| async move { store::load_contacts(&db).await })
            .unwrap()
    };
    let nav = center(cx, "nav-contacts");
    cx.simulate_click(nav, Modifiers::default());
    let add = center(cx, "contacts-add");
    cx.simulate_click(add, Modifiers::default());
    cx.run_until_parked();
    cx.simulate_input("Rafa");
    cx.simulate_keystrokes("enter");
    let add_email = center(cx, "add-email");
    cx.simulate_click(add_email, Modifiers::default());
    cx.run_until_parked();
    cx.simulate_input("rafa@aurora.com");
    // Leaving the page is enough, without a pause to store it.
    let company = center(cx, "contact-company");
    let tasks = center(cx, "nav-tasks");
    cx.simulate_click(tasks, Modifiers::default());
    until(cx, "the address", |_| {
        (people().people.first()?.more_emails == ["rafa@aurora.com"]).then_some(())
    });
    cx.simulate_click(nav, Modifiers::default());
    until(cx, "the page", |cx| cx.debug_bounds("contact-company"));
    cx.simulate_click(company, Modifiers::default());
    cx.run_until_parked();
    cx.simulate_input("Aurora");
    cx.simulate_keystrokes("enter");
    until(cx, "the company", |_| {
        let contacts = people();
        let organization = contacts.organizations.first()?;
        (contacts.people[0].organization_id == organization.id).then_some(())
    });
}

#[gpui::test]
fn a_template_is_written_section_by_section(cx: &mut TestAppContext) {
    let (_folder, store, _shell, cx) = open(cx);
    let template = |title: &'static str| {
        store
            .block_on(|db| async move { store::load_templates(&db).await })
            .unwrap()
            .list
            .into_iter()
            .find(|template| template.text.title == title)
    };
    let press = |cx: &mut VisualTestContext, name| {
        let place = center(cx, name);
        cx.simulate_click(place, Modifiers::default());
        cx.run_until_parked();
    };
    press(cx, "nav-templates");
    until(cx, "the format", |cx| cx.debug_bounds("format-save"));
    press(cx, "templates-add");
    until(cx, "the page", |cx| cx.debug_bounds("add-section"));
    cx.simulate_input("Launch");
    press(cx, "template-add-audience");
    cx.simulate_input("Product, Design");
    cx.simulate_keystrokes("enter");
    press(cx, "add-section");
    cx.simulate_input("Decisions");
    press(cx, "add-section");
    cx.simulate_input("Risks");
    press(cx, "template-icon");
    cx.simulate_input("rocket");
    press(cx, "icon-rocket");
    // Leaving the page is enough, without a pause to store it.
    press(cx, "nav-tasks");
    until(cx, "the template", |_| {
        let text = template("Launch")?.text;
        let sections: Vec<_> = text.sections.iter().map(|part| &part.title).collect();
        let rocket = matches!(&text.icon, TemplateIcon::Icon { value, .. } if value == "rocket");
        (sections == ["Decisions", "Risks"] && text.targets == ["Product", "Design"] && rocket)
            .then_some(())
    });
    press(cx, "nav-templates");
    until(cx, "the page", |cx| cx.debug_bounds("template-default"));
    press(cx, "template-default");
    let id = template("Launch").unwrap().id;
    until(cx, "the default", |_| {
        let templates = store
            .block_on(|db| async move { store::load_templates(&db).await })
            .unwrap();
        (templates.default == id).then_some(())
    });
}

#[gpui::test]
fn the_search_opens_a_note_or_a_folder_from_any_screen(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    let first = write_note(cx, &store, &shell, "Rocket", "text");
    let second = write_note(cx, &store, &shell, "Weekly", "text");
    let filed = first.clone();
    store
        .block_on(|db| async move { store::add_note_folder(&db, &filed, "rockets").await })
        .unwrap();
    until(cx, "the folder", |cx| cx.debug_bounds("folder-rockets"));
    let trash = center(cx, "nav-trash");
    cx.simulate_click(trash, Modifiers::default());
    let search = |cx: &mut VisualTestContext, text: &str, keys: &str| {
        cx.simulate_keystrokes(if cfg!(target_os = "macos") {
            "cmd-k"
        } else {
            "ctrl-k"
        });
        cx.run_until_parked();
        cx.simulate_input(text);
        cx.simulate_keystrokes(keys);
        cx.run_until_parked();
    };
    let shown = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, cx| {
            Some(shell.open_view()?.read(cx).id().to_owned())
        })
    };
    search(cx, "weekly", "enter");
    assert_eq!(shown(cx), Some(second));
    search(cx, "nothing like this", "enter escape");
    search(cx, "rocket", "enter");
    assert_eq!(shown(cx), Some(first));
    assert!(cx.debug_bounds("folder-actions").is_none());
    search(cx, "rocket", "down enter");
    until(cx, "its folder", |cx| cx.debug_bounds("folder-actions"));
}

#[gpui::test]
fn a_locked_note_hides_its_text_until_the_person_confirms(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    let id = write_note(cx, &store, &shell, "Secret", "between us");
    let choose = |cx: &mut VisualTestContext| {
        // The row of the note, under its day.
        right_click(cx, point(px(340.), px(150.)));
        cx.simulate_keystrokes("down down enter");
        cx.run_until_parked();
    };
    until(cx, "the list", |_| {
        (notes(&store)[0].title == "Secret").then_some(())
    });
    // What was typed and not yet stored goes along.
    choose(cx);
    until(cx, "the lock", |cx| cx.debug_bounds("note-reveal"));
    assert!(notes(&store)[0].locked);
    assert!(body(&store, &id).body.contains("between us"));
    assert_eq!(shell.read_with(cx, |shell, cx| shell.open_text(cx)), None);
    let reveal = center(cx, "note-reveal");
    cx.simulate_click(reveal, Modifiers::default());
    until(cx, "the text", |cx| {
        let text = shell.read_with(cx, |shell, cx| shell.open_text(cx))?;
        text.contains("between us").then_some(())
    });
    // The menu offers what the list knows.
    until(cx, "the lock in the list", |cx| {
        shell.read_with(cx, |shell, cx| {
            shell.library().read(cx).contents().notes[0]
                .locked
                .then_some(())
        })
    });
    choose(cx);
    until(cx, "the note without a lock", |_| {
        (!notes(&store)[0].locked).then_some(())
    });
}

#[gpui::test]
fn files_dropped_and_pasted_stay_with_the_note(cx: &mut TestAppContext) {
    let (folder, store, shell, cx) = open(cx);
    let id = write_note(cx, &store, &shell, "Plan", "before");
    let picture = folder.path().join("Wall.png");
    image::RgbaImage::from_pixel(200, 100, image::Rgba([200, 80, 40, 255]))
        .save(&picture)
        .unwrap();
    let budget = folder.path().join("Budget.csv");
    std::fs::write(&budget, "a,b").unwrap();
    let copied = gpui::ExternalPaths([picture].into_iter().collect());
    cx.write_to_clipboard(gpui::ClipboardItem {
        entries: vec![gpui::ClipboardEntry::ExternalPaths(copied)],
    });
    cx.simulate_keystrokes("secondary-v");
    until(cx, "the picture", |cx| cx.debug_bounds("note-image"));
    let place = cx.debug_bounds("note-image").unwrap().bottom_left() + point(px(20.), px(20.));
    let dropped = gpui::ExternalPaths([budget].into_iter().collect());
    for event in [
        gpui::FileDropEvent::Entered {
            position: place,
            paths: dropped,
        },
        gpui::FileDropEvent::Pending { position: place },
        gpui::FileDropEvent::Submit { position: place },
    ] {
        cx.simulate_event(event);
    }
    until(cx, "the file", |cx| cx.debug_bounds("note-file"));
    let stored = until(cx, "both in the text", |_| {
        let text = body(&store, &id).body.to_string();
        (text.contains("Wall.png") && text.contains("Budget.csv")).then_some(text)
    });
    assert!(stored.contains("before") && !stored.contains("\"path\""));

    // Half as wide, from its right side.
    let drawn = until(cx, "the picture", |cx| cx.debug_bounds("note-image"));
    cx.simulate_mouse_move(drawn.center(), None, Modifiers::default());
    let handle = center(cx, "image-resize-right");
    cx.simulate_mouse_down(handle, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    let to = handle - point(drawn.size.width / 2., px(0.));
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    until(cx, "the new width", |_| {
        body(&store, &id)
            .body
            .contains("\"editorWidth\":40")
            .then_some(())
    });

    let picture = center(cx, "note-image");
    cx.simulate_click(picture, Modifiers::default());
    cx.simulate_keystrokes("backspace");
    until(cx, "the text without the picture", |_| {
        (!body(&store, &id).body.contains("Wall.png")).then_some(())
    });
    assert!(body(&store, &id).body.contains("Budget.csv"));
}

fn player(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<Entity<Player>> {
    shell.read_with(cx, |shell, cx| {
        let meeting = shell.open_note_view()?.read(cx).meeting()?;
        meeting.read(cx).player().cloned()
    })
}

#[gpui::test]
fn a_meeting_is_read_and_heard_again(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    let id = write_note(cx, &store, &shell, "Weekly", "notes");
    assert!(cx.debug_bounds("transcript").is_none());
    let folder = store.files().resolve_session_dir(&id).unwrap();
    std::fs::create_dir_all(&folder).unwrap();
    let recording = folder.join("audio.wav");
    write_call(&recording, 20).unwrap();
    let note = id.clone();
    store.block_on(|db| async move {
        sqlx::query(
            r#"INSERT INTO transcripts (id, session_id, started_at_ms, words_json)
               VALUES ('t1', ?, 1000, '[
                 {"id":"a","text":"Hello","start_ms":10000,"end_ms":10400,"channel":0},
                 {"id":"b","text":"everyone.","start_ms":10500,"end_ms":19900,"channel":0}]')"#,
        )
        .bind(note)
        .execute(db.pool())
        .await
        .unwrap();
    });
    let tab = center(cx, "transcript");
    cx.simulate_click(tab, Modifiers::default());
    let player = until(cx, "the recording", |cx| {
        let player = player(&shell, cx)?;
        player
            .read_with(cx, |player, _| player.peaks().is_some())
            .then_some(player)
    });
    let state = |cx: &mut VisualTestContext| {
        player.read_with(cx, |player, _| (player.state(), player.position()))
    };
    let play = center(cx, "play");
    cx.simulate_click(play, Modifiers::default());
    until(cx, "the sound", |cx| {
        (state(cx).1 > Duration::ZERO).then_some(())
    });
    cx.simulate_keystrokes("space");
    assert_eq!(state(cx).0, State::Paused);

    let turn = cx.debug_bounds("turn-0").unwrap();
    let first_word = point(turn.center().x - px(340.), turn.bottom() - px(10.));
    cx.simulate_click(first_word, Modifiers::default());
    until(cx, "the word", |cx| {
        let (state, position) = state(cx);
        (state == State::Playing && position >= Duration::from_secs(10)).then_some(())
    });
    until(cx, "the end", |cx| {
        (state(cx) == (State::Stopped, Duration::from_secs(20))).then_some(())
    });

    right_click(cx, play);
    cx.simulate_keystrokes("up enter");
    until(cx, "the question", |cx| cx.debug_bounds("dialog"));
    cx.simulate_keystrokes("tab enter");
    until(cx, "the player to go", |cx| {
        cx.debug_bounds("player").is_none().then_some(())
    });
    assert!(!recording.exists());
    assert!(cx.debug_bounds("turn-0").is_some());
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let at = center(cx, selector);
    cx.simulate_click(at, Modifiers::none());
}

fn wait_for_phase(cx: &mut VisualTestContext, phase: Phase) {
    until(cx, "the recorder", |cx| {
        cx.update(|_, cx| (recorder(cx).read(cx).phase() == phase).then_some(()))
    });
}

/// Few recordings can be written at once, by all the tests.
pub(super) fn stop_recording(cx: &mut VisualTestContext) {
    cx.update(|_, cx| recorder(cx).update(cx, |recorder, cx| recorder.stop(cx)));
    wait_for_phase(cx, Phase::Idle);
}

fn is_listed(store: &Store, note: &str) -> bool {
    let note = note.to_owned();
    store.block_on(|db| async move {
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM session_attachments
             WHERE session_id = ? AND source_type = 'session_audio' AND deleted_at IS NULL",
        )
        .bind(note)
        .fetch_one(db.pool())
        .await
        .unwrap()
            == 1
    })
}

#[gpui::test]
fn a_meeting_is_recorded_paused_and_stopped_from_another_note(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    let first = write_note(cx, &store, &shell, "First", "a");
    click(cx, "record");
    wait_for_phase(cx, Phase::Recording);
    until(cx, "a sound", |cx| {
        cx.update(|_, cx| (recorder(cx).read(cx).level() > 0).then_some(()))
    });

    click(cx, "record-pause");
    until(cx, "the pause", |cx| {
        cx.update(|_, cx| recorder(cx).read(cx).paused().then_some(()))
    });
    let held = cx.update(|_, cx| recorder(cx).read(cx).elapsed());
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(cx.update(|_, cx| recorder(cx).read(cx).elapsed()), held);
    click(cx, "record-pause");
    until(cx, "it to go on", |cx| {
        cx.update(|_, cx| (recorder(cx).read(cx).elapsed() > held).then_some(()))
    });

    let second = write_note(cx, &store, &shell, "Second", "b");
    click(cx, "record");
    assert!(cx.update(|_, cx| recorder(cx).read(cx).holds(&first)));
    click(cx, "nav-recording");
    until(cx, "the note", |cx| {
        shell.read_with(cx, |shell, cx| {
            (shell.open_view()?.read(cx).id() == first).then_some(())
        })
    });
    click(cx, "record-stop");
    wait_for_phase(cx, Phase::Idle);
    assert!(is_listed(&store, &first));
    let folder = store.files().resolve_session_dir(&first).unwrap();
    let pieces = std::fs::read_dir(folder.join("audio-recovery")).unwrap();
    assert_eq!(pieces.count(), 0);
    assert!(!is_listed(&store, &second));
    until(cx, "the player", |cx| cx.debug_bounds("transcript"));
}

#[gpui::test]
fn a_recording_holds_the_computer_and_takes_the_sound_that_was_picked(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    let held = Arc::new(std::sync::Mutex::new(Vec::new()));
    let told = held.clone();
    cx.update(|_, cx| {
        cx.set_global(crate::recorder::HoldsComputer(Arc::new(move |pause| {
            told.lock()
                .unwrap()
                .push(if pause { "paused" } else { "awake" });
            let told = told.clone();
            Box::new(move || told.lock().unwrap().push("released"))
        })));
        crate::preferences::preferences(cx).update(cx, |preferences, cx| {
            preferences.set(
                [("meeting_pause_media", true)].map(|(k, v)| (k, v.into())),
                cx,
            );
        });
    });
    let note = write_note(cx, &store, &shell, "First", "a");
    let pick = |cx: &mut VisualTestContext, source: &str| {
        cx.update(|_, cx| {
            let recorder = crate::recorder::recorder(cx);
            recorder.update(cx, |it, cx| {
                it.choose_source(note.clone(), source.into(), cx)
            });
        });
    };
    let source = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| crate::recorder::recorder(cx).read(cx).source_of(&note, cx))
    };
    pick(cx, "app:call");
    assert_eq!(source(cx), "app:call");
    click(cx, "record");
    wait_for_phase(cx, Phase::Recording);
    assert_eq!(source(cx), "app:call");
    assert_eq!(*held.lock().unwrap(), ["paused"]);
    click(cx, "record-stop");
    wait_for_phase(cx, Phase::Idle);
    assert_eq!(*held.lock().unwrap(), ["paused", "released"]);
    assert_eq!(source(cx), "");
}

#[gpui::test]
fn a_microphone_that_does_not_open_leaves_no_recording_behind(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    cx.update(|_, cx| {
        {
            let keys: store::Keys = Arc::new(|_| Ok(None));
            install(Arc::new(FakeSound { works: false }), keys, cx)
        }
        .unwrap()
    });
    let note = write_note(cx, &store, &shell, "First", "a");
    cx.update(|_, cx| recorder(cx).update(cx, |recorder, cx| recorder.start(note.clone(), cx)));
    std::thread::sleep(Duration::from_millis(300));
    cx.update(|_, cx| recorder(cx).update(cx, |recorder, cx| recorder.stop(cx)));
    wait_for_phase(cx, Phase::Idle);
    assert!(!is_listed(&store, &note));
    assert!(store::recording(&store.files(), &note).unwrap().is_none());
}

#[gpui::test]
fn closing_the_window_or_deleting_the_note_finishes_the_recording(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    click(cx, "nav-record");
    wait_for_phase(cx, Phase::Recording);
    let note = cx.update(|_, cx| recorder(cx).read(cx).note().unwrap().to_owned());
    std::thread::sleep(Duration::from_millis(200));
    shell.update(cx, |shell, cx| shell.trash_note(&note, "", cx));
    until(cx, "the note to go", |_| {
        notes(&store).is_empty().then_some(())
    });
    let files = store.files();
    assert!(store::recording(&files, &note).unwrap().is_some());

    click(cx, "nav-record");
    wait_for_phase(cx, Phase::Recording);
    let note = cx.update(|_, cx| recorder(cx).read(cx).note().unwrap().to_owned());
    std::thread::sleep(Duration::from_millis(200));
    assert!(!cx.simulate_close());
    until(cx, "the window to close", |cx| {
        cx.cx.windows().is_empty().then_some(())
    });
    assert!(is_listed(&store, &note));
}

fn heard(words: &[&str]) -> (u16, String) {
    let timed: Vec<_> = words
        .iter()
        .enumerate()
        .map(|(at, word)| {
            serde_json::json!({
                "word": word,
                "start": at as f32 * 0.1,
                "end": at as f32 * 0.1 + 0.08,
            })
        })
        .collect();
    let answer = serde_json::json!({ "text": words.join(" "), "duration": 1., "words": timed });
    (200, answer.to_string())
}

fn choose_server(store: &Store, address: &str) {
    let address = serde_json::json!({ "base_url": address, "api_key": "" });
    store.block_on(|db| async move {
        for (key, value) in [
            ("current_stt_provider", "openai_compatible".into()),
            ("current_stt_model", "whisper".into()),
            ("ai_provider:stt:openai_compatible", address),
        ] {
            store::set_setting(&db, key, value).await.unwrap();
        }
    });
}

fn said(store: &Store, note: &str) -> String {
    let note = note.to_owned();
    let transcript = store
        .block_on(|db| async move { store::load_transcript(&db, &note, false, "en").await })
        .unwrap();
    let turns: Vec<_> = transcript.turns.iter().map(|turn| &*turn.text).collect();
    turns.join(" ")
}

#[gpui::test]
fn a_recording_is_transcribed_when_it_ends_and_again_when_asked(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    let (answer, answers) = std::sync::mpsc::channel();
    let address = serve_speech(move || answers.recv().unwrap()).unwrap();
    choose_server(&store, &address);
    let note = write_note(cx, &store, &shell, "First", "a");
    let record = |cx: &mut VisualTestContext| {
        click(cx, "record");
        wait_for_phase(cx, Phase::Recording);
        std::thread::sleep(Duration::from_millis(1500));
        click(cx, "record-stop");
        wait_for_phase(cx, Phase::Idle);
    };
    record(cx);
    let tab = until(cx, "the meeting", |cx| cx.debug_bounds("transcript"));
    cx.simulate_click(tab.center(), Modifiers::default());
    until(cx, "the progress", |cx| cx.debug_bounds("transcribing"));
    answer.send(heard(&["Good", "morning."])).unwrap();
    until(cx, "the transcript", |cx| cx.debug_bounds("turn-0"));
    assert!(said(&store, &note).contains("Good morning."));
    until(cx, "the progress to end", |cx| {
        cx.debug_bounds("transcribing").is_none().then_some(())
    });

    // The server says all of the file, and the note keeps what it had.
    record(cx);
    answer
        .send(heard(&[
            "Not", "this", "again,", "nor", "this", "or", "this", "or", "that", "or", "that", "or",
            "that", "or", "that", "but", "this", "one", "here", "is", "new.",
        ]))
        .unwrap();
    let both = until(cx, "the rest", |_| {
        let said = said(&store, &note);
        said.contains("new.").then_some(said)
    });
    assert!(both.contains("Good morning."), "{both}");
    assert!(!both.contains("again,"), "{both}");

    let retry = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            transcriber::transcriber(cx).update(cx, |transcriber, cx| {
                transcriber.start(note.clone(), None, cx)
            });
        });
    };
    let done = |cx: &mut VisualTestContext| {
        until(cx, "the transcriber", |cx| {
            cx.update(|_, cx| {
                let transcriber = transcriber::transcriber(cx);
                transcriber.read(cx).progress(&note).is_none().then_some(())
            })
        });
    };
    retry(cx);
    answer.send(heard(&["All", "of", "it."])).unwrap();
    done(cx);
    // All the recording again takes the place of what there was.
    assert_eq!(said(&store, &note), "All of it.");
}

fn choose_live(store: &Store, address: &str) {
    let address = serde_json::json!({ "base_url": address, "api_key": "key" });
    store.block_on(|db| async move {
        for (key, value) in [
            ("current_stt_provider", "custom".into()),
            ("current_stt_model", "nova-3".into()),
            ("ai_provider:stt:custom", address),
        ] {
            store::set_setting(&db, key, value).await.unwrap();
        }
    });
}

#[gpui::test]
fn what_is_said_shows_while_it_is_recorded(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    let (say, lines) = std::sync::mpsc::channel();
    choose_live(&store, &serve_live(lines).unwrap());
    let note = write_note(cx, &store, &shell, "First", "a");
    click(cx, "record");
    wait_for_phase(cx, Phase::Recording);
    let tab = until(cx, "the meeting", |cx| cx.debug_bounds("transcript"));
    cx.simulate_click(tab.center(), Modifiers::default());
    until(cx, "it to listen", |cx| cx.debug_bounds("listening"));
    let just_said = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| recorder(cx).read(cx).just_said(0).join("|"))
    };

    say.send(say_live("Good mor", 0., false)).unwrap();
    until(cx, "a guess", |cx| {
        (just_said(cx) == "Good mor").then_some(())
    });
    assert!(cx.debug_bounds("just-said").is_some());
    assert_eq!(said(&store, &note), "");

    say.send(say_live("Good morning everyone.", 0., true))
        .unwrap();
    say.send(say_live("Shall we start?", 0.5, true)).unwrap();
    until(cx, "the transcript", |_| {
        said(&store, &note).contains("everyone.").then_some(())
    });
    until(cx, "the turn", |cx| cx.debug_bounds("turn-0"));
    say.send(say_live("I can", 0.9, false)).unwrap();
    until(cx, "words in the order they were said", |cx| {
        just_said(cx).ends_with("start? I can").then_some(())
    });
    say.send(say_live("I can wait.", 0.9, true)).unwrap();

    std::thread::sleep(Duration::from_millis(500));
    click(cx, "record-stop");
    wait_for_phase(cx, Phase::Idle);
    assert_eq!(
        said(&store, &note),
        "Good morning everyone. Shall we start? I can wait."
    );
    // Nothing was missed, so the recording is not read again.
    cx.update(|_, cx| {
        let transcriber = transcriber::transcriber(cx);
        assert!(transcriber.read(cx).progress(&note).is_none());
    });
    let (pending, ended): (i64, i64) = store.block_on(|db| async move {
        sqlx::query_as(
            "SELECT (SELECT COUNT(*) FROM transcript_live_deltas),
               (SELECT COUNT(*) FROM transcripts
                WHERE deleted_at IS NULL AND ended_at_ms > started_at_ms)",
        )
        .fetch_one(db.pool())
        .await
        .unwrap()
    });
    assert_eq!((pending, ended), (0, 1));
}

#[gpui::test]
fn what_the_live_transcription_missed_comes_from_the_recording(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    let answer = Arc::new(std::sync::Mutex::new((401, "{}".to_owned())));
    let given = answer.clone();
    choose_live(
        &store,
        &serve_speech(move || given.lock().unwrap().clone()).unwrap(),
    );
    let note = write_note(cx, &store, &shell, "First", "a");
    click(cx, "record");
    wait_for_phase(cx, Phase::Recording);
    let tab = until(cx, "the meeting", |cx| cx.debug_bounds("transcript"));
    cx.simulate_click(tab.center(), Modifiers::default());
    until(cx, "what holds it back", |cx| cx.debug_bounds("hindrance"));
    std::thread::sleep(Duration::from_millis(1500));

    let whole: serde_json::Value = serde_json::from_str(&say_live("All of it.", 0., true)).unwrap();
    let whole = serde_json::json!({
        "metadata": {},
        "results": { "channels": [whole["channel"]] },
    });
    *answer.lock().unwrap() = (200, whole.to_string());
    click(cx, "record-stop");
    wait_for_phase(cx, Phase::Idle);
    until(cx, "the transcript", |_| {
        (said(&store, &note) == "All of it.").then_some(())
    });
}

#[gpui::test]
fn a_recording_that_fails_to_be_transcribed_is_kept(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    let note = write_note(cx, &store, &shell, "First", "a");
    let folder = store.files().resolve_session_dir(&note).unwrap();
    std::fs::create_dir_all(&folder).unwrap();
    write_call(&folder.join("audio.wav"), 1).unwrap();
    let failures = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let heard = failures.clone();
    cx.update(|_, cx| {
        cx.subscribe(&transcriber::transcriber(cx), move |_, event, _| {
            if let transcriber::TranscriberEvent::Failed(text) = event {
                heard.borrow_mut().push(text.clone());
            }
        })
        .detach();
    });
    let fail = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            transcriber::transcriber(cx).update(cx, |transcriber, cx| {
                transcriber.start(note.clone(), None, cx);
            });
        });
        until(cx, "the failure", |_| failures.borrow_mut().pop())
    };
    assert_eq!(
        fail(cx),
        "No transcription provider is set up, so only the sound was kept."
    );
    let address = serve_speech(|| (400, r#"{"error":{"message":"bad"}}"#.into())).unwrap();
    choose_server(&store, &address);
    let reason = fail(cx);
    assert!(reason.starts_with("Transcription failed: "), "{reason}");
    assert_eq!(said(&store, &note), "");
    assert!(store::recording(&store.files(), &note).unwrap().is_some());
}

fn choose_model(store: &Store, address: &str) {
    let address = serde_json::json!({ "base_url": address, "api_key": "key" });
    store.block_on(|db| async move {
        for (key, value) in [
            ("current_llm_provider", "custom".into()),
            ("current_llm_model", "tiny".into()),
            ("ai_provider:llm:custom", address),
        ] {
            store::set_setting(&db, key, value).await.unwrap();
        }
    });
}

fn is_about_tasks(question: &str) -> bool {
    question.contains(anlg_note_summaries::ACTION_ITEMS_PROMPT)
}

fn summary_of(store: &Store, note: &str) -> String {
    let note = note.to_owned();
    let pages = store.block_on(|db| async move { store::load_note(&db, &note, true).await });
    let mut pages = pages.unwrap().pages.unwrap().into_iter();
    pages
        .find(|page| page.kind == PageKind::Summary)
        .map(|page| page.body.to_string())
        .unwrap_or_default()
}

/// Gives a note a recording and what the server heard in it.
fn hear(cx: &mut VisualTestContext, store: &Store, note: &str, words: &str) {
    let words: Vec<_> = words.split(' ').collect();
    let answer = heard(&words);
    choose_server(store, &serve_speech(move || answer.clone()).unwrap());
    let folder = store.files().resolve_session_dir(note).unwrap();
    std::fs::create_dir_all(&folder).unwrap();
    write_call(&folder.join("audio.wav"), 1).unwrap();
    cx.update(|_, cx| {
        transcriber::transcriber(cx).update(cx, |transcriber, cx| {
            transcriber.start(note.to_owned(), None, cx);
        });
    });
}

const MEETING: &str = "Good morning everyone, the launch moves to the fifteenth of January \
    because the approval of the final text is still missing and Ana sends it tomorrow, \
    and then the team in charge of the launch reads it one last time";
const SUMMARY: &str = "# Launch\n\n- The launch moves to January 15.\n- Ana sends the final text.";

#[gpui::test]
fn a_meeting_is_summarized_and_written_again_with_what_is_asked(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    let (tell, asked) = std::sync::mpsc::channel();
    let address = serve_model(move |question| {
        if is_about_tasks(question) {
            return Answer::Write(r#"{"items":[]}"#.into());
        }
        tell.send(question.to_owned()).unwrap();
        Answer::Write(if question.contains("in Spanish") {
            "# Lanzamiento\n\n- El lanzamiento pasa al 15 de enero.".into()
        } else {
            SUMMARY.into()
        })
    });
    choose_model(&store, &address.unwrap());
    let note = write_note(cx, &store, &shell, "First", "budget");
    hear(cx, &store, &note, MEETING);
    until(cx, "the summary", |_| {
        summary_of(&store, &note)
            .contains("Ana sends the final text.")
            .then_some(())
    });
    let question = asked.recv().unwrap();
    assert!(question.contains("fifteenth of January"), "{question}");
    assert!(question.contains("budget"), "{question}");
    // The note has a title, so nobody asks for another.
    assert!(asked.try_recv().is_err());
    assert_eq!(notes(&store)[0].title, "First");

    let menu = |cx: &mut VisualTestContext, keys: &str| {
        let tab = until(cx, "the tab", |cx| cx.debug_bounds("summary-menu"));
        cx.simulate_click(tab.center(), Modifiers::default());
        cx.run_until_parked();
        cx.simulate_keystrokes(keys);
        cx.run_until_parked();
    };
    // The person was writing, so the note stayed where it was.
    assert!(cx.debug_bounds("summary-menu").is_none());
    let tab = until(cx, "the page", |cx| cx.debug_bounds("page-summary"));
    cx.simulate_click(tab.center(), Modifiers::default());
    menu(cx, "down down enter");
    until(cx, "the question", |cx| cx.debug_bounds("summary-options"));
    cx.simulate_input("in Spanish");
    click(cx, "summary-language");
    cx.simulate_input("Spanish");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    click(cx, "summary-go");
    until(cx, "the new summary", |_| {
        summary_of(&store, &note)
            .contains("El lanzamiento")
            .then_some(())
    });
    assert!(!summary_of(&store, &note).contains("Ana sends"));
    let of = note.clone();
    let state = store.block_on(|db| async move { store::load_summary_states(&db, &of).await });
    assert_eq!(state.unwrap().language, "es");
}

#[gpui::test]
fn a_meeting_is_transcribed_and_summarized_by_the_models_of_the_computer(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    let computer = cx.update(|_, cx| cx.global::<FakeComputer>().clone());
    let heard = heard_here(MEETING);
    let text = serve_model(|question| {
        Answer::Write(if is_about_tasks(question) {
            r#"{"items":[]}"#.into()
        } else {
            SUMMARY.into()
        })
    });
    {
        let mut shelf = computer.shelf();
        shelf
            .here
            .extend([Model::Speech(SPEECH), Model::Text(TEXT)]);
        shelf.speech = Some(serve_speech(move || (200, heard.clone())).unwrap());
        shelf.text = Some((text.unwrap(), 8_192));
    }
    let (note, store_) = (write_note(cx, &store, &shell, "First", ""), store.clone());
    cx.update(|_, cx| {
        for model in [Model::Speech(SPEECH), Model::Text(TEXT)] {
            models::choose(&model, For::Notes, cx);
        }
    });
    until(cx, "the choice", |_| {
        let ready = store_.block_on(|db| async move { store::has_text_model(&db).await });
        ready.unwrap().then_some(())
    });

    click(cx, "record");
    wait_for_phase(cx, Phase::Recording);
    // Its memory is for the transcription of the meeting.
    std::thread::sleep(Duration::from_millis(1500));
    click(cx, "record-stop");
    until(cx, "the summary", |_| {
        let done = summary_of(&store, &note).contains("Ana sends the final text.");
        done.then_some(())
    });
    assert!(said(&store, &note).contains("fifteenth of January"));
    let shelf = computer.shelf();
    assert!(shelf.served.iter().all(|(whose, _)| *whose == For::Notes));
    assert!(!shelf.served.is_empty() && !shelf.written_with.is_empty());
}

#[gpui::test]
fn a_short_meeting_is_only_summarized_when_asked(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    choose_model(
        &store,
        &serve_model(|question| {
            Answer::Write(if is_about_tasks(question) {
                r#"{"items":[]}"#.into()
            } else {
                "They said good morning and left.".into()
            })
        })
        .unwrap(),
    );
    let left_out = Rc::new(std::cell::RefCell::new(Vec::new()));
    let heard = left_out.clone();
    cx.update(|_, cx| {
        cx.subscribe(&summarizer::summarizer(cx), move |_, event, _| {
            if let SummarizerEvent::LeftOut { why, .. } = event {
                heard.borrow_mut().push(*why);
            }
        })
        .detach();
    });
    let note = write_note(cx, &store, &shell, "First", "a");
    hear(cx, &store, &note, "Good morning.");
    until(cx, "it to be left out", |_| {
        (*left_out.borrow() == [LeftOut::TooShort]).then_some(())
    });
    assert_eq!(summary_of(&store, &note), "");
    let tab = until(cx, "the tab", |cx| cx.debug_bounds("summary"));
    cx.simulate_click(tab.center(), Modifiers::default());
    until(cx, "the offer", |cx| cx.debug_bounds("summary-write"));
    click(cx, "summary-write");
    until(cx, "the summary", |_| {
        summary_of(&store, &note)
            .contains("They said good morning")
            .then_some(())
    });
    until(cx, "its tab", |cx| cx.debug_bounds("summary-menu"));
}

#[gpui::test]
fn a_summary_can_be_stopped_and_tried_again_after_it_fails(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    let next = Arc::new(std::sync::Mutex::new(Answer::Refuse(401)));
    let given = next.clone();
    let address = serve_model(move |question| match &*given.lock().unwrap() {
        _ if is_about_tasks(question) => Answer::Write(r#"{"items":[]}"#.into()),
        answer => answer.clone(),
    });
    choose_model(&store, &address.unwrap());
    let note = write_note(cx, &store, &shell, "First", "a");
    hear(cx, &store, &note, MEETING);
    let tab = until(cx, "the tab", |cx| cx.debug_bounds("summary"));
    cx.simulate_click(tab.center(), Modifiers::default());
    until(cx, "the failure", |cx| cx.debug_bounds("summary-retry"));

    *next.lock().unwrap() = Answer::Begin("# Launch\n\n- The launch moves to January".into());
    click(cx, "summary-retry");
    until(cx, "some text", |cx| {
        cx.update(|_, cx| {
            let summarizer = summarizer::summarizer(cx).read(cx);
            let text = &summarizer.writing(&note)?.text;
            text.contains("January").then_some(())
        })
    });
    until(cx, "the progress", |cx| cx.debug_bounds("summary-status"));
    click(cx, "summary-stop");
    until(cx, "it to stop", |cx| cx.debug_bounds("summary-write"));
    assert!(!summary_of(&store, &note).contains("January"));

    *next.lock().unwrap() = Answer::Write(SUMMARY.into());
    click(cx, "summary-write");
    until(cx, "the summary", |_| {
        summary_of(&store, &note)
            .contains("Ana sends the final text.")
            .then_some(())
    });
}
