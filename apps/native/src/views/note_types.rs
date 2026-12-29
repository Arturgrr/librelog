use std::{collections::HashMap, rc::Rc};

use gpui::{
    AnyElement, Context, Entity, Focusable as _, KeyDownEvent, Render, SharedString, Subscription,
    Task, Window, div, prelude::*, px,
};

use super::{
    dialog::Dialog,
    overlays::{Overlays, succeeded},
};
use crate::{
    i18n::{fill, tr},
    library::Live,
    store::{self, NoteType, NoteTypes, Store, same_name},
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, field, icon, icon_button, primary_button, raise, text_button},
        input::{InputEvent, TextInput},
        theme::{MEDIUM, radius, theme},
    },
};

/// The types and the subtypes of notes, to add, rename and delete.
pub struct NoteTypesPage {
    types: Entity<Live<NoteTypes>>,
    overlays: Entity<Overlays>,
    /// Where a new one is written, by the type it goes in.
    adding: HashMap<String, (Entity<TextInput>, Subscription)>,
    /// The one that gets another name.
    renaming: Option<(String, Entity<TextInput>, Subscription)>,
    _changes: Subscription,
}

impl NoteTypesPage {
    pub fn new(overlays: Entity<Overlays>, cx: &mut Context<Self>) -> Self {
        let types = Live::new(
            &["note_types"],
            |db| Box::pin(async move { store::load_note_types(&db, None).await }),
            cx,
        );
        Self {
            _changes: cx.observe(&types, |_, _, cx| cx.notify()),
            types,
            overlays,
            adding: HashMap::new(),
            renaming: None,
        }
    }

    fn new_name(&mut self, parent: &str, cx: &mut Context<Self>) -> Entity<TextInput> {
        if let Some((input, _)) = self.adding.get(parent) {
            return input.clone();
        }
        let (placeholder, label) = if parent.is_empty() {
            (tr("Add a type, like Class or Client"), tr("New type name"))
        } else {
            (tr("Add a subtype"), tr("New subtype name"))
        };
        let input = cx.new(|cx| {
            TextInput::new(placeholder, cx)
                .inline()
                .text_size(TEXT)
                .label(label)
        });
        let of = parent.to_owned();
        let typed = cx.subscribe(&input, move |this, _, event, cx| match event {
            InputEvent::Submitted => this.add(&of, cx),
            InputEvent::Changed => cx.notify(),
            InputEvent::Rejected => {}
        });
        self.adding
            .insert(parent.to_owned(), (input.clone(), typed));
        input
    }

    fn add(&mut self, parent: &str, cx: &mut Context<Self>) {
        let Some((input, _)) = self.adding.get(parent) else {
            return;
        };
        let (input, name) = (input.clone(), input.read(cx).buffer.text.clone());
        if name.trim().is_empty() {
            return;
        }
        let (parent, wanted) = (parent.to_owned(), name.clone());
        let work = cx.global::<Store>().spawn(|db| async move {
            store::create_note_type(&db, &parent, &wanted).await?;
            Ok(())
        });
        let overlays = self.overlays.clone();
        cx.spawn(async move |_, cx| {
            if succeeded(work).await {
                input.update(cx, |input, cx| {
                    if input.buffer.text == name {
                        input.set_text(String::new(), cx);
                    }
                });
            } else {
                overlays.update(cx, |overlays, cx| {
                    overlays.say_failed(tr("Could not add it. Please try again."), cx);
                });
            }
        })
        .detach();
    }

    fn start_rename(&mut self, kind: &NoteType, window: &mut Window, cx: &mut Context<Self>) {
        let (name, label) = (kind.name.clone(), fill(tr("Rename {0}"), "0", &kind.name));
        let input = cx.new(|cx| {
            let mut input = TextInput::new("", cx).inline().text_size(TEXT).label(label);
            input.set_text(name, cx);
            input.select_all(cx);
            input
        });
        window.focus(&input.focus_handle(cx), cx);
        let typed = cx.subscribe(&input, |this, _, event, cx| match event {
            InputEvent::Submitted => this.rename(cx),
            InputEvent::Changed => cx.notify(),
            InputEvent::Rejected => {}
        });
        self.renaming = Some((kind.id.clone(), input, typed));
        cx.notify();
    }

    /// The new name, when it is one and no other has it.
    fn new_name_of(&self, cx: &gpui::App) -> Option<(NoteType, String)> {
        let (id, input, _) = self.renaming.as_ref()?;
        let name = input.read(cx).buffer.text.trim().to_owned();
        let types = self.types.read(cx).value();
        let kind = types.find(id)?;
        let taken = types
            .under(&kind.parent)
            .any(|other| other.id != *id && same_name(&other.name, &name));
        (!name.is_empty() && !taken).then(|| (kind.clone(), name))
    }

    fn rename(&mut self, cx: &mut Context<Self>) {
        let Some((kind, name)) = self.new_name_of(cx) else {
            return;
        };
        self.renaming = None;
        cx.notify();
        if name == kind.name {
            return;
        }
        let failed = fill(tr("Could not rename \"{0}\"."), "0", &kind.name);
        let work = cx
            .global::<Store>()
            .spawn(|db| async move { store::rename_note_type(&db, &kind.id, &name).await });
        self.overlays
            .update(cx, |overlays, cx| overlays.watch(work, failed, cx));
    }

    fn ask_delete(&mut self, kind: &NoteType, window: &mut Window, cx: &mut Context<Self>) {
        let (title, left) = if kind.parent.is_empty() {
            (
                tr("Delete type \"{0}\"?"),
                tr("Its subtypes are deleted too. Notes of this type will show no type."),
            )
        } else {
            (
                tr("Delete subtype \"{0}\"?"),
                tr("Notes with this subtype will show no subtype."),
            )
        };
        let title = fill(title, "0", &kind.name);
        let id = kind.id.clone();
        let run = move |_: String, _: &mut Window, cx: &mut gpui::App| -> Task<_> {
            let id = id.clone();
            let work = cx
                .global::<Store>()
                .spawn(|db| async move { store::delete_note_type(&db, &id).await });
            cx.spawn(async move |_| {
                if succeeded(work).await {
                    Ok(())
                } else {
                    Err(tr("Could not delete it. Please try again."))
                }
            })
        };
        let dialog = cx.new(|cx| Dialog::new(title, left, tr("Delete"), Rc::new(run), cx).danger());
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_dialog(dialog, window, cx);
        });
    }

    fn render_adding(
        &mut self,
        parent: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let input = self.new_name(parent, cx);
        let empty = input.read(cx).buffer.text.trim().is_empty();
        let id = SharedString::from(format!("add-type-{parent}"));
        let button = if parent.is_empty() {
            primary_button(id.clone(), tr("Add"), window)
        } else {
            text_button(id.clone(), tr("Add"), window)
        };
        let of = parent.to_owned();
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().min_w_0().flex_1().child(field(input, None, window)))
            .child(
                button
                    .debug_selector(|| id.to_string())
                    .when(empty, |view| view.opacity(0.5).cursor_default())
                    .on_click(cx.listener(move |this, _, _, cx| this.add(&of, cx))),
            )
    }

    fn render_type(&self, kind: &NoteType, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = theme(window);
        let is_type = kind.parent.is_empty();
        let row = div()
            .id(SharedString::from(format!("type-{}", kind.id)))
            .group("type")
            .min_h(px(44.))
            .pl(px(if is_type { 16. } else { 32. }))
            .pr_3()
            .flex()
            .items_center()
            .gap_2()
            .text_size(TEXT);
        let button = |what: &str, label, name| {
            icon_button(
                SharedString::from(format!("{what}-{}", kind.id)),
                label,
                name,
                window,
            )
        };
        if let Some((_, input, _)) = self.renaming.as_ref().filter(|(id, ..)| *id == kind.id) {
            let can = self.new_name_of(cx).is_some();
            return row
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                    if event.keystroke.key == "escape" {
                        this.renaming = None;
                        cx.stop_propagation();
                        cx.notify();
                    }
                }))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .child(field(input.clone(), None, window)),
                )
                .child(
                    button("save", tr("Save"), "CheckIcon")
                        .when(!can, |view| view.opacity(0.5))
                        .on_click(cx.listener(|this, _, _, cx| this.rename(cx))),
                )
                .child(
                    button("cancel", tr("Cancel"), "Cancel01Icon").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.renaming = None;
                            cx.notify();
                        },
                    )),
                )
                .into_any_element();
        }
        let (renamed, deleted) = (kind.clone(), kind.clone());
        let name = kind.name.clone();
        row.child(
            div()
                .min_w_0()
                .flex_1()
                .truncate()
                .map(|view| {
                    if is_type {
                        view.font_weight(MEDIUM)
                    } else {
                        view.text_color(colors.text_muted)
                    }
                })
                .child(name.clone()),
        )
        .child(
            div()
                .flex()
                .opacity(0.)
                .group_hover("type", |view| view.opacity(1.))
                .child(
                    button(
                        "rename",
                        fill(tr("Rename {0}"), "0", &name),
                        "PencilEdit01Icon",
                    )
                    .debug_selector({
                        let name = name.clone();
                        move || format!("rename-{name}")
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.start_rename(&renamed, window, cx);
                    })),
                )
                .child(
                    button("delete", fill(tr("Delete {0}"), "0", &name), "TrashIcon")
                        .debug_selector(move || format!("delete-{name}"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.ask_delete(&deleted, window, cx);
                        })),
                ),
        )
        .into_any_element()
    }
}

impl Render for NoteTypesPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let types = self.types.read(cx).value();
        let mut cards = Vec::new();
        for kind in types.under("") {
            let line = || div().h_px().bg(colors.border_muted);
            let mut card = raise(div(), window)
                .bg(colors.card)
                .flex_shrink_0()
                .flex()
                .flex_col()
                .rounded(radius::LG)
                .child(self.render_type(kind, window, cx));
            for subtype in types.under(&kind.id) {
                card = card
                    .child(line())
                    .child(self.render_type(subtype, window, cx));
            }
            let adding = self.render_adding(&kind.id, window, cx);
            cards.push(
                card.child(line())
                    .child(div().py_2().pl_8().pr_3().child(adding))
                    .into_any_element(),
            );
        }
        if cards.is_empty() && self.types.read(cx).loaded() {
            cards.push(
                raise(div(), window)
                    .bg(colors.card)
                    .flex_shrink_0()
                    .min_h(px(160.))
                    .px_6()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .rounded(radius::LG)
                    .text_size(TEXT)
                    .child(icon(
                        "LeftToRightListBulletIcon",
                        px(20.),
                        colors.icon_muted,
                    ))
                    .child(
                        div()
                            .mt_2()
                            .font_weight(MEDIUM)
                            .child(tr("No note types yet")),
                    )
                    .child(
                        div()
                            .text_size(TEXT_XS)
                            .text_color(colors.text_muted)
                            .child(tr("Add a type above, then add subtypes under it.")),
                    )
                    .into_any_element(),
            );
        }
        let title = tr("Note types");
        div()
            .id("note-types")
            .size_full()
            .overflow_y_scroll()
            .child(
                div()
                    .mx_auto()
                    .w_full()
                    .max_w(px(768.))
                    .px_5()
                    .py_10()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .id("note-types-title")
                            .a11y_heading(title.clone(), 1)
                            .text_size(px(24.))
                            .line_height(px(32.))
                            .font_weight(MEDIUM)
                            .child(title),
                    )
                    .child(
                        div()
                            .mt(px(-8.))
                            .mb_4()
                            .text_size(TEXT)
                            .line_height(px(20.))
                            .text_color(colors.text_muted)
                            .child(tr("Group notes by type and subtype, like a class and its subject or a client and a recurring meeting. Set them beside the folders of a note.")),
                    )
                    .child(self.render_adding("", window, cx))
                    .children(cards),
            )
    }
}
