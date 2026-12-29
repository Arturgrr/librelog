//! What a folder is called and looks like, and what it gives to its notes.

use std::rc::Rc;

use gpui::{
    App, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, Render, SharedString,
    Subscription, Task, Window, div, prelude::*, px,
};

use super::{
    Shell,
    folders::valid_name,
    icon_picker::IconPicker,
    overlays::{Anchor, Overlays},
    picker::{FolderChoices, Picker, folder_choices},
    settings::select,
    task_list::folder_chip,
};
use crate::{
    i18n::{fill, tr},
    library::Library,
    store::{self, FolderDefaults, Store, TemplateIcon, folders},
    ui::{
        a11y::Accessible,
        components::{
            TEXT, TEXT_XS, button, field, floating, primary_button, text_button, title_or_untitled,
        },
        input::{InputEvent, TextInput},
        template_icon::template_icon,
        theme::{MEDIUM, radius, theme},
    },
};

pub struct FolderEdit {
    library: Entity<Library>,
    /// What was stored when it was opened, but for the icon and the name.
    given: FolderDefaults,
    icon: TemplateIcon,
    icon_before: TemplateIcon,
    name: Entity<TextInput>,
    templates: Vec<(String, SharedString)>,
    shell: gpui::WeakEntity<Shell>,
    overlays: Entity<Overlays>,
    anchors: [Anchor; 3],
    work: Option<Task<()>>,
    error: Option<SharedString>,
    _typed: Subscription,
}

impl EventEmitter<DismissEvent> for FolderEdit {}

impl Focusable for FolderEdit {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.name.focus_handle(cx)
    }
}

fn usual_icon() -> TemplateIcon {
    TemplateIcon::Icon {
        value: "folder".into(),
        color: "#808080".into(),
    }
}

impl FolderEdit {
    fn new(
        given: FolderDefaults,
        templates: Vec<(String, SharedString)>,
        library: Entity<Library>,
        shell: gpui::WeakEntity<Shell>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let contents = library.read(cx).contents();
        let icon = contents.folder_icons.get(&given.path).cloned();
        let icon = icon.unwrap_or_else(usual_icon);
        let name = cx.new(|cx| {
            let mut input = TextInput::new("", cx)
                .inline()
                .text_size(TEXT)
                .label(tr("Folder name"));
            input.set_text(folders::name(&given.path).into(), cx);
            input
        });
        let typed = cx.subscribe_in(&name, window, |this, _, event, window, cx| match event {
            InputEvent::Submitted => this.save(window, cx),
            InputEvent::Changed => {
                this.error = None;
                cx.notify();
            }
            InputEvent::Rejected => {}
        });
        Self {
            library,
            given,
            icon_before: icon.clone(),
            icon,
            name,
            templates,
            shell,
            overlays: cx.new(|_| Overlays::default()),
            anchors: Default::default(),
            work: None,
            error: None,
            _typed: typed,
        }
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.work.is_some() {
            return;
        }
        let name = match valid_name(&self.name.read(cx).buffer.text) {
            Ok(name) => name,
            Err(error) => {
                self.error = Some(error);
                cx.notify();
                return;
            }
        };
        self.error = None;
        let given = self.given.clone();
        let icon = (self.icon != self.icon_before).then(|| self.icon.clone());
        let from = given.path.clone();
        let to = folders::inside(folders::parent(&from), &name);
        let stored = cx.global::<Store>().spawn(move |db| async move {
            if let Some(icon) = icon {
                store::set_folder_icon(&db, &given.path, &icon).await?;
            }
            store::set_folder_defaults(&db, &given).await
        });
        let shell = self.shell.clone();
        self.work = Some(cx.spawn_in(window, async move |this, cx| {
            let mut saved = super::overlays::succeeded(stored).await;
            if saved && to != from {
                // The question about joining two folders takes this one's place.
                let moved = shell.update_in(cx, |shell, window, cx| {
                    if shell.asks_to_join(&from, &to, window, cx) {
                        Task::ready(true)
                    } else {
                        shell.start_move(&from, &to, false, cx)
                    }
                });
                saved = match moved {
                    Ok(moved) => moved.await,
                    Err(_) => false,
                };
            }
            let _ = this.update(cx, |this, cx| {
                this.work = None;
                if saved {
                    cx.emit(DismissEvent);
                } else {
                    this.error = Some(tr("Could not save the folder."));
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn choose_icon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (view, now) = (cx.weak_entity(), self.icon.clone());
        let picker = cx.new(|cx| {
            IconPicker::new(
                now,
                move |icon, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.icon = icon;
                        cx.notify();
                    });
                },
                cx,
            )
        });
        let position = self.anchors[0].below();
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_at(position, picker, window, cx);
        });
    }

    fn choose_folders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let library = self.library.clone();
        let (view, chosen) = (cx.weak_entity(), cx.weak_entity());
        let picker = cx.new(|cx| {
            Picker::new(
                tr("Find or create a folder..."),
                tr("No folders yet."),
                move |query, cx| {
                    let now = chosen
                        .upgrade()
                        .map(|view| view.read(cx).given.folders.clone())
                        .unwrap_or_default();
                    let options = FolderChoices {
                        chosen: &now,
                        can_create: true,
                        ..Default::default()
                    };
                    folder_choices(&library.read(cx).contents().folders, query, options)
                },
                move |path, _, cx| {
                    let _ = view.update(cx, |this, cx| this.toggle_folder(path, cx));
                },
                cx,
            )
            .several()
        });
        let position = self.anchors[1].below();
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_at(position, picker, window, cx);
        });
    }

    fn toggle_folder(&mut self, path: &str, cx: &mut Context<Self>) {
        let folders = &mut self.given.folders;
        match folders.iter().position(|folder| folder == path) {
            Some(at) => {
                folders.remove(at);
            }
            None => folders.push(path.to_owned()),
        }
        cx.notify();
    }

    fn render_template(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mut options = vec![(String::new(), tr("Your default template"))];
        options.extend(self.templates.iter().cloned());
        let chosen = options
            .iter()
            .find(|(id, _)| *id == self.given.template)
            .unwrap_or(&options[0]);
        let (value, shown) = chosen.clone();
        let view = cx.weak_entity();
        let pick = Rc::new(move |id: &str, cx: &mut App| {
            let _ = view.update(cx, |this, cx| {
                this.given.template = id.to_owned();
                cx.notify();
            });
        });
        select(
            "folder-template".into(),
            tr("Note template"),
            shown,
            &value,
            options,
            pick,
            &self.anchors[2],
            &self.overlays,
            window,
        )
    }
}

impl Render for FolderEdit {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let about = |title: SharedString, text: Option<SharedString>| {
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(div().font_weight(MEDIUM).child(title))
                .children(text.map(|text| {
                    div()
                        .text_size(TEXT_XS)
                        .text_color(colors.text_muted)
                        .child(text)
                }))
        };
        let chips: Vec<_> = self
            .given
            .folders
            .iter()
            .map(|path| {
                let left = path.clone();
                folder_chip(
                    path,
                    fill(tr("Remove from {path}"), "path", path),
                    false,
                    window,
                    cx.listener(move |this, _, _, cx| this.toggle_folder(&left, cx)),
                )
            })
            .collect();
        let add = if chips.is_empty() {
            tr("Add folder")
        } else {
            tr("Folder")
        };
        let icon = div()
            .id("folder-icon")
            .debug_selector(|| "folder-icon".into())
            .a11y_button(tr("Choose folder icon"))
            .relative()
            .size_7()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(radius::MD)
            .cursor_pointer()
            .hover(|view| view.bg(colors.overlay_hover))
            .on_click(cx.listener(|this, _, window, cx| this.choose_icon(window, cx)))
            .child(template_icon(&self.icon, px(18.), window))
            .child(self.anchors[0].track());
        floating(window)
            .id("folder-edit")
            .debug_selector(|| "folder-edit".into())
            .a11y_dialog(tr("Edit folder"))
            .w(px(512.))
            .p_6()
            .flex()
            .flex_col()
            .gap_4()
            .text_size(TEXT)
            .line_height(px(18.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(18.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(tr("Edit folder")),
                    )
                    .child(
                        div()
                            .text_color(colors.text_muted)
                            .child(self.given.path.replace('/', " / ")),
                    ),
            )
            .child(
                about(tr("Name"), None).child(
                    div().flex().items_center().gap_2().child(icon).child(
                        field(self.name.clone(), None, window)
                            .debug_selector(|| "folder-edit-name".into()),
                    ),
                ),
            )
            .child(
                about(
                    tr("Also in"),
                    Some(tr("Every new note in the folder starts in these too.")),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_1()
                        .children(chips)
                        .child(
                            button("folder-also", add, "PlusIcon", window)
                                .debug_selector(|| "folder-also".into())
                                .relative()
                                .child(self.anchors[1].track())
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.choose_folders(window, cx);
                                })),
                        ),
                ),
            )
            .child(
                about(
                    tr("Note template"),
                    Some(tr("The summaries of the folder's notes follow it.")),
                )
                .child(self.render_template(window, cx)),
            )
            .children(self.error.clone().map(|error| {
                div()
                    .id("folder-error")
                    .a11y_status(error.clone(), true)
                    .text_size(TEXT_XS)
                    .text_color(colors.danger)
                    .child(error)
            }))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .when(self.work.is_some(), |view| view.opacity(0.5))
                    .child(
                        text_button("folder-cancel", tr("Cancel"), window)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                    )
                    .child(
                        primary_button("folder-save", tr("Save"), window)
                            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                    ),
            )
            .child(self.overlays.clone())
    }
}

impl Shell {
    pub(super) fn edit_folder(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        let path = path.to_owned();
        let work = cx.global::<Store>().spawn(move |db| async move {
            let given = store::folder_defaults(&db, &path).await?;
            let templates = store::load_templates(&db).await?;
            anyhow::Ok((given, templates))
        });
        cx.spawn_in(window, async move |this, cx| {
            let (given, templates) = match work.await {
                Ok(Ok(read)) => read,
                failed => {
                    tracing::error!(error = ?failed.map(|read| read.err()), "could not read a folder");
                    return;
                }
            };
            let templates = templates
                .list
                .iter()
                .map(|template| (template.id.clone(), title_or_untitled(&template.text.title)))
                .collect();
            let _ = this.update_in(cx, |this, window, cx| {
                let (library, shell) = (this.library.clone(), cx.weak_entity());
                let dialog =
                    cx.new(|cx| FolderEdit::new(given, templates, library, shell, window, cx));
                this.overlays
                    .update(cx, |overlays, cx| overlays.open_dialog(dialog, window, cx));
            });
        })
        .detach();
    }
}
