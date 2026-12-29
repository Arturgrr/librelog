use super::*;
use crate::capture::{CaptureKind, testing::FakeOutside as FakeScreen};

fn move_to(
    cx: &mut VisualTestContext,
    from: gpui::Point<gpui::Pixels>,
    to: gpui::Point<gpui::Pixels>,
) {
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    let near = from + point(px(8.), px(0.));
    cx.simulate_mouse_move(near, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
}

#[gpui::test]
fn a_folder_keeps_files_and_shows_what_was_put_in_it(cx: &mut TestAppContext) {
    let (folder, store, shell, cx) = open(cx);
    make_folders(&store, &["Work", "Work/A"]);
    let screen: FakeScreen = cx.update(|_, cx| cx.global::<Screen>().0.clone());
    let shot = screen.takes(CaptureKind::Screenshot, "Home", 1_000);
    let id = shot.id.clone();
    store.block_on(|db| async move {
        store::add_capture_folder(&db, &id, "Work/A").await.unwrap();
    });
    click(cx, "folder-Work");
    click(cx, "folder-materials");
    let file = folder.path().join("plan.txt");
    std::fs::write(&file, "what we will do").unwrap();
    shell.update(cx, |shell, cx| {
        let page = shell.open_folder().unwrap();
        let materials = page.update(cx, |page, cx| page.materials(cx));
        materials.update(cx, |materials, cx| materials.add(file, cx));
    });
    let kept = |store: &Store| {
        store
            .block_on(|db| async move { store::folder_materials(&db, "Work").await })
            .unwrap()
    };
    click(cx, "material-remove-0");
    until(cx, "the file to go", |_| {
        kept(&store).is_empty().then_some(())
    });

    click(cx, "folder-items");
    let row: &'static str = format!("filed-{}", shot.id).leak();
    click(cx, row);
    until(cx, "the capture", |cx| cx.debug_bounds("capture-copy"));
}

#[gpui::test]
fn a_folder_is_edited_with_what_it_gives_to_its_notes(cx: &mut TestAppContext) {
    let (_folder, store, _shell, cx) = open(cx);
    make_folders(&store, &["All", "Work", "Work/A"]);
    click(cx, "folder-Work");
    click(cx, "folder-actions");
    cx.simulate_keystrokes("down enter");
    click(cx, "folder-also");
    cx.simulate_input("all");
    cx.simulate_keystrokes("enter escape");
    click(cx, "folder-icon");
    cx.simulate_input("rocket");
    click(cx, "icon-rocket");
    click(cx, "folder-edit-name");
    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    });
    cx.simulate_input("Job");
    cx.simulate_keystrokes("enter");
    until(cx, "the new name", |_| {
        (contents(&store).folders == ["All", "Job", "Job/A"]).then_some(())
    });
    until(cx, "the dialog to go", |cx| {
        cx.debug_bounds("folder-edit").is_none().then_some(())
    });
    click(cx, "folder-Job/A");
    click(cx, "folder-note");
    until(cx, "the folders of the new note", |_| {
        let notes = notes(&store);
        (notes.first()?.folders == ["Job/A", "All"]).then_some(())
    });
}

#[gpui::test]
fn a_note_dragged_into_another_is_a_mention(cx: &mut TestAppContext) {
    let (_folder, store, shell, cx) = open(cx);
    let other = write_note(cx, &store, &shell, "Launch plan", "x");
    let note = write_note(cx, &store, &shell, "Weekly", "see ");
    let row: &'static str = format!("note-row-{other}").leak();
    let from = center(cx, row);
    let to = settled(cx, "note-editor");
    move_to(cx, from, to.origin + point(px(300.), px(20.)));
    until(cx, "the mention", |_| {
        let text = body(&store, &note).body.to_string();
        text.contains(&format!(r#""id":"{other}""#)).then_some(())
    });
    assert!(body(&store, &note).body.contains("Launch plan"));
}

#[gpui::test]
fn the_list_closes_when_its_edge_is_dragged_far_in(cx: &mut TestAppContext) {
    let (_folder, _store, _shell, cx) = open(cx);
    click(cx, "nav-contacts");
    let edge = center(cx, "list-edge");
    move_to(cx, edge, edge - point(px(100.), px(0.)));
    center(cx, "list-edge");
    move_to(cx, edge, edge - point(px(150.), px(0.)));
    let shows = |cx: &mut VisualTestContext| {
        (cx.debug_bounds("list-edge")).is_some_and(|edge| edge.size.height > px(0.))
    };
    until(cx, "the list to close", |cx| (!shows(cx)).then_some(()));
    click(cx, "nav-contacts");
    until(cx, "the list again", |cx| shows(cx).then_some(()));
}
