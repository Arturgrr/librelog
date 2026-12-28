use std::rc::Rc;

use gpui::{
    App, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, Render, Subscription,
    Window, div, prelude::*, px,
};

use super::picker::{FolderChoices, Picker, folder_choices, note_choices};
use crate::{
    i18n::tr,
    library::Library,
    store::Place,
    ui::components::{floating, segment, segments},
};

/// Chooses the folder or the note a task is in.
pub struct PlacePicker {
    folders: Entity<Picker>,
    notes: Entity<Picker>,
    in_note: bool,
    _dismissed: [Subscription; 2],
}

impl EventEmitter<DismissEvent> for PlacePicker {}

impl Focusable for PlacePicker {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.shown().focus_handle(cx)
    }
}

impl PlacePicker {
    pub fn new(
        library: Entity<Library>,
        place: Place,
        pick: impl Fn(Place, &mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        let pick = Rc::new(pick);
        let in_note = matches!(place, Place::Note { .. });
        let folders = cx.new(|cx| {
            let (library, place, pick) = (library.clone(), place.clone(), pick.clone());
            Picker::new(
                tr("Find or create a folder..."),
                tr("No folder with this name."),
                move |query, cx| {
                    let chosen = match &place {
                        Place::Folder(path) => std::slice::from_ref(path),
                        _ => &[],
                    };
                    let options = FolderChoices {
                        chosen,
                        can_create: true,
                        first: Some((tr("No folder or note"), place == Place::Nowhere)),
                        ..Default::default()
                    };
                    folder_choices(&library.read(cx).contents().folders, query, options)
                },
                move |path, window, cx| {
                    let place = if path.is_empty() {
                        Place::Nowhere
                    } else {
                        Place::Folder(path.to_owned())
                    };
                    pick(place, window, cx);
                },
                cx,
            )
            .bare()
        });
        let notes = cx.new(|cx| {
            let named = library.clone();
            Picker::new(
                tr("Find a note..."),
                tr("No note with this name."),
                move |query, cx| {
                    let chosen = match &place {
                        Place::Note { id, .. } => Some(id.as_str()),
                        _ => None,
                    };
                    note_choices(&library.read(cx).contents().notes, query, chosen)
                },
                move |id, window, cx| {
                    let contents = named.read(cx).contents();
                    if let Some(note) = contents.notes.iter().find(|note| note.id == id) {
                        let place = Place::Note {
                            id: note.id.clone(),
                            title: note.title.clone(),
                        };
                        pick(place, window, cx);
                    }
                },
                cx,
            )
            .bare()
        });
        let dismissed = [&folders, &notes]
            .map(|list| cx.subscribe(list, |_, _, _: &DismissEvent, cx| cx.emit(DismissEvent)));
        Self {
            folders,
            notes,
            in_note,
            _dismissed: dismissed,
        }
    }

    fn shown(&self) -> &Entity<Picker> {
        if self.in_note {
            &self.notes
        } else {
            &self.folders
        }
    }

    fn show(&mut self, in_note: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.in_note = in_note;
        self.shown().focus_handle(cx).focus(window, cx);
        cx.notify();
    }
}

impl Render for PlacePicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let kinds = [
            ("place-folder", tr("Folder"), false),
            ("place-note", tr("Note"), true),
        ];
        floating(window)
            .w(px(288.))
            .p(px(6.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                segments(tr("Where the task is"), window).children(kinds.map(
                    |(id, label, in_note)| {
                        segment(id, label, self.in_note == in_note, window)
                            .flex_1()
                            .text_center()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.show(in_note, window, cx);
                            }))
                    },
                )),
            )
            .child(div().child(self.shown().clone()))
    }
}
