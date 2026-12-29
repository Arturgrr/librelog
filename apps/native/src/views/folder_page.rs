use gpui::{
    Context, Entity, EventEmitter, Focusable as _, Pixels, Point, Render, SharedString,
    Subscription, Task, Window, div, prelude::*, px,
};

use super::{
    folder_things::{FiledEvent, FiledItems, Materials},
    new_task::NewTask,
    overlays::{Anchor, Overlays, succeeded},
    page::{Page, page_title},
    task_list::{Filter, GroupBy, TaskList, TaskListEvent},
};
use crate::{
    i18n::{day, fill, plural, time_text, tr},
    library::Library,
    store::{self, Contents, NoteItem, Store, folder_counts, folders, is_under},
    ui::{
        a11y::Accessible,
        components::{
            TEXT, TEXT_XS, button, empty_state, field, icon_button, segment, segments,
            title_or_untitled,
        },
        input::TextInput,
        template_icon::folder_icon,
        theme::{MEDIUM, radius, theme},
    },
};

pub enum FolderPageEvent {
    OpenNote(String),
    OpenFolder(String),
    NewNote,
    /// Answers from its notes.
    Ask,
    OpenCapture(String),
    OpenDictation(String),
    Menu(Point<Pixels>),
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Notes,
    Tasks,
    Items,
    Materials,
    Context,
}

/// A folder: its subfolders, its notes and tasks, and what the AI should know.
pub struct FolderPage {
    path: String,
    library: Entity<Library>,
    overlays: Entity<Overlays>,
    tab: Tab,
    tasks: Entity<TaskList>,
    new_task: Entity<NewTask>,
    context: Entity<TextInput>,
    /// The context as it is stored; nothing until it is loaded.
    stored: Option<String>,
    /// Made when their tabs are first opened.
    items: Option<(Entity<FiledItems>, Subscription)>,
    materials: Option<Entity<Materials>>,
    menu_anchor: Anchor,
    _load: Task<()>,
    _subscriptions: [Subscription; 3],
}

impl EventEmitter<FolderPageEvent> for FolderPage {}

impl FolderPage {
    pub fn new(
        path: String,
        library: Entity<Library>,
        overlays: Entity<Overlays>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let filter = Filter {
            folders: vec![path.clone()],
            group_by: GroupBy::Nothing,
            ..Default::default()
        };
        let tasks = cx.new(|cx| TaskList::new(library.clone(), overlays.clone(), filter, cx));
        let new_task =
            cx.new(|cx| NewTask::new(library.clone(), overlays.clone(), Some(path.clone()), cx));
        let context = cx.new(|cx| {
            TextInput::new(tr("Add context for this folder"), cx)
                .multiline()
                .rows(4, Some(12))
                .inline()
                .text_size(TEXT)
                .label(tr("Folder context"))
        });
        context.update(cx, |input, cx| input.set_read_only(true, cx));
        let subscriptions = [
            cx.observe(&library, |_, _, cx| cx.notify()),
            cx.subscribe(&tasks, |_, _, TaskListEvent::OpenNote(id), cx| {
                cx.emit(FolderPageEvent::OpenNote(id.clone()));
            }),
            cx.on_blur(&context.focus_handle(cx), window, |this, _, cx| {
                if let Some(save) = this.save_context(cx) {
                    save.detach();
                }
            }),
        ];
        let loaded = path.clone();
        let work = cx
            .global::<Store>()
            .spawn(|db| async move { store::folder_instructions(&db, &loaded).await });
        let load = cx.spawn(async move |this, cx| {
            let Ok(Ok(text)) = work.await else {
                return;
            };
            let _ = this.update(cx, |this: &mut Self, cx| {
                this.context.update(cx, |input, cx| {
                    input.set_text(text.clone(), cx);
                    input.set_read_only(false, cx);
                });
                this.stored = Some(text);
            });
        });
        Self {
            path,
            library,
            overlays,
            tab: Tab::Notes,
            tasks,
            new_task,
            context,
            stored: None,
            items: None,
            materials: None,
            menu_anchor: Anchor::default(),
            _load: load,
            _subscriptions: subscriptions,
        }
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    /// Stores the context when it changed. The page can be gone when it ends.
    pub fn save_context(&mut self, cx: &mut Context<Self>) -> Option<Task<()>> {
        let text = self.context.read(cx).buffer.text.clone();
        let before = self.stored.clone().filter(|stored| *stored != text)?;
        self.stored = Some(text.clone());
        let path = self.path.clone();
        let work = cx.global::<Store>().spawn(move |db| async move {
            store::set_folder_instructions(&db, &path, &text).await
        });
        let overlays = self.overlays.clone();
        Some(cx.spawn(async move |this, cx| {
            if succeeded(work).await {
                return;
            }
            let _ = this.update(cx, |this, _| this.stored = Some(before));
            overlays.update(cx, |overlays, cx| {
                overlays.say_failed(tr("Could not save the context."), cx);
            });
        }))
    }

    fn render_header(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = theme(window);
        let parents: Vec<_> = self
            .path
            .match_indices('/')
            .map(|(end, _)| self.path[..end].to_owned())
            .collect();
        let trail = (!parents.is_empty()).then(|| {
            div()
                .flex()
                .items_center()
                .gap_1()
                .text_size(TEXT)
                .text_color(colors.text_muted)
                .children(parents.into_iter().map(|path| {
                    let name = SharedString::from(folders::name(&path).to_owned());
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .id(SharedString::from(format!("above-{path}")))
                                .a11y_link(name.clone())
                                .cursor_pointer()
                                .hover(|view| view.text_color(colors.text_base))
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(FolderPageEvent::OpenFolder(path.clone()));
                                }))
                                .child(name),
                        )
                        .child("/")
                }))
        });
        div().flex().flex_col().gap_3().children(trail).child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(folder_icon(&self.path, px(20.), colors.icon_muted))
                .child(page_title(folders::name(&self.path).to_owned().into()).flex_1())
                .child(
                    button(
                        "folder-ask",
                        tr("Ask about the folder"),
                        "MessageCircleIcon",
                        window,
                    )
                    .debug_selector(|| "folder-ask".into())
                    .flex_shrink_0()
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(FolderPageEvent::Ask))),
                )
                .child(
                    button("folder-note", tr("New note here"), "NoteEditIcon", window)
                        .flex_shrink_0()
                        .debug_selector(|| "folder-note".into())
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(FolderPageEvent::NewNote))),
                )
                .child(
                    icon_button(
                        "folder-actions",
                        tr("Folder actions"),
                        "MoreHorizontalIcon",
                        window,
                    )
                    .relative()
                    .child(self.menu_anchor.track())
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.emit(FolderPageEvent::Menu(this.menu_anchor.below()));
                    })),
                ),
        )
    }

    fn render_subfolders(
        &self,
        contents: &Contents,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Div> {
        let colors = theme(window);
        let counts = folder_counts(&contents.notes);
        let tiles: Vec<_> = contents
            .folders
            .iter()
            .filter(|path| folders::parent(path) == self.path)
            .map(|path| {
                let name = SharedString::from(folders::name(path).to_owned());
                let notes = counts.get(path).copied().unwrap_or(0);
                let opened = path.clone();
                div()
                    .id(SharedString::from(format!("subfolder-{path}")))
                    .a11y_button(name.clone())
                    .w(px(224.))
                    .px_3()
                    .py_2()
                    .flex()
                    .items_center()
                    .gap_3()
                    .rounded(radius::LG)
                    .border_1()
                    .border_color(colors.border_base)
                    .cursor_pointer()
                    .hover(|view| view.bg(colors.overlay_hover))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(FolderPageEvent::OpenFolder(opened.clone()));
                    }))
                    .child(folder_icon(path, px(18.), colors.icon_muted))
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
                                    .child(name),
                            )
                            .child(
                                div()
                                    .text_size(TEXT_XS)
                                    .text_color(colors.text_muted)
                                    .child(plural(
                                        tr("{0, plural, one {# note} other {# notes}}"),
                                        notes,
                                    )),
                            ),
                    )
            })
            .collect();
        (!tiles.is_empty()).then(|| div().flex().flex_wrap().gap_2().children(tiles))
    }

    fn render_note(
        &self,
        note: &NoteItem,
        contents: &Contents,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = theme(window);
        let title = title_or_untitled(&note.title);
        let open = contents
            .tasks
            .iter()
            .filter(|task| task.note_id == note.id && !task.done)
            .count();
        let mut detail = format!(
            "{} {}",
            day(note.created_at.date_naive(), false),
            time_text(note.created_at.time())
        );
        if open > 0 {
            let count = fill(tr("Open tasks: {open}"), "open", &open.to_string());
            detail = format!("{detail} · {count}");
        }
        let id = note.id.clone();
        div()
            .id(SharedString::from(format!("folder-note-{}", note.id)))
            .a11y_button(title.clone())
            .px_2()
            .py_2()
            .rounded(radius::LG)
            .line_height(px(20.))
            .cursor_pointer()
            .hover(|view| view.bg(colors.overlay_hover))
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(FolderPageEvent::OpenNote(id.clone()));
            }))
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
            )
    }

    fn items(&mut self, cx: &mut Context<Self>) -> Entity<FiledItems> {
        if let Some((items, _)) = &self.items {
            return items.clone();
        }
        let path = self.path.clone();
        let items = cx.new(|cx| FiledItems::new(path, cx));
        let events = cx.subscribe(&items, |_, _, event, cx| {
            cx.emit(match event {
                FiledEvent::OpenCapture(id) => FolderPageEvent::OpenCapture(id.clone()),
                FiledEvent::OpenDictation(id) => FolderPageEvent::OpenDictation(id.clone()),
            });
        });
        self.items = Some((items.clone(), events));
        items
    }

    pub(super) fn materials(&mut self, cx: &mut Context<Self>) -> Entity<Materials> {
        let (path, overlays) = (self.path.clone(), self.overlays.clone());
        self.materials
            .get_or_insert_with(|| cx.new(|cx| Materials::new(path, overlays, cx)))
            .clone()
    }

    fn render_tab(
        &mut self,
        contents: &Contents,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let colors = theme(window);
        match self.tab {
            Tab::Notes => {
                let notes: Vec<_> = contents
                    .notes
                    .iter()
                    .filter(|note| note.folders.iter().any(|path| is_under(path, &self.path)))
                    .map(|note| self.render_note(note, contents, window, cx))
                    .collect();
                if notes.is_empty() {
                    empty_state(
                        "Folder01Icon",
                        tr("This folder is empty"),
                        Some(tr("Drag notes to it in the sidebar, or create one here.")),
                        window,
                    )
                } else {
                    div().flex().flex_col().children(notes)
                }
            }
            Tab::Tasks => div()
                .flex()
                .flex_col()
                .gap_4()
                .child(self.new_task.clone())
                .child(self.tasks.clone())
                .when(self.tasks.read(cx).is_empty(cx), |view| {
                    view.child(
                        div()
                            .py_8()
                            .text_center()
                            .text_size(TEXT)
                            .text_color(colors.text_muted)
                            .child(tr("No open task in this folder.")),
                    )
                }),
            Tab::Items => div().child(self.items(cx)),
            Tab::Materials => div().child(self.materials(cx)),
            Tab::Context => div()
                .flex()
                .flex_col()
                .gap_2()
                .text_size(TEXT)
                .child(
                    div()
                        .font_weight(MEDIUM)
                        .child(tr("What these notes are usually about")),
                )
                .child(
                    div()
                        .text_size(TEXT_XS)
                        .text_color(colors.text_muted)
                        .child(tr(
                            "The AI reads this when it summarizes the folder's notes.",
                        )),
                )
                .child(field(self.context.clone(), None, window).h_auto().py_2()),
        }
    }
}

impl Render for FolderPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let contents = self.library.read(cx).contents();
        let tabs = [
            ("folder-notes", tr("Notes"), Tab::Notes),
            ("folder-tasks", tr("Tasks"), Tab::Tasks),
            ("folder-items", tr("Captures and dictations"), Tab::Items),
            ("folder-materials", tr("Materials"), Tab::Materials),
            ("folder-context", tr("Context"), Tab::Context),
        ]
        .map(|(id, label, tab)| {
            segment(id, label, self.tab == tab, window).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.tab = tab;
                    cx.notify();
                },
            ))
        });
        Page::new("folder-page")
            .child(self.render_header(window, cx))
            .children(self.render_subfolders(&contents, window, cx))
            .child(
                div()
                    .flex()
                    .child(segments(tr("What is in the folder"), window).children(tabs)),
            )
            .child(self.render_tab(&contents, window, cx))
    }
}
