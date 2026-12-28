use gpui::{
    Context, Entity, EventEmitter, Render, SharedString, Subscription, Window, div, prelude::*, px,
};

use super::{
    new_task::{NewTask, NewTaskEvent},
    overlays::{Anchor, Overlays},
    page::{Page, page_title},
    picker::{FolderChoices, Picker, folder_choices},
    task_list::{Filter, GroupBy, TaskList, TaskListEvent, folder_chip, today, toggle_folder},
};
use crate::{
    i18n::{day, fill, time_text, tr, tr_in},
    library::Library,
    store::{Contents, Place, folders, is_under},
    ui::{
        a11y::Accessible,
        components::{TEXT_XS, chip, empty_state, segment, segments, title_or_untitled},
        theme::{MEDIUM, radius, theme},
    },
};

const RECENT_NOTES: usize = 4;

pub enum TasksEvent {
    OpenNote(String),
    ShowNotes,
}

pub fn due_count(contents: &Contents) -> usize {
    let today = today();
    contents
        .tasks
        .iter()
        .filter(|task| !task.done && !task.due.is_empty() && task.due <= today)
        .count()
}

pub struct TasksPage {
    library: Entity<Library>,
    overlays: Entity<Overlays>,
    new_task: Entity<NewTask>,
    list: Entity<TaskList>,
    folders_anchor: Anchor,
    _subscriptions: [Subscription; 4],
}

impl EventEmitter<TasksEvent> for TasksPage {}

impl TasksPage {
    pub fn new(
        library: Entity<Library>,
        overlays: Entity<Overlays>,
        cx: &mut Context<Self>,
    ) -> Self {
        let new_task = cx.new(|cx| NewTask::new(library.clone(), overlays.clone(), None, cx));
        let list =
            cx.new(|cx| TaskList::new(library.clone(), overlays.clone(), Filter::default(), cx));
        let subscriptions = [
            cx.observe(&library, |_, _, cx| cx.notify()),
            cx.observe(&list, |_, _, cx| cx.notify()),
            cx.subscribe(&list, |_, _, event, cx| match event {
                TaskListEvent::OpenNote(id) => cx.emit(TasksEvent::OpenNote(id.clone())),
            }),
            cx.subscribe(&new_task, |this, _, NewTaskEvent::Added(place), cx| {
                // What was just written must not be hidden by the filter.
                this.change_filter(cx, |filter| {
                    filter.done = false;
                    let shown = matches!(place, Place::Folder(path)
                        if filter.folders.iter().any(|folder| is_under(path, folder)));
                    if !shown {
                        filter.folders.clear();
                    }
                });
            }),
        ];
        Self {
            library,
            overlays,
            new_task,
            list,
            folders_anchor: Anchor::default(),
            _subscriptions: subscriptions,
        }
    }

    fn change_filter(&self, cx: &mut Context<Self>, change: impl FnOnce(&mut Filter)) {
        self.list
            .update(cx, |list, cx| list.change_filter(change, cx));
    }

    /// Goes on filtering by a folder that moved, and not by one that is gone.
    pub fn follow_folder(&self, from: &str, to: Option<&str>, cx: &mut Context<Self>) {
        self.change_filter(cx, |filter| {
            let mut folders: Vec<String> = filter
                .folders
                .iter()
                .filter_map(|path| folders::moved(path, from, to))
                .collect();
            folders.dedup();
            filter.folders = folders;
        });
    }

    fn choose_folders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (library, list) = (self.library.clone(), self.list.clone());
        let filtered = list.clone();
        let picker = cx.new(|cx| {
            Picker::new(
                tr("Find a folder..."),
                tr("No folder with this name."),
                move |query, cx| {
                    let options = FolderChoices {
                        chosen: &filtered.read(cx).filter().folders,
                        with_subfolders: true,
                        ..Default::default()
                    };
                    folder_choices(&library.read(cx).contents().folders, query, options)
                },
                move |path, _, cx| {
                    list.update(cx, |list, cx| {
                        list.change_filter(|filter| toggle_folder(&mut filter.folders, path), cx);
                    });
                },
                cx,
            )
            .several()
        });
        let position = self.folders_anchor.below();
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_at(position, picker, window, cx);
        });
    }

    fn render_filters(
        &self,
        filter: &Filter,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = theme(window);
        let has_folders = !self.library.read(cx).contents().folders.is_empty();
        let chosen = filter.folders.iter().map(|path| {
            let left = path.clone();
            folder_chip(
                path,
                fill(tr("Stop filtering by {path}"), "path", path),
                true,
                window,
                cx.listener(move |this, _, _, cx| {
                    this.change_filter(cx, |filter| toggle_folder(&mut filter.folders, &left));
                }),
            )
        });
        let ways = [
            ("group-due", tr("Due date"), GroupBy::Due),
            ("group-folder", tr("Folder"), GroupBy::Folder),
            ("group-note", tr("Note"), GroupBy::Note),
        ]
        .map(|(id, label, way)| {
            chip(id, label, filter.group_by == way, window).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.change_filter(cx, |filter| filter.group_by = way);
                },
            ))
        });
        div()
            .id("task-filters")
            .a11y_group(gpui::Role::Group, tr("Filter tasks"))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .child(
                chip("only-mine", tr("Only mine"), filter.mine, window).on_click(cx.listener(
                    |this, _, _, cx| this.change_filter(cx, |filter| filter.mine = !filter.mine),
                )),
            )
            .when(has_folders, |view| {
                view.child(
                    chip(
                        "task-folders",
                        tr("Folders"),
                        !filter.folders.is_empty(),
                        window,
                    )
                    .relative()
                    .child(self.folders_anchor.track())
                    .on_click(cx.listener(|this, _, window, cx| this.choose_folders(window, cx))),
                )
            })
            .children(chosen)
            .child(div().mx_1().w(px(1.)).h_4().bg(colors.border_base))
            .child(
                div()
                    .text_size(TEXT_XS)
                    .text_color(colors.text_muted)
                    .child(tr("Group by")),
            )
            .children(ways)
    }

    fn recent_notes(
        &self,
        contents: &Contents,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = theme(window);
        let notes = contents.notes.iter().take(RECENT_NOTES).map(|note| {
            let open = contents
                .tasks
                .iter()
                .filter(|task| task.note_id == note.id && !task.done)
                .count();
            let id = note.id.clone();
            let title = title_or_untitled(&note.title);
            let mut detail = format!(
                "{} {}",
                day(note.created_at.date_naive(), false),
                time_text(note.created_at.time())
            );
            if open > 0 {
                let count = fill(tr("Open tasks: {open}"), "open", &open.to_string());
                detail = format!("{detail} · {count}");
            }
            div()
                .id(SharedString::from(format!("recent-{}", note.id)))
                .a11y_button(title.clone())
                .p_2()
                .rounded(radius::MD)
                .cursor_pointer()
                .hover(|view| view.bg(colors.overlay_hover))
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(TasksEvent::OpenNote(id.clone()));
                }))
                .child(
                    div()
                        .truncate()
                        .text_size(px(13.))
                        .line_height(px(20.))
                        .font_weight(MEDIUM)
                        .child(title),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(TEXT_XS)
                        .line_height(px(16.))
                        .text_color(colors.text_muted)
                        .child(detail),
                )
        });
        div()
            .w(px(248.))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .px_2()
                    .text_size(TEXT_XS)
                    .font_weight(MEDIUM)
                    .text_color(colors.text_muted)
                    .child(tr("Recent notes")),
            )
            .child(div().flex().flex_col().children(notes))
            .when(contents.notes.is_empty(), |view| {
                view.child(
                    div()
                        .px_2()
                        .text_size(px(13.))
                        .text_color(colors.text_muted)
                        .child(tr("No notes yet.")),
                )
            })
            .child(
                div()
                    .id("see-all-notes")
                    .a11y_button(tr("See all notes"))
                    .self_start()
                    .h_7()
                    .px(px(11.))
                    .flex()
                    .items_center()
                    .rounded(radius::MD)
                    .text_size(px(13.))
                    .font_weight(MEDIUM)
                    .cursor_pointer()
                    .hover(|view| view.bg(colors.overlay_hover))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(TasksEvent::ShowNotes)))
                    .child(tr("See all notes")),
            )
    }
}

impl Render for TasksPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let library = self.library.read(cx);
        let loaded = library.loaded();
        let contents = library.contents();
        let filter = self.list.read(cx).filter().clone();
        let empty = (loaded && self.list.read(cx).is_empty(cx)).then(|| {
            let (title, more) = if filter.done {
                (tr("Nothing done yet"), None)
            } else if !filter.folders.is_empty() {
                (tr("No open task in these folders"), None)
            } else if filter.mine && !contents.tasks.is_empty() {
                (tr("Nothing with your name"), None)
            } else {
                let more = tr("Tasks from your meetings appear here on their own. You can also write one above.");
                (tr("No open tasks"), Some(more))
            };
            empty_state("ListChecksIcon", title, more, window)
        });
        let wide = window.viewport_size().width >= px(1000.);
        let states = [
            ("tasks-open", tr_in("task status", "Open"), false),
            ("tasks-done", tr_in("task status", "Done"), true),
        ]
        .map(|(id, label, done)| {
            segment(id, label, filter.done == done, window).on_click(cx.listener(
                move |this, _, _, cx| this.change_filter(cx, |filter| filter.done = done),
            ))
        });
        Page::new("tasks-page")
            .wide()
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(page_title(tr("Tasks")).flex_1())
                    .child(segments(tr("Status"), window).children(states)),
            )
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_10()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap_5()
                            .child(self.new_task.clone())
                            .child(self.render_filters(&filter, window, cx))
                            .child(self.list.clone())
                            .children(empty),
                    )
                    .when(wide, |view| {
                        view.child(self.recent_notes(&contents, window, cx))
                    }),
            )
    }
}
