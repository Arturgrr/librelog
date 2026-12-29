use gpui::{TestAppContext, VisualTestContext};
use serde_json::{Value, json};

use super::{body, click, contents, make_folders, open, until, write_note};
use crate::store::{self, ContactKind, Store};

const REPLACE: &str = if cfg!(target_os = "macos") {
    "cmd-h"
} else {
    "ctrl-h"
};

fn wait_for_text(
    cx: &mut VisualTestContext,
    store: &Store,
    note: &str,
    check: impl Fn(&Value) -> bool,
) -> Value {
    until(cx, "the text to be saved", |_| {
        let text = serde_json::from_str(&body(store, note).body).ok()?;
        check(&text).then_some(text)
    })
}

#[gpui::test]
fn a_note_points_to_people_notes_and_folders(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    let person = store
        .block_on(
            |db| async move { store::create_contact(&db, ContactKind::Human, "Ana Lima").await },
        )
        .unwrap();
    make_folders(&store, &["Work", "Work/Client A"]);
    let other = write_note(cx, &store, &shell, "Launch plan", "x");
    let note = write_note(cx, &store, &shell, "Weekly", "with @ana");
    until(cx, "the person", |cx| cx.debug_bounds("mention-0"));
    cx.simulate_keystrokes("enter");
    cx.simulate_input("and [[laun");
    until(cx, "the note", |cx| cx.debug_bounds("mention-0"));
    click(cx, "mention-0");
    cx.simulate_input("in #cli");
    until(cx, "the folder", |cx| cx.debug_bounds("mention-0"));
    cx.simulate_keystrokes("enter");
    let text = wait_for_text(cx, &store, &note, |text| {
        text.to_string().contains("#work/client-a")
    });
    assert_eq!(
        text["content"][0]["content"],
        json!([
            {"type": "text", "text": "with "},
            {"type": "mention-@", "attrs": {"id": person.id, "type": "human", "label": "Ana Lima"}},
            {"type": "text", "text": " and "},
            {"type": "mention-@", "attrs": {"id": other, "type": "session", "label": "Launch plan"}},
            {"type": "text", "text": " in #work/client-a "},
        ])
    );
    // A tag puts the note in its folder, made when there is none.
    cx.simulate_input("#new/one ");
    until(cx, "the folders of the note", |_| {
        let notes = contents(&store).notes;
        let folders = &notes.iter().find(|it| it.id == note)?.folders;
        (folders.len() == 2).then(|| assert_eq!(folders, &["Work/Client A", "new/one"]))
    });
}

#[gpui::test]
fn what_is_found_in_a_note_is_replaced(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    let note = write_note(cx, &store, &shell, "Weekly", "one two one");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("One more");
    cx.simulate_keystrokes(REPLACE);
    let bar = until(cx, "the bar", |cx| {
        shell.read_with(cx, |shell, cx| shell.open_view()?.read(cx).find_bar())
    });
    bar.update_in(cx, |bar, window, cx| {
        window.focus(&gpui::Focusable::focus_handle(bar, cx), cx)
    });
    cx.simulate_input("one");
    until(cx, "what is found", |cx| {
        (bar.read_with(cx, |bar, _| bar.total()) == 3).then_some(())
    });
    cx.simulate_keystrokes("enter");
    assert_eq!(bar.read_with(cx, |bar, _| bar.at()), 1);
    cx.debug_bounds("replace-one").unwrap();
    bar.update_in(cx, |bar, window, cx| {
        bar.toggle_replace(window, cx);
        bar.toggle_replace(window, cx);
    });
    cx.simulate_input("1");
    click(cx, "replace-one");
    wait_for_text(cx, &store, &note, |text| {
        text["content"][0]["content"][0]["text"] == "one two 1"
    });
    click(cx, "replace-all");
    let text = wait_for_text(cx, &store, &note, |text| {
        text["content"][0]["content"][0]["text"] == "1 two 1"
    });
    assert_eq!(text["content"][1]["content"][0]["text"], "1 more");
    assert_eq!(bar.read_with(cx, |bar, _| bar.total()), 0);
}
