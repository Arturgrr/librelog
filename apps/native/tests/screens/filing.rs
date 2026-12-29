//! What a note is filed as, the summary of a contact and the format learned
//! from examples.

use std::path::Path;

use gpui::{HeadlessAppContext, WindowHandle};
use librelog_native::{
    store::{Store, create_note_type, set_note_type},
    summarizer::summarizer,
    ui::theme::Appearance,
    views::Shell,
};

use super::{capture, click, press, settle};

pub fn pages(
    cx: &mut HeadlessAppContext,
    window: WindowHandle<Shell>,
    appearance: Appearance,
    out: &Path,
) {
    let picture = |cx: &mut HeadlessAppContext, name: &str| {
        settle(cx);
        let name = format!("{name}-{}.png", appearance.name());
        capture(cx, window, &out.join(name));
    };
    let store = cx.update(|cx| cx.global::<Store>().clone());
    store
        .block_on(|db| async move {
            let class = create_note_type(&db, "", "Reunião").await?;
            let weekly = create_note_type(&db, &class, "Semanal").await?;
            create_note_type(&db, &class, "Decisão").await?;
            create_note_type(&db, "", "Aula").await?;
            set_note_type(&db, "s1", &class, &weekly).await
        })
        .unwrap();
    cx.update(|cx| {
        summarizer(cx).update(cx, |summarizer, cx| {
            let folders = vec!["Casa".into(), "Trabalho/Contratações".into()];
            summarizer.suggest_folders("s1", folders, cx);
        });
    });
    click(cx, window, 80., 151.);
    // Each setup before this left a note at the top.
    let first = match appearance {
        Appearance::Dark => 200.,
        _ => 260.,
    };
    click(cx, window, 340., first);
    picture(cx, "note-filing");
    click(cx, window, 1176., 24.);
    press(cx, window, "down enter");
    picture(cx, "note-info");
    press(cx, window, "l i");
    picture(cx, "note-info-people");
    press(cx, window, "escape");
    click(cx, window, 80., 307.);
    picture(cx, "folder-page");
    click(cx, window, 1151., 54.);
    press(cx, window, "down enter");
    picture(cx, "folder-edit");
    press(cx, window, "escape");
    click(cx, window, 80., 467.);
    click(cx, window, 340., 98.);
    picture(cx, "contact-writing");
    click(cx, window, 340., 289.);
    picture(cx, "contact-empty");
    click(cx, window, 80., 497.);
    click(cx, window, 340., 735.);
    picture(cx, "note-types");
    click(cx, window, 340., 98.);
    picture(cx, "format");
    click(cx, window, 1000., 85.);
    press(cx, window, "R e s u m o");
    picture(cx, "format-examples");
    press(cx, window, "escape");
}
