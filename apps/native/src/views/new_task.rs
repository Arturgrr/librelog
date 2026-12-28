use gpui::{Context, Entity, EventEmitter, Render, Subscription, Window, div, prelude::*};

use super::{
    overlays::{Anchor, Overlays, succeeded},
    place_picker::PlacePicker,
    task_list::place_button,
};
use crate::{
    i18n::tr,
    library::Library,
    store::{self, Place, Store},
    ui::{
        components::{TEXT, button, field},
        input::{InputEvent, TextInput},
    },
};

pub enum NewTaskEvent {
    Added(Place),
}

/// Writes a task for today. On a folder's page it goes there.
pub struct NewTask {
    library: Entity<Library>,
    overlays: Entity<Overlays>,
    input: Entity<TextInput>,
    place: Place,
    asks_place: bool,
    anchor: Anchor,
    _typed: Subscription,
}

impl EventEmitter<NewTaskEvent> for NewTask {}

impl NewTask {
    pub fn new(
        library: Entity<Library>,
        overlays: Entity<Overlays>,
        folder: Option<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            TextInput::new(tr("Add a task for today..."), cx)
                .inline()
                .text_size(TEXT)
                .label(tr("New task"))
        });
        let typed = cx.subscribe(&input, |this, _, event, cx| {
            if matches!(event, InputEvent::Submitted) {
                this.add(cx);
            }
        });
        Self {
            library,
            overlays,
            input,
            asks_place: folder.is_none(),
            place: folder.map_or(Place::Nowhere, Place::Folder),
            anchor: Anchor::default(),
            _typed: typed,
        }
    }

    fn add(&mut self, cx: &mut Context<Self>) {
        let text = self.input.read(cx).buffer.text.trim().to_owned();
        if text.is_empty() {
            return;
        }
        self.input
            .update(cx, |input, cx| input.set_text(String::new(), cx));
        let place = if self.asks_place {
            std::mem::take(&mut self.place)
        } else {
            self.place.clone()
        };
        cx.emit(NewTaskEvent::Added(place.clone()));
        let (written, there) = (text.clone(), place.clone());
        let work = cx
            .global::<Store>()
            .spawn(move |db| async move { store::add_task(&db, &written, &there).await });
        cx.spawn(async move |this, cx| {
            if succeeded(work).await {
                return;
            }
            let _ = this.update(cx, |this, cx| {
                // Gives back what was written, unless something else was since.
                if this.input.read(cx).buffer.text.is_empty() {
                    this.input.update(cx, |input, cx| input.set_text(text, cx));
                    this.place = place;
                }
                this.overlays.update(cx, |overlays, cx| {
                    overlays.say_failed(tr("Could not save the task."), cx);
                });
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn choose_place(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (this, library) = (cx.weak_entity(), self.library.clone());
        let (place, position) = (self.place.clone(), self.anchor.below());
        let picker = cx.new(|cx| {
            PlacePicker::new(
                library,
                place,
                move |place, _, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.place = place;
                        cx.notify();
                    });
                },
                cx,
            )
        });
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_at(position, picker, window, cx);
        });
    }
}

impl Render for NewTask {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .gap_2()
            .child(field(self.input.clone(), None, window))
            .when(self.asks_place, |view| {
                view.child(
                    place_button("new-task-place", &self.place, &self.anchor, window)
                        .on_click(cx.listener(|this, _, window, cx| this.choose_place(window, cx))),
                )
            })
            .child(
                button("add-task", tr("Add"), "PlusIcon", window)
                    .flex_shrink_0()
                    .on_click(cx.listener(|this, _, _, cx| this.add(cx))),
            )
    }
}
