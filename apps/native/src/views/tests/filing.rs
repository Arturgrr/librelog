use std::sync::Mutex;

use serde_json::json;

use super::*;
use crate::summarizer::summarizer;

const FILES: &str = "You file a meeting note into folders";
const BRIEFS: &str = "You create a living relationship brief";

/// Opens the panel with the date, the type and the people of the note.
fn open_info(cx: &mut VisualTestContext) {
    click(cx, "note-more");
    cx.simulate_keystrokes("down enter");
    until(cx, "the panel", |cx| cx.debug_bounds("note-info"));
}

fn run(store: &Store, sql: &'static str) {
    store.block_on(|db| async move { sqlx::raw_sql(sql).execute(db.pool()).await.unwrap() });
}

#[gpui::test]
fn a_summary_sees_the_pictures_and_suggests_folders(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    make_folders(&store, &["Launches", "Work", "Home"]);
    let asked = Arc::new(Mutex::new(String::new()));
    let seen = asked.clone();
    let address = serve_model(move |question| {
        Answer::Write(if is_about_tasks(question) {
            r#"{"items":[]}"#.into()
        } else if question.contains(FILES) {
            r#"{"folders":["launches","Work","Home","Invented"]}"#.into()
        } else {
            *seen.lock().unwrap() = question.into();
            SUMMARY.into()
        })
    });
    choose_model(&store, &address.unwrap());
    let note = write_note(cx, &store, &shell, "Launch", "budget");
    until(cx, "the text", |_| {
        body(&store, &note).body.contains("budget").then_some(())
    });
    let file = store
        .files()
        .attachment_save(&note, b"picture", "plan.png")
        .unwrap();
    let text = json!({ "type": "doc", "content": [
        { "type": "paragraph", "content": [{ "type": "text", "text": "budget" }] },
        { "type": "image", "attrs": { "attachmentId": file.attachment_id } },
    ] });
    let of = note.clone();
    store.block_on(|db| async move {
        store::set_setting(&db, "current_llm_model", "gpt-4o".into())
            .await
            .unwrap();
        sqlx::query("UPDATE session_documents SET body = ? WHERE session_id = ? AND kind = 'note'")
            .bind(text.to_string())
            .bind(of)
            .execute(db.pool())
            .await
            .unwrap();
    });
    hear(cx, &store, &note, MEETING);
    click(cx, "dismiss-Home");
    let question = asked.lock().unwrap().clone();
    assert!(question.contains("Attached note images are included"));
    assert!(question.contains("data:image/png;base64,"), "{question}");

    click(cx, "suggested-Launches");
    let folders = |of: &[&str]| (notes(&store)[0].folders == of).then_some(());
    until(cx, "the folder", |_| folders(&["Launches"]));
    until(cx, "the rest", |cx| {
        (cx.debug_bounds("suggested-Launches").is_none()
            && cx.debug_bounds("suggested-Home").is_none())
        .then_some(())
    });
    assert!(cx.debug_bounds("suggested-Invented").is_none());
    click(cx, "suggested-all");
    until(cx, "the folders", |_| folders(&["Launches", "Work"]));

    // The summary starts with the title of the note, and goes on doing so.
    assert!(summary_of(&store, &note).contains(r#""text":"Launch""#));
    let of = note.clone();
    store
        .block_on(|db| async move { store::rename_note(&db, &of, "Release").await })
        .unwrap();
    let summary = summary_of(&store, &note);
    assert!(summary.contains(r#""text":"Release""#), "{summary}");
    assert!(!summary.contains(r#""text":"Launch""#), "{summary}");
}

#[gpui::test]
fn suggested_folders_are_taken_at_once_when_the_person_wants(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    let address = serve_model(|question| {
        Answer::Write(if is_about_tasks(question) {
            r#"{"items":[]}"#.into()
        } else if question.contains(FILES) {
            r#"{"folders":["New one"]}"#.into()
        } else {
            SUMMARY.into()
        })
    });
    choose_model(&store, &address.unwrap());
    store.block_on(|db| async move {
        for key in ["summary_suggest_new_tags", "summary_accept_tags"] {
            store::set_setting(&db, key, true.into()).await.unwrap();
        }
    });
    let note = write_note(cx, &store, &shell, "First", "budget");
    hear(cx, &store, &note, MEETING);
    until(cx, "the folder", |_| {
        (notes(&store)[0].folders == ["New one"]).then_some(())
    });
    cx.update(|_, cx| {
        assert!(summarizer(cx).read(cx).suggested_folders(&note).is_empty());
    });
}

#[gpui::test]
fn a_note_gets_a_type_that_is_made_on_the_way(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    let note = write_note(cx, &store, &shell, "First", "");
    let types = |store: &Store| {
        let note = note.clone();
        store
            .block_on(|db| async move { store::load_note_types(&db, Some(&note)).await })
            .unwrap()
    };
    let name = |id: &str| types(&store).find(id).map(|it| it.name.clone());
    open_info(cx);
    for (button, text) in [("note-type", "Class"), ("note-subtype", "Maths")] {
        click(cx, button);
        cx.run_until_parked();
        cx.simulate_input(text);
        cx.simulate_keystrokes("enter");
        until(cx, text, |_| {
            let (kind, sub) = types(&store).chosen;
            let chosen = if button == "note-type" { kind } else { sub };
            (name(&chosen).as_deref() == Some(text)).then_some(())
        });
    }

    cx.simulate_keystrokes("escape");
    click(cx, "nav-templates");
    click(cx, "note-types-row");
    until(cx, "the types", |cx| cx.debug_bounds("rename-Class"));
    click(cx, "rename-Class");
    cx.run_until_parked();
    cx.simulate_input("Lesson");
    cx.simulate_keystrokes("enter");
    until(cx, "the new name", |_| {
        (name(&types(&store).chosen.0)? == "Lesson").then_some(())
    });
    until(cx, "it on screen", |cx| cx.debug_bounds("delete-Lesson"));
    click(cx, "delete-Lesson");
    until(cx, "the question", |cx| cx.debug_bounds("dialog"));
    cx.simulate_keystrokes("tab enter");
    until(cx, "it to go", |_| {
        types(&store).list.is_empty().then_some(())
    });
}

#[gpui::test]
fn the_summary_of_a_contact_leaves_locked_notes_out(cx: &mut TestAppContext) {
    let (_folder, store, _shell, cx) = open(cx);
    let asked = Arc::new(Mutex::new(Vec::new()));
    let seen = asked.clone();
    let works = Arc::new(Mutex::new(false));
    let working = works.clone();
    let address = serve_model(move |question| {
        assert!(question.contains(BRIEFS));
        seen.lock().unwrap().push(question.to_owned());
        if *working.lock().unwrap() {
            Answer::Write(r#"{"facts":["Leads design","Sends the text","Lives in Recife"]}"#.into())
        } else {
            Answer::Refuse(401)
        }
    });
    choose_model(&store, &address.unwrap());
    run(
        &store,
        "INSERT INTO humans (id, owner_user_id, name) VALUES ('ana', 'me', 'Ana');
         INSERT INTO sessions (id, title, locked) VALUES ('a', 'Open', 0), ('b', 'Secret', 1);
         INSERT INTO session_documents (id, session_id, kind, body, body_format)
           VALUES ('a', 'a', 'note', 'the open plan', 'markdown'),
                  ('b', 'b', 'note', 'the hidden plan', 'markdown');
         INSERT INTO session_participants (id, session_id, human_id, source)
           VALUES ('pa', 'a', 'ana', 'manual'), ('pb', 'b', 'ana', 'manual');",
    );
    click(cx, "nav-contacts");
    click(cx, "contact-ana");
    until(cx, "the refusal", |cx| cx.debug_bounds("facts-again"));
    *works.lock().unwrap() = true;
    click(cx, "facts-again");
    let facts = || {
        let contacts = store.block_on(|db| async move { store::load_contacts(&db).await });
        contacts.unwrap().person("ana").unwrap().facts.clone()
    };
    until(cx, "the facts", |_| (facts().len() == 3).then_some(()));
    let asked = asked.lock().unwrap();
    assert!(asked.iter().all(|it| it.contains("the open plan")));
    assert!(
        !asked
            .iter()
            .any(|it| it.contains("hidden") || it.contains("Secret"))
    );
}

#[gpui::test]
fn the_format_is_learned_from_examples_and_read_before_it_is_kept(cx: &mut TestAppContext) {
    let (_folder, store, _shell, cx) = open(cx);
    let address = serve_model(|question| {
        assert!(question.contains("my favourite summary"));
        Answer::Write(
            r##"{"formatRequirements":"# Format Requirements\n\n- Short bullets"}"##.into(),
        )
    });
    click(cx, "nav-templates");
    click(cx, "format-examples");
    until(cx, "the dialog", |cx| cx.debug_bounds("examples"));
    cx.simulate_input("my favourite summary");
    cx.run_until_parked();
    // There is no model yet.
    click(cx, "examples-learn");
    until(cx, "the reason", |cx| cx.debug_bounds("examples-error"));
    choose_model(&store, &address.unwrap());
    click(cx, "examples-learn");
    until(cx, "the dialog to go", |cx| {
        cx.debug_bounds("examples").is_none().then_some(())
    });
    let format = || {
        let templates = store.block_on(|db| async move { store::load_templates(&db).await });
        templates.unwrap().format
    };
    assert_eq!(format(), "");
    click(cx, "format-save");
    until(cx, "the format", |_| {
        (format() == "- Short bullets").then_some(())
    });
}

#[gpui::test]
fn a_meeting_has_a_date_and_people(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    let note = write_note(cx, &store, &shell, "First", "");
    run(
        &store,
        "INSERT INTO humans (id, name, owner_user_id) VALUES ('lia', 'Lia Reis', 'me')",
    );
    let info = |store: &Store| {
        let note = note.clone();
        store
            .block_on(|db| async move { store::load_meeting_info(&db, &note).await })
            .unwrap()
    };
    let people = |store: &Store| -> Vec<String> {
        let people = info(store).people;
        people.into_iter().map(|it| it.name).collect()
    };
    open_info(cx);
    until(cx, "the panel to be read", |cx| {
        cx.debug_bounds("note-date-edit")
    });
    click(cx, "note-people");
    cx.simulate_input("lia");
    until(cx, "the offer", |cx| cx.debug_bounds("offer-Lia Reis"));
    cx.simulate_keystrokes("down enter");
    until(cx, "the first", |_| {
        (people(&store).last()? == "Lia Reis").then_some(())
    });
    cx.simulate_input("Rui");
    cx.simulate_keystrokes("tab");
    click(cx, "person-remove-Lia Reis");
    until(cx, "only the new one", |_| {
        let people = people(&store);
        (people.contains(&"Rui".into()) && !people.contains(&"Lia Reis".into())).then_some(())
    });
    until(cx, "their chip", |cx| cx.debug_bounds("person-Rui"));
    click(cx, "note-people");
    cx.simulate_keystrokes("backspace");
    until(cx, "nobody", |_| {
        (!people(&store).contains(&"Rui".into())).then_some(())
    });

    click(cx, "note-date-edit");
    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    });
    cx.simulate_input("2026-07-02 25:00");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(cx.debug_bounds("note-date-save").is_some());
    cx.simulate_keystrokes("backspace backspace backspace backspace backspace");
    cx.simulate_input("09:30");
    cx.simulate_keystrokes("enter");
    until(cx, "the date", |_| {
        let at = info(&store).at?.with_timezone(&chrono::Local);
        (at.format("%Y-%m-%d %H:%M").to_string() == "2026-07-02 09:30").then_some(())
    });
}
