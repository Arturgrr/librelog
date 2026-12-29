use chrono::Utc;
use gpui::{Context, Entity, Render, SharedString, Subscription, Window, div, prelude::*, px};

use super::{
    dialog::Dialog,
    overlays::{Overlays, succeeded},
    page::{Page, page_title},
};
use crate::{
    i18n::{day, fill, plural, time_text, tr},
    library::Library,
    store::{self, Store, TrashedNote},
    ui::{
        components::{TEXT, TEXT_XS, danger_button, empty_state, text_button, title_or_untitled},
        theme::{MEDIUM, radius, theme},
    },
};

/// The deleted notes, which can still come back.
pub struct TrashPage {
    library: Entity<Library>,
    overlays: Entity<Overlays>,
    _library: Subscription,
}

impl TrashPage {
    pub fn new(
        library: Entity<Library>,
        overlays: Entity<Overlays>,
        cx: &mut Context<Self>,
    ) -> Self {
        let changed = cx.observe(&library, |_, _, cx| cx.notify());
        Self {
            library,
            overlays,
            _library: changed,
        }
    }

    fn restore(&mut self, id: String, cx: &mut Context<Self>) {
        let work = cx
            .global::<Store>()
            .spawn(move |db| async move { store::restore_note(&db, &id).await });
        self.overlays.update(cx, |overlays, cx| {
            overlays.watch(work, tr("Could not restore the note."), cx);
        });
    }

    fn ask_delete(&mut self, id: String, title: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.ask(
            fill(tr("Delete \"{title}\" forever?"), "title", title),
            tr("The note and its recording will be deleted. This can't be undone."),
            tr("Delete forever"),
            tr("That didn't work. Try again."),
            Some(id),
            window,
            cx,
        );
    }

    fn ask_empty(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask(
            tr("Empty Trash?"),
            tr("Every note in the Trash and its recording will be deleted. This can't be undone."),
            tr("Empty Trash"),
            tr("Some notes could not be deleted. Try again."),
            None,
            window,
            cx,
        );
    }

    /// Asks before deleting a note for good, or all of them.
    fn ask(
        &mut self,
        title: SharedString,
        description: SharedString,
        confirm: SharedString,
        failed: SharedString,
        note: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let run = move |_: String, _: &mut Window, cx: &mut gpui::App| {
            let store = cx.global::<Store>();
            let (files, note) = (store.files(), note.clone());
            let work = store.spawn(move |db| async move {
                match note {
                    Some(id) => store::delete_forever(&db, &files, &id).await,
                    None => store::empty_trash(&db, &files).await,
                }
            });
            let failed = failed.clone();
            cx.spawn(async move |_| {
                if succeeded(work).await {
                    Ok(())
                } else {
                    Err(failed)
                }
            })
        };
        let dialog = cx
            .new(|cx| Dialog::new(title, description, confirm, std::rc::Rc::new(run), cx).danger());
        self.overlays
            .update(cx, |overlays, cx| overlays.open_dialog(dialog, window, cx));
    }

    fn render_note(
        &self,
        note: &TrashedNote,
        first: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = theme(window);
        let title = title_or_untitled(&note.title);
        let left = plural(
            tr("{daysLeft, plural, one {# day left} other {# days left}}"),
            note.days_left(Utc::now()) as usize,
        );
        let detail = match note.deleted_at {
            Some(date) => {
                let on = format!(
                    "{} {}",
                    day(date.date_naive(), true),
                    time_text(date.time())
                );
                format!(
                    "{} · {left}",
                    fill(tr("Deleted {deletedOn}"), "deletedOn", &on)
                )
            }
            None => left.to_string(),
        };
        let (restored, deleted, name) = (note.id.clone(), note.id.clone(), title.clone());
        div()
            .px(px(14.))
            .py_3()
            .flex()
            .items_center()
            .gap_4()
            .when(!first, |view| {
                view.border_t_1().border_color(colors.border_muted)
            })
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .line_height(px(20.))
                    .child(
                        div()
                            .truncate()
                            .text_size(TEXT)
                            .font_weight(MEDIUM)
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(TEXT_XS)
                            .text_color(colors.text_muted)
                            .child(detail),
                    ),
            )
            .child(
                text_button(
                    SharedString::from(format!("restore-{}", note.id)),
                    tr("Restore"),
                    window,
                )
                .flex_shrink_0()
                .on_click(cx.listener(move |this, _, _, cx| this.restore(restored.clone(), cx))),
            )
            .child(
                danger_button(
                    SharedString::from(format!("delete-{}", note.id)),
                    tr("Delete forever"),
                    window,
                )
                .flex_shrink_0()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.ask_delete(deleted.clone(), &name, window, cx);
                })),
            )
    }
}

impl Render for TrashPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let library = self.library.read(cx);
        let (loaded, contents) = (library.loaded(), library.contents());
        let notes: Vec<_> = contents
            .trash
            .iter()
            .enumerate()
            .map(|(index, note)| self.render_note(note, index == 0, window, cx))
            .collect();
        let empty = notes.is_empty();
        Page::new("trash-page")
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_4()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(page_title(tr("Trash")))
                            .child(
                                div()
                                    .text_size(TEXT)
                                    .line_height(px(20.))
                                    .text_color(colors.text_muted)
                                    .child(tr("Deleted notes stay here with their recordings for 30 days, then they are deleted for good.")),
                            ),
                    )
                    .when(!empty, |view| {
                        view.child(
                            text_button("empty-trash", tr("Empty Trash"), window)
                                .flex_shrink_0()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.ask_empty(window, cx);
                                })),
                        )
                    }),
            )
            .when(!empty, |view| {
                view.child(
                    div()
                        .rounded(radius::LG)
                        .border_1()
                        .border_color(colors.border_base)
                        .children(notes),
                )
            })
            .when(empty && loaded, |view| {
                view.child(empty_state(
                    "TrashIcon",
                    tr("The Trash is empty."),
                    None,
                    window,
                ))
            })
    }
}
