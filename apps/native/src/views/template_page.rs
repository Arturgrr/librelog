use gpui::{
    App, Context, Div, Entity, EventEmitter, Focusable as _, KeyDownEvent, Pixels, Render,
    SharedString, Stateful, Subscription, Task, Window, div, prelude::*, px,
};

use super::{
    folders::Dragged,
    icon_picker::IconPicker,
    menu::MenuItem,
    overlays::{Anchor, Overlays, succeeded},
    picker::{FolderChoices, Picker, folder_choices},
    saver::Saver,
    task_list::folder_chip,
};
use crate::{
    i18n::{fill, tr},
    library::{Library, Live},
    store::{self, Section, Store, Template, TemplateIcon, TemplateText, Templates},
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, button, icon, icon_button, title_or_untitled},
        input::{InputEvent, TextInput},
        template_icon::template_icon,
        theme::{MEDIUM, radius, theme},
    },
};

const TITLE: Pixels = px(20.);

pub enum TemplatePageEvent {
    Duplicate(TemplateText),
    Delete,
}

#[derive(Clone)]
struct SectionDrag(usize);

struct SectionFields {
    /// Tells the sections apart while they move.
    key: usize,
    title: Entity<TextInput>,
    text: Entity<TextInput>,
    menu_anchor: Anchor,
    _typed: [Subscription; 2],
}

/// A template, stored as it is written.
pub struct TemplatePage {
    id: String,
    templates: Entity<Live<Templates>>,
    library: Entity<Library>,
    overlays: Entity<Overlays>,
    /// What the database has, as far as this page knows.
    stored: TemplateText,
    icon: TemplateIcon,
    category: Option<String>,
    targets: Vec<String>,
    title: Entity<TextInput>,
    description: Entity<TextInput>,
    new_target: Option<(Entity<TextInput>, Subscription)>,
    sections: Vec<SectionFields>,
    next_key: usize,
    icon_anchor: Anchor,
    folder_anchor: Anchor,
    menu_anchor: Anchor,
    saver: Saver,
    _subscriptions: [Subscription; 4],
}

impl EventEmitter<TemplatePageEvent> for TemplatePage {}

impl TemplatePage {
    pub fn new(
        id: String,
        templates: Entity<Live<Templates>>,
        library: Entity<Library>,
        overlays: Entity<Overlays>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = |placeholder: SharedString, size, cx: &mut Context<Self>| {
            cx.new(|cx| {
                TextInput::new(placeholder.clone(), cx)
                    .inline()
                    .text_size(size)
                    .label(placeholder)
            })
        };
        let title = input(tr("Enter template title"), TITLE, cx);
        let description = cx.new(|cx| {
            let placeholder = tr("Describe the template purpose...");
            TextInput::new(placeholder.clone(), cx)
                .inline()
                .multiline()
                .text_size(px(14.))
                .label(placeholder)
        });
        let subscriptions = [
            cx.observe(&templates, |this, _, cx| {
                this.follow(cx);
                cx.notify();
            }),
            cx.observe(&library, |_, _, cx| cx.notify()),
            Self::watch(&title, cx),
            Self::watch(&description, cx),
        ];
        let mut page = Self {
            id,
            templates,
            library,
            overlays,
            stored: TemplateText::default(),
            icon: TemplateIcon::default(),
            category: None,
            targets: Vec::new(),
            title,
            description,
            new_target: None,
            sections: Vec::new(),
            next_key: 0,
            icon_anchor: Anchor::default(),
            folder_anchor: Anchor::default(),
            menu_anchor: Anchor::default(),
            saver: Saver::default(),
            _subscriptions: subscriptions,
        };
        page.follow(cx);
        if page.stored.title.is_empty() {
            page.title.focus_handle(cx).focus(window, cx);
        }
        page
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    fn watch(input: &Entity<TextInput>, cx: &mut Context<Self>) -> Subscription {
        cx.subscribe(input, |this, _, event, cx| match event {
            InputEvent::Changed => {
                this.saver.after_typing(cx, |this, cx| this.store(cx));
                cx.notify();
            }
            InputEvent::Submitted => this.store(cx),
            InputEvent::Rejected => {}
        })
    }

    fn template(&self, cx: &App) -> Option<Template> {
        let templates = self.templates.read(cx).value();
        let found = templates.list.iter().find(|other| other.id == self.id);
        found.cloned()
    }

    fn written(&self, cx: &App) -> TemplateText {
        let text = |input: &Entity<TextInput>| input.read(cx).buffer.text.clone();
        TemplateText {
            title: text(&self.title),
            description: text(&self.description),
            category: self.category.clone(),
            icon: self.icon.clone(),
            targets: self.targets.clone(),
            sections: self
                .sections
                .iter()
                .map(|section| Section {
                    title: text(&section.title).trim().to_owned(),
                    description: text(&section.text),
                })
                .collect(),
        }
    }

    /// Shows what changed elsewhere, unless there is something here to store.
    fn follow(&mut self, cx: &mut Context<Self>) {
        if self.saver.is_ahead_of(self.templates.read(cx).read_at()) {
            return;
        }
        let Some(Template { text, .. }) = self.template(cx) else {
            return;
        };
        if text == self.stored || self.written(cx) != self.stored {
            return;
        }
        put(&self.title, &text.title, cx);
        put(&self.description, &text.description, cx);
        self.sections.truncate(text.sections.len());
        for (index, section) in text.sections.iter().enumerate() {
            match self.sections.get(index) {
                Some(fields) => {
                    put(&fields.title, &section.title, cx);
                    put(&fields.text, &section.description, cx);
                }
                None => self.insert_section(index, section, cx),
            }
        }
        self.icon = text.icon.clone();
        self.category = text.category.clone();
        self.targets = text.targets.clone();
        self.stored = text;
    }

    fn insert_section(&mut self, index: usize, section: &Section, cx: &mut Context<Self>) {
        let input = |placeholder: SharedString, text: &str, rows, cx: &mut Context<Self>| {
            cx.new(|cx| {
                let input = TextInput::new(placeholder.clone(), cx)
                    .inline()
                    .text_size(px(14.))
                    .label(placeholder);
                let mut input = if rows > 1 {
                    input.multiline().rows(rows, None).wrap_placeholder()
                } else {
                    input
                };
                input.set_text(text.to_owned(), cx);
                input
            })
        };
        let title = input(tr("Untitled"), &section.title, 1, cx);
        let text = input(
            tr("Template content with Jinja2: {{ variable }}, {% if condition %}"),
            &section.description,
            2,
            cx,
        );
        let typed = [Self::watch(&title, cx), Self::watch(&text, cx)];
        self.next_key += 1;
        self.sections.insert(
            index,
            SectionFields {
                key: self.next_key,
                title,
                text,
                menu_anchor: Anchor::default(),
                _typed: typed,
            },
        );
    }

    fn add_section(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.insert_section(index, &Section::default(), cx);
        self.sections[index]
            .title
            .focus_handle(cx)
            .focus(window, cx);
        self.store(cx);
        cx.notify();
    }

    fn move_section(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        if from != to && from < self.sections.len() && to < self.sections.len() {
            let moved = self.sections.remove(from);
            self.sections.insert(to, moved);
            self.store(cx);
            cx.notify();
        }
    }

    fn store(&mut self, cx: &mut Context<Self>) {
        if let Some(save) = self.save(cx) {
            save.detach();
        }
    }

    /// Stores what was written since the last time. The page can be gone when
    /// it ends.
    pub fn save(&mut self, cx: &mut Context<Self>) -> Option<Task<()>> {
        let text = self.written(cx);
        if text == self.stored {
            return None;
        }
        let before = std::mem::replace(&mut self.stored, text.clone());
        let id = self.id.clone();
        let work = self.saver.write(
            move |db| async move { store::save_template(&db, &id, &text).await },
            cx,
        );
        let overlays = self.overlays.clone();
        Some(cx.spawn(async move |this, cx| {
            if succeeded(work).await {
                return;
            }
            let _ = this.update(cx, |this, _| this.stored = before);
            overlays.update(cx, |overlays, cx| {
                overlays.say_failed(tr("Could not save the template."), cx);
            });
        }))
    }

    fn choose_icon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (page, now) = (cx.weak_entity(), self.icon.clone());
        let picker = cx.new(|cx| {
            IconPicker::new(
                now,
                move |icon, cx| {
                    let _ = page.update(cx, |page, cx| {
                        page.icon = icon;
                        page.store(cx);
                        cx.notify();
                    });
                },
                cx,
            )
        });
        let position = self.icon_anchor.below();
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_at(position, picker, window, cx);
        });
    }

    fn choose_folders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (library, chosen) = (self.library.clone(), cx.weak_entity());
        let page = chosen.clone();
        let folders = |page: &gpui::WeakEntity<Self>, cx: &App| {
            page.upgrade()
                .and_then(|page| page.read(cx).template(cx))
                .map(|template| template.folders)
                .unwrap_or_default()
        };
        let picker = cx.new(|cx| {
            Picker::new(
                tr("Find or create a folder..."),
                tr("No folders yet."),
                move |query, cx| {
                    let options = FolderChoices {
                        chosen: &folders(&chosen, cx),
                        with_subfolders: true,
                        can_create: true,
                        ..Default::default()
                    };
                    folder_choices(&library.read(cx).contents().folders, query, options)
                },
                move |path, _, cx| {
                    let leave = folders(&page, cx).iter().any(|folder| folder == path);
                    let _ = page.update(cx, |page, cx| page.file_in(path.to_owned(), !leave, cx));
                },
                cx,
            )
            .several()
            .titled(
                tr("Folders that use this template"),
                tr("Their subfolders count too."),
            )
        });
        let position = self.folder_anchor.below();
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_at(position, picker, window, cx);
        });
    }

    fn file_in(&mut self, path: String, add: bool, cx: &mut Context<Self>) {
        let id = self.id.clone();
        let work = self.saver.write(
            move |db| async move {
                if add {
                    store::add_template_folder(&db, &id, &path).await
                } else {
                    store::remove_template_folder(&db, &id, &path).await
                }
            },
            cx,
        );
        self.watch_write(work, cx);
    }

    fn toggle_favorite(&mut self, cx: &mut Context<Self>) {
        let id = self.id.clone();
        let work = self.saver.write(
            move |db| async move { store::toggle_favorite(&db, &id).await },
            cx,
        );
        self.watch_write(work, cx);
    }

    fn watch_write(
        &self,
        work: tokio::task::JoinHandle<anyhow::Result<()>>,
        cx: &mut Context<Self>,
    ) {
        self.overlays.update(cx, |overlays, cx| {
            overlays.watch(work, tr("Could not save the template."), cx);
        });
    }

    fn start_target(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| {
            TextInput::new(tr("Add audience"), cx)
                .inline()
                .text_size(TEXT_XS)
                .label(tr("Add audience"))
        });
        let focus = input.focus_handle(cx);
        focus.focus(window, cx);
        let typed = cx.subscribe(&input, |this, input, event, cx| match event {
            InputEvent::Submitted => this.end_target(cx),
            InputEvent::Changed => {
                let text = input.read(cx).buffer.text.clone();
                // A comma ends one and starts the next.
                if let Some((done, next)) = text.rsplit_once(',') {
                    this.add_targets(done, cx);
                    input.update(cx, |input, cx| input.set_text(next.trim_start().into(), cx));
                }
            }
            InputEvent::Rejected => {}
        });
        self.new_target = Some((input, typed));
        cx.on_blur(&focus, window, |this, _, cx| this.end_target(cx))
            .detach();
        cx.notify();
    }

    fn end_target(&mut self, cx: &mut Context<Self>) {
        let Some((input, _)) = self.new_target.take() else {
            return;
        };
        let text = input.read(cx).buffer.text.clone();
        self.add_targets(&text, cx);
    }

    fn add_targets(&mut self, text: &str, cx: &mut Context<Self>) {
        for target in text.split(',').map(str::trim) {
            if !target.is_empty() && !self.targets.iter().any(|other| other == target) {
                self.targets.push(target.to_owned());
            }
        }
        self.store(cx);
        cx.notify();
    }

    fn export(&mut self, cx: &mut Context<Self>) {
        let text = self.written(cx);
        let folder = std::env::home_dir().unwrap_or_default();
        let chosen = cx.prompt_for_new_path(&folder, Some(&store::template_file_name(&text.title)));
        let overlays = self.overlays.clone();
        cx.spawn(async move |_, cx| {
            let written = match chosen.await {
                Ok(Ok(Some(file))) => {
                    cx.background_executor()
                        .spawn(async move { store::export_template(&text, &file) })
                        .await
                }
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(error)) => Err(error),
            };
            overlays.update(cx, |overlays, cx| match written {
                Ok(()) => overlays.say(tr("Template exported."), None, cx),
                Err(error) => overlays.say_failed(
                    fill(
                        tr("The template could not be saved: {message}"),
                        "message",
                        &error.to_string(),
                    ),
                    cx,
                ),
            });
        })
        .detach();
    }

    fn open_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let page = cx.weak_entity();
        let item = |icon, label, run: fn(&mut Self, &mut Context<Self>)| {
            let page = page.clone();
            MenuItem::new(icon, label, move |_, cx| {
                let _ = page.update(cx, run);
            })
        };
        let items = vec![
            item("CopyIcon", tr("Duplicate"), |page, cx| {
                cx.emit(TemplatePageEvent::Duplicate(page.written(cx)));
            }),
            item("Download01Icon", tr("Export…"), Self::export),
            item("TrashIcon", tr("Delete"), |_, cx| {
                cx.emit(TemplatePageEvent::Delete);
            })
            .danger()
            .apart(),
        ];
        let position = self.menu_anchor.below();
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_menu(items, position, window, cx);
        });
    }

    fn open_section_menu(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(section) = self.sections.get(index) else {
            return;
        };
        let position = section.menu_anchor.below();
        let page = cx.weak_entity();
        let item = |icon, label, run: fn(&mut Self, usize, &mut Window, &mut Context<Self>)| {
            let page = page.clone();
            MenuItem::new(icon, label, move |window, cx| {
                let _ = page.update(cx, |page, cx| run(page, index, window, cx));
            })
        };
        let mut items = vec![
            item("PlusIcon", tr("Insert above"), |page, at, window, cx| {
                page.add_section(at, window, cx);
            }),
            item("PlusIcon", tr("Insert below"), |page, at, window, cx| {
                page.add_section(at + 1, window, cx);
            }),
        ];
        if index > 0 {
            items.push(item("ArrowUp02Icon", tr("Move up"), |page, at, _, cx| {
                page.move_section(at, at - 1, cx);
            }));
        }
        if index + 1 < self.sections.len() {
            items.push(item(
                "ArrowDown02Icon",
                tr("Move down"),
                |page, at, _, cx| page.move_section(at, at + 1, cx),
            ));
        }
        items.push(
            item("TrashIcon", tr("Delete"), |page, at, _, cx| {
                if at < page.sections.len() {
                    page.sections.remove(at);
                    page.store(cx);
                    cx.notify();
                }
            })
            .danger()
            .apart(),
        );
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_menu(items, position, window, cx);
        });
    }

    fn render_header(
        &self,
        template: &Template,
        is_default: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = theme(window);
        let favorite = template.pin.is_some();
        let label = if favorite {
            tr("Unfavorite template")
        } else {
            tr("Favorite template")
        };
        let title = title_or_untitled(&self.title.read(cx).buffer.text);
        page_header(title, window)
            .child(default_button(is_default, window).on_click(cx.listener(
                move |this, _, _, cx| {
                    let id = if is_default { "" } else { this.id.as_str() };
                    set_default(id, &this.overlays, cx);
                },
            )))
            .child(
                icon_button("template-favorite", label, "HeartIcon", window)
                    .when(favorite, |view| view.bg(colors.layer_2))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_favorite(cx))),
            )
            .child(
                icon_button(
                    "template-actions",
                    tr("Template actions"),
                    "MoreHorizontalIcon",
                    window,
                )
                .debug_selector(|| "template-actions".into())
                .relative()
                .child(self.menu_anchor.track())
                .on_click(cx.listener(|this, _, window, cx| this.open_menu(window, cx))),
            )
    }

    fn render_targets(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let colors = theme(window);
        let targets = self.targets.iter().enumerate().map(|(index, target)| {
            div()
                .h_6()
                .pl_2()
                .max_w_full()
                .flex()
                .items_center()
                .rounded(radius::SM)
                .bg(colors.layer_2)
                .text_size(TEXT_XS)
                .child(div().min_w_0().truncate().child(target.clone()))
                .child(
                    icon_button(
                        SharedString::from(format!("remove-target-{index}")),
                        fill(tr("Remove {path}"), "path", target),
                        "XIcon",
                        window,
                    )
                    .size_6()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if index < this.targets.len() {
                            this.targets.remove(index);
                            this.store(cx);
                            cx.notify();
                        }
                    })),
                )
        });
        let last = match &self.new_target {
            Some((input, _)) => div()
                .h_6()
                .w(px(140.))
                .flex()
                .items_center()
                .child(div().w_full().child(input.clone()))
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                    if event.keystroke.key == "escape" {
                        this.new_target = None;
                        cx.stop_propagation();
                        cx.notify();
                    }
                }))
                .into_any_element(),
            None => add_chip("template-add-audience", tr("Add audience"), window)
                .on_click(cx.listener(|this, _, window, cx| this.start_target(window, cx)))
                .into_any_element(),
        };
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .children(targets)
            .child(last)
    }

    fn render_folders(
        &self,
        template: &Template,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = theme(window);
        let folders = template.folders.iter().map(|path| {
            let left = path.clone();
            folder_chip(
                path,
                fill(tr("Remove {path}"), "path", path),
                false,
                window,
                cx.listener(move |this, _, _, cx| this.file_in(left.clone(), false, cx)),
            )
        });
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_size(TEXT)
                    .font_weight(MEDIUM)
                    .text_color(colors.text_muted)
                    .child(tr("Use for notes in these folders")),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.))
                    .children(folders)
                    .child(
                        add_chip("template-add-folder", tr("Add folder"), window)
                            .relative()
                            .child(self.folder_anchor.track())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.choose_folders(window, cx);
                            })),
                    ),
            )
    }

    fn render_section(
        &self,
        index: usize,
        section: &SectionFields,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = theme(window);
        let group = SharedString::from(format!("section-{}", section.key));
        let label = title_or_untitled(&section.title.read(cx).buffer.text);
        let grip = div()
            .id(SharedString::from(format!("grip-{}", section.key)))
            .mt(px(2.))
            .size_5()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .cursor_grab()
            .invisible()
            .group_hover(group.clone(), |view| view.visible())
            .child(icon("GripVerticalIcon", px(14.), colors.icon_muted))
            .on_drag(SectionDrag(index), move |_, _, _, cx| {
                let label = label.clone();
                cx.new(|_| Dragged {
                    icon: "GripVerticalIcon",
                    label,
                })
            });
        let highlight = colors.overlay_pressed;
        div()
            .group(group)
            .py_2()
            .flex()
            .items_start()
            .gap_1()
            .rounded(radius::MD)
            .drag_over::<SectionDrag>(move |style, _, _, _| style.bg(highlight))
            .on_drop(cx.listener(move |this, drag: &SectionDrag, _, cx| {
                this.move_section(drag.0, index, cx);
            }))
            .child(grip)
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().font_weight(MEDIUM).child(section.title.clone()))
                    .child(
                        div()
                            .text_color(colors.text_muted)
                            .child(section.text.clone()),
                    ),
            )
            .child(
                icon_button(
                    SharedString::from(format!("section-actions-{}", section.key)),
                    tr("Section actions"),
                    "MoreHorizontalIcon",
                    window,
                )
                .debug_selector(|| format!("section-actions-{index}"))
                .relative()
                .child(section.menu_anchor.track())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_section_menu(index, window, cx);
                })),
            )
    }
}

impl Render for TemplatePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let Some(template) = self.template(cx) else {
            return div();
        };
        let is_default = self.templates.read(cx).value().default == self.id;
        let header = self.render_header(&template, is_default, window, cx);
        let choose_icon = div()
            .id("template-icon")
            .debug_selector(|| "template-icon".into())
            .a11y_button(tr("Choose template icon"))
            .relative()
            .child(self.icon_anchor.track())
            .size_9()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(radius::MD)
            .cursor_pointer()
            .hover(|view| view.bg(colors.overlay_hover))
            .on_click(cx.listener(|this, _, window, cx| this.choose_icon(window, cx)))
            .child(template_icon(&self.icon, px(22.), window));
        let sections: Vec<_> = self
            .sections
            .iter()
            .enumerate()
            .map(|(index, section)| {
                self.render_section(index, section, window, cx)
                    .into_any_element()
            })
            .collect();
        let add_section = button("add-section", tr("Add Section"), "PlusIcon", window)
            .debug_selector(|| "add-section".into())
            .on_click(cx.listener(|this, _, window, cx| {
                this.add_section(this.sections.len(), window, cx);
            }));
        div().size_full().flex().flex_col().child(header).child(
            div()
                .id("template-page")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .px_6()
                .pt_4()
                .pb_10()
                .child(
                    div()
                        .max_w(px(680.))
                        .flex()
                        .flex_col()
                        .gap_4()
                        .text_size(px(14.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(choose_icon)
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex_1()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .child(self.title.clone()),
                                ),
                        )
                        .child(self.description.clone())
                        .child(self.render_targets(window, cx))
                        .child(self.render_folders(&template, window, cx))
                        .child(
                            div()
                                .pt_4()
                                .border_t_1()
                                .border_color(colors.border_muted)
                                .flex()
                                .flex_col()
                                .gap_1()
                                .children(sections)
                                .child(div().flex().pt_2().child(add_section)),
                        ),
                ),
        )
    }
}

fn put(input: &Entity<TextInput>, text: &str, cx: &mut Context<TemplatePage>) {
    if input.read(cx).buffer.text != text {
        input.update(cx, |input, cx| input.set_text(text.to_owned(), cx));
    }
}

pub fn add_chip(id: &'static str, label: SharedString, window: &Window) -> Stateful<Div> {
    let colors = theme(window);
    div()
        .id(id)
        .debug_selector(|| id.into())
        .a11y_button(label.clone())
        .h_6()
        .px_2()
        .flex()
        .items_center()
        .gap_1()
        .rounded(radius::SM)
        .bg(colors.layer_2)
        .text_size(TEXT_XS)
        .text_color(colors.text_muted)
        .cursor_pointer()
        .hover(|view| view.text_color(colors.text_base))
        .child(icon("PlusIcon", px(12.), colors.icon_muted))
        .child(label)
}

pub fn page_header(title: SharedString, window: &Window) -> Div {
    div()
        .h_12()
        .flex_shrink_0()
        .pl_6()
        .pr_2()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .min_w_0()
                .flex_1()
                .truncate()
                .text_size(TEXT)
                .font_weight(MEDIUM)
                .text_color(theme(window).text_muted)
                .child(title),
        )
}

pub fn default_button(is_default: bool, window: &Window) -> Stateful<Div> {
    let (label, icon_name) = if is_default {
        (tr("Current default"), "StarIcon")
    } else {
        (tr("Set as default"), "StarIcon")
    };
    button("template-default", label, icon_name, window)
        .debug_selector(|| "template-default".into())
        .flex_shrink_0()
}

/// What summaries use when nothing else was chosen.
pub fn set_default(id: &str, overlays: &Entity<Overlays>, cx: &mut App) {
    let id = id.to_owned();
    let work = cx
        .global::<Store>()
        .spawn(|db| async move { store::set_default_template(&db, &id).await });
    overlays.update(cx, |overlays, cx| {
        overlays.watch(work, tr("Could not save the template."), cx);
    });
}
