use std::collections::BTreeMap;

use chrono::{Local, NaiveDate};
use gpui::{
    AnyElement, Context, Entity, EventEmitter, Focusable as _, Render, SharedString, Stateful,
    Subscription, Window, div, prelude::*, px,
};

use super::{
    calendar::Calendar,
    overlays::{Anchor, Overlays, succeeded},
    place_picker::PlacePicker,
};
use crate::{
    i18n::{day, fill, tr},
    library::Library,
    store::{self, Contents, Place, Store, Task, TaskEdit, folders, is_under},
    ui::{
        a11y::Accessible,
        components::{
            TEXT, TEXT_XS, checkbox, field, icon, icon_button, primary_button, text_button,
            title_or_untitled,
        },
        input::{InputEvent, TextInput},
        template_icon::folder_icon,
        theme::{MEDIUM, MONO, radius, theme},
    },
};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Due {
    Overdue,
    Today,
    Upcoming,
    None,
}

impl Due {
    pub fn of(due: &str, today: &str) -> Self {
        match due {
            "" => Self::None,
            due if due < today => Self::Overdue,
            due if due == today => Self::Today,
            _ => Self::Upcoming,
        }
    }

    fn label(self) -> SharedString {
        match self {
            Self::Overdue => tr("Overdue"),
            Self::Today => tr("Due today"),
            Self::Upcoming => tr("Upcoming"),
            Self::None => tr("No due date"),
        }
    }
}

pub fn today() -> String {
    Local::now().format("%Y-%m-%d").to_string()
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum GroupBy {
    #[default]
    Due,
    Folder,
    Note,
    /// One list without titles.
    Nothing,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filter {
    pub done: bool,
    pub mine: bool,
    /// Any of these or their subfolders; every task when empty.
    pub folders: Vec<String>,
    pub group_by: GroupBy,
}

/// What a group stands for. Tasks without a folder or a note come last.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Group {
    All,
    Due(Due),
    Folder(Vec<String>, String),
    /// In the order the notes come, and their ids.
    Note(usize, String),
    Nowhere,
}

fn groups(contents: &Contents, filter: &Filter, today: &str) -> BTreeMap<Group, Vec<Task>> {
    let mut tasks: Vec<_> = contents
        .tasks
        .iter()
        .filter(|task| {
            let here = filter.folders.is_empty()
                || filter
                    .folders
                    .iter()
                    .any(|folder| task.folders.iter().any(|path| is_under(path, folder)));
            task.done == filter.done && (!filter.mine || task.owner_id == contents.owner_id) && here
        })
        .collect();
    tasks.sort_by(|left, right| {
        let due = if filter.done {
            std::cmp::Ordering::Equal
        } else {
            (left.due.is_empty(), &left.due).cmp(&(right.due.is_empty(), &right.due))
        };
        due.then_with(|| right.date.cmp(&left.date))
    });
    let mut notes: Vec<&str> = Vec::new();
    let mut groups: BTreeMap<Group, Vec<Task>> = BTreeMap::new();
    for task in tasks {
        let keys = match filter.group_by {
            GroupBy::Nothing => vec![Group::All],
            GroupBy::Due => vec![Group::Due(Due::of(&task.due, today))],
            // A task in several folders is under each of them.
            GroupBy::Folder if !task.folders.is_empty() => task
                .folders
                .iter()
                .map(|path| Group::Folder(folders::sort_key(path), path.clone()))
                .collect(),
            GroupBy::Note if !task.note_id.is_empty() => {
                let at = notes
                    .iter()
                    .position(|id| *id == task.note_id)
                    .unwrap_or_else(|| {
                        notes.push(&task.note_id);
                        notes.len() - 1
                    });
                vec![Group::Note(at, task.note_id.clone())]
            }
            _ => vec![Group::Nowhere],
        };
        for key in keys {
            groups.entry(key).or_default().push(task.clone());
        }
    }
    groups
}

/// Turns a folder of the filter on or off. One stands for its subfolders, so
/// those leave the filter when it comes in.
pub fn toggle_folder(folders: &mut Vec<String>, path: &str) {
    if let Some(at) = folders.iter().position(|folder| folder == path) {
        folders.remove(at);
    } else {
        folders.retain(|folder| !is_under(folder, path));
        folders.push(path.to_owned());
    }
}

pub enum TaskListEvent {
    OpenNote(String),
}

struct Editing {
    task: Task,
    text: Entity<TextInput>,
    owner: Entity<TextInput>,
    mine: bool,
    due: String,
    due_anchor: Anchor,
    place_anchor: Anchor,
    saving: bool,
    _typed: [Subscription; 2],
}

/// Tasks in their groups, each one editable where it is.
pub struct TaskList {
    library: Entity<Library>,
    overlays: Entity<Overlays>,
    filter: Filter,
    editing: Option<Editing>,
    _library: Subscription,
}

impl EventEmitter<TaskListEvent> for TaskList {}

impl TaskList {
    pub fn new(
        library: Entity<Library>,
        overlays: Entity<Overlays>,
        filter: Filter,
        cx: &mut Context<Self>,
    ) -> Self {
        let changed = cx.observe(&library, |this, library, cx| {
            let contents = library.read(cx).contents();
            if let Some(editing) = &mut this.editing {
                match contents
                    .tasks
                    .iter()
                    .find(|task| task.id == editing.task.id)
                {
                    Some(task) => editing.task = task.clone(),
                    None => this.editing = None,
                }
            }
            cx.notify();
        });
        Self {
            library,
            overlays,
            filter,
            editing: None,
            _library: changed,
        }
    }

    pub fn filter(&self) -> &Filter {
        &self.filter
    }

    pub fn change_filter(&mut self, change: impl FnOnce(&mut Filter), cx: &mut Context<Self>) {
        change(&mut self.filter);
        cx.notify();
    }

    pub fn is_empty(&self, cx: &gpui::App) -> bool {
        groups(&self.library.read(cx).contents(), &self.filter, &today()).is_empty()
    }

    fn write(
        &self,
        work: tokio::task::JoinHandle<anyhow::Result<()>>,
        failed: SharedString,
        cx: &mut Context<Self>,
    ) {
        self.overlays
            .update(cx, |overlays, cx| overlays.watch(work, failed, cx));
    }

    fn set_done(&mut self, id: String, done: bool, cx: &mut Context<Self>) {
        let work = cx
            .global::<Store>()
            .spawn(move |db| async move { store::set_task_done(&db, &id, done).await });
        self.write(work, tr("Could not update the task."), cx);
    }

    fn delete(&mut self, id: String, cx: &mut Context<Self>) {
        let work = cx
            .global::<Store>()
            .spawn(move |db| async move { store::delete_task(&db, &id).await });
        self.write(work, tr("Could not delete the task."), cx);
    }

    fn move_to(&mut self, place: Place, cx: &mut Context<Self>) {
        let Some(editing) = &self.editing else {
            return;
        };
        let (id, from) = (editing.task.id.clone(), editing.task.place());
        let work = cx
            .global::<Store>()
            .spawn(move |db| async move { store::move_task(&db, &id, &from, &place).await });
        self.write(work, tr("Could not move the task."), cx);
    }

    fn leave_folder(&mut self, path: String, cx: &mut Context<Self>) {
        let Some(editing) = &self.editing else {
            return;
        };
        let id = editing.task.id.clone();
        let work = cx
            .global::<Store>()
            .spawn(move |db| async move { store::remove_task_folder(&db, &id, &path).await });
        self.write(work, tr("Could not move the task."), cx);
    }

    pub(super) fn edit(&mut self, task: &Task, window: &mut Window, cx: &mut Context<Self>) {
        let mine = task.owner_id == self.library.read(cx).contents().owner_id;
        let input = |label: SharedString, value: String, cx: &mut Context<Self>| {
            cx.new(|cx| {
                let mut input = TextInput::new(label.clone(), cx)
                    .inline()
                    .text_size(TEXT)
                    .label(label);
                input.set_text(value, cx);
                input
            })
        };
        let text = input(tr("Task"), task.text.clone(), cx);
        let name = if mine {
            String::new()
        } else {
            task.owner_name.clone()
        };
        let owner = input(tr("Owner"), name, cx);
        let typed = [&text, &owner].map(|field| {
            cx.subscribe(field, |this, _, event, cx| {
                if matches!(event, InputEvent::Submitted) {
                    this.save(cx);
                }
            })
        });
        text.focus_handle(cx).focus(window, cx);
        self.editing = Some(Editing {
            due: task.due.clone(),
            task: task.clone(),
            text,
            owner,
            mine,
            due_anchor: Anchor::default(),
            place_anchor: Anchor::default(),
            saving: false,
            _typed: typed,
        });
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(editing) = self.editing.as_mut().filter(|editing| !editing.saving) else {
            return;
        };
        let edit = TaskEdit {
            text: editing.text.read(cx).buffer.text.trim().to_owned(),
            owner_name: editing.owner.read(cx).buffer.text.clone(),
            mine: editing.mine,
            due: editing.due.clone(),
        };
        if edit.text.is_empty() {
            return;
        }
        editing.saving = true;
        let id = editing.task.id.clone();
        let edited = id.clone();
        let work = cx
            .global::<Store>()
            .spawn(move |db| async move { store::update_task(&db, &id, &edit).await });
        cx.spawn(async move |this, cx| {
            let saved = succeeded(work).await;
            let _ = this.update(cx, |this, cx| {
                let Some(editing) = this
                    .editing
                    .as_mut()
                    .filter(|editing| editing.task.id == edited)
                else {
                    return;
                };
                if saved {
                    this.editing = None;
                } else {
                    editing.saving = false;
                    this.overlays.update(cx, |overlays, cx| {
                        overlays.say_failed(tr("Could not save the task."), cx);
                    });
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn choose_due(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editing) = &self.editing else {
            return;
        };
        let chosen = date(&editing.due);
        let position = editing.due_anchor.below();
        let list = cx.weak_entity();
        let calendar = cx.new(|cx| {
            Calendar::new(
                chosen,
                move |day, _, cx| {
                    let _ = list.update(cx, |this, cx| {
                        if let Some(editing) = &mut this.editing {
                            editing.due = day.map(|day| day.to_string()).unwrap_or_default();
                            cx.notify();
                        }
                    });
                },
                cx,
            )
        });
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_at(position, calendar, window, cx);
        });
    }

    fn choose_place(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editing) = &self.editing else {
            return;
        };
        let (place, position) = (editing.task.place(), editing.place_anchor.below());
        let (list, library) = (cx.weak_entity(), self.library.clone());
        let picker = cx.new(|cx| {
            PlacePicker::new(
                library,
                place,
                move |place, _, cx| {
                    let _ = list.update(cx, |this, cx| this.move_to(place, cx));
                },
                cx,
            )
        });
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_at(position, picker, window, cx);
        });
    }

    fn render_editing(
        &self,
        editing: &Editing,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = theme(window);
        let due = date(&editing.due).map_or(tr("No due date"), |date| day(date, false).into());
        let place = editing.task.place();
        let others = editing
            .task
            .own_folders
            .iter()
            .filter(|path| !matches!(&place, Place::Folder(main) if main == *path))
            .map(|path| {
                let left = path.clone();
                folder_chip(
                    path,
                    fill(tr("Remove {path}"), "path", path),
                    false,
                    window,
                    cx.listener(move |this, _, _, cx| this.leave_folder(left.clone(), cx)),
                )
            });
        div()
            .debug_selector(|| "task-edit".into())
            .id("task-edit")
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    this.editing = None;
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .rounded(radius::LG)
            .border_1()
            .border_color(colors.border_base)
            .child(field(editing.text.clone(), None, window))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .when(!editing.mine, |view| {
                        view.child(div().w(px(192.)).child(field(
                            editing.owner.clone(),
                            Some("UserIcon"),
                            window,
                        )))
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_size(TEXT)
                            .text_color(colors.text_muted)
                            .child(
                                checkbox("task-mine", tr("Mine"), editing.mine, window).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        if let Some(editing) = &mut this.editing {
                                            editing.mine = !editing.mine;
                                            cx.notify();
                                        }
                                    }),
                                ),
                            )
                            .child(tr("Mine")),
                    )
                    .child(
                        opener(
                            "task-due",
                            "Calendar03Icon",
                            due,
                            &editing.due_anchor,
                            window,
                        )
                        .on_click(cx.listener(|this, _, window, cx| this.choose_due(window, cx))),
                    )
                    .when(editing.task.movable, |view| {
                        view.child(
                            place_button("task-place", &place, &editing.place_anchor, window)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.choose_place(window, cx);
                                })),
                        )
                    })
                    .children(others),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .when(editing.saving, |view| view.opacity(0.5))
                    .child(
                        text_button("task-cancel", tr("Cancel"), window).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.editing = None;
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        primary_button("task-save", tr("Save"), window)
                            .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                    ),
            )
            .into_any_element()
    }

    fn render_task(
        &self,
        group: usize,
        task: &Task,
        owner_id: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = theme(window);
        let owner = if task.owner_id == owner_id {
            Some(tr("Me"))
        } else {
            (!task.owner_name.is_empty()).then(|| task.owner_name.clone().into())
        };
        let due = date(&task.due).map(|date| fill(tr("Due {due}"), "due", &day(date, false)));
        let overdue = !task.done && Due::of(&task.due, &today()) == Due::Overdue;
        let shown_folder = match (&self.filter.group_by, self.filter.folders.as_slice()) {
            (GroupBy::Folder, _) => None,
            // The folder's own page says where its tasks are.
            (GroupBy::Nothing, [folder]) => Some(folder.as_str()),
            _ => Some(""),
        }
        .map(|here| {
            task.folders
                .iter()
                .filter(|path| path.as_str() != here)
                .map(|path| path.replace('/', " / "))
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default();
        let note = (!task.note_id.is_empty() && self.filter.group_by != GroupBy::Note)
            .then(|| title_or_untitled(&task.note_title));
        let toggle = (task.id.clone(), !task.done);
        let note_id = task.note_id.clone();
        let opens = !note_id.is_empty();
        // The same task can be in several groups.
        let row = SharedString::from(format!("task-{group}-{}", task.id));
        let (edited, deleted) = (task.clone(), task.id.clone());
        let part = |name: &str| SharedString::from(format!("{name}-{group}-{}", task.id));
        div()
            .id(row.clone())
            .group(row.clone())
            .flex()
            .items_start()
            .gap_3()
            .px_2()
            .py_2()
            .rounded(radius::LG)
            .hover(|view| view.bg(colors.overlay_hover))
            .child(
                checkbox(
                    part("done"),
                    if task.done {
                        tr("Mark as open")
                    } else {
                        tr("Mark as done")
                    },
                    task.done,
                    window,
                )
                .mt(px(3.))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set_done(toggle.0.clone(), toggle.1, cx);
                })),
            )
            .child(
                div()
                    .id(part("open"))
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .when(opens, |view| {
                        view.a11y_button(task.text.clone())
                            .cursor_pointer()
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(TaskListEvent::OpenNote(note_id.clone()));
                            }))
                    })
                    .child(
                        div()
                            .text_size(TEXT)
                            .line_height(px(20.))
                            .when(task.done, |view| {
                                view.text_color(colors.text_muted).line_through()
                            })
                            .child(task.text.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_x_3()
                            .text_size(TEXT_XS)
                            .line_height(px(16.))
                            .text_color(colors.text_muted)
                            .children(owner.map(|owner: SharedString| div().child(owner)))
                            .children(due.map(|due| {
                                div()
                                    .when(overdue, |view| view.text_color(colors.danger))
                                    .child(due)
                            }))
                            .when(!shown_folder.is_empty(), |view| {
                                view.child(div().child(shown_folder))
                            })
                            .children(note.map(|note| div().child(note))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .opacity(0.)
                    .group_hover(row, |view| view.opacity(1.))
                    .child(
                        icon_button(part("edit"), tr("Edit task"), "PencilEdit01Icon", window)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.edit(&edited, window, cx);
                            })),
                    )
                    .child(
                        icon_button(part("delete"), tr("Delete task"), "TrashIcon", window)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.delete(deleted.clone(), cx);
                            })),
                    ),
            )
            .into_any_element()
    }
}

fn date(due: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(due, "%Y-%m-%d").ok()
}

/// A quiet button that says what is chosen and opens a list to change it.
pub fn opener(
    id: &'static str,
    icon_name: &'static str,
    label: SharedString,
    anchor: &Anchor,
    window: &Window,
) -> Stateful<gpui::Div> {
    let colors = theme(window);
    div()
        .debug_selector(|| id.into())
        .id(id)
        .a11y_button(label.clone())
        .relative()
        .h_7()
        .max_w(px(224.))
        .flex_shrink_0()
        .px_2()
        .flex()
        .items_center()
        .gap(px(6.))
        .rounded(radius::MD)
        .text_size(TEXT_XS)
        .text_color(colors.text_muted)
        .cursor_pointer()
        .hover(|view| view.bg(colors.overlay_hover).text_color(colors.text_base))
        .child(icon(icon_name, px(13.), colors.icon_muted))
        .child(div().min_w_0().truncate().child(label))
        .child(icon("ArrowDown01Icon", px(11.), colors.icon_muted))
        .child(anchor.track())
}

pub fn place_button(
    id: &'static str,
    place: &Place,
    anchor: &Anchor,
    window: &Window,
) -> Stateful<gpui::Div> {
    let (image, label) = match place {
        Place::Nowhere => ("Folder01Icon", tr("Folder or note")),
        Place::Folder(path) => ("Folder01Icon", path.replace('/', " / ").into()),
        Place::Note { title, .. } => ("NoteIcon", title_or_untitled(title)),
    };
    opener(id, image, label, anchor, window)
}

/// A folder something is in or is filtered by, with the way to take it out.
pub fn folder_chip(
    path: &str,
    remove: SharedString,
    strong: bool,
    window: &Window,
    on_remove: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> gpui::Div {
    let colors = theme(window);
    let (surface, text) = if strong {
        (colors.text_base, colors.bg_base)
    } else {
        (colors.layer_2, colors.text_base)
    };
    div()
        .h_6()
        .pl(px(6.))
        .max_w_full()
        .flex()
        .items_center()
        .gap_1()
        .rounded(radius::SM)
        .bg(surface)
        .text_color(text)
        .text_size(TEXT_XS)
        .child(folder_icon(path, px(12.), text))
        .child(
            div()
                .min_w_0()
                .truncate()
                .child(folders::name(path).to_owned()),
        )
        .child(
            div()
                .id(SharedString::from(format!("leave-{path}")))
                .a11y_button(remove)
                .size_6()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|view| view.opacity(0.6))
                .on_click(on_remove)
                .child(icon("XIcon", px(11.), text)),
        )
}

impl Render for TaskList {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let contents = self.library.read(cx).contents();
        let groups = groups(&contents, &self.filter, &today());
        // Only one of the rows of a task in several groups is being edited.
        let mut editing = self.editing.as_ref();
        let sections: Vec<_> = groups
            .iter()
            .enumerate()
            .map(|(index, (group, tasks))| {
                let title: Option<SharedString> = match group {
                    Group::All => None,
                    Group::Due(due) => Some(due.label()),
                    Group::Folder(_, path) => Some(path.replace('/', " / ").into()),
                    Group::Note(..) => Some(title_or_untitled(&tasks[0].note_title)),
                    Group::Nowhere if self.filter.group_by == GroupBy::Note => Some(tr("No note")),
                    Group::Nowhere => Some(tr("No folder")),
                };
                let late = *group == Group::Due(Due::Overdue) && !self.filter.done;
                let rows: Vec<_> = tasks
                    .iter()
                    .map(
                        |task| match editing.take_if(|editing| editing.task.id == task.id) {
                            Some(editing) => self.render_editing(editing, window, cx),
                            None => self.render_task(index, task, &contents.owner_id, window, cx),
                        },
                    )
                    .collect();
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(title.map(|title| {
                        div()
                            .px_2()
                            .flex()
                            .gap_1()
                            .text_size(TEXT_XS)
                            .font_weight(MEDIUM)
                            .text_color(if late {
                                colors.danger
                            } else {
                                colors.text_muted
                            })
                            .child(title)
                            .child(
                                div()
                                    .font_family(MONO)
                                    .text_color(colors.text_faint)
                                    .child(tasks.len().to_string()),
                            )
                    }))
                    .children(rows)
            })
            .collect();
        div().flex().flex_col().gap_5().children(sections)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn due_dates_group_against_today() {
        let of = |due| Due::of(due, "2026-12-28");
        assert_eq!(of(""), Due::None);
        assert_eq!(of("2026-12-27"), Due::Overdue);
        assert_eq!(of("2026-12-28"), Due::Today);
        assert_eq!(of("2027-01-01"), Due::Upcoming);
    }

    fn task(id: &str, due: &str, note: &str, folders: &[&str]) -> Task {
        Task {
            id: id.into(),
            note_id: note.into(),
            note_title: note.into(),
            text: id.into(),
            done: false,
            due: due.into(),
            date: id.into(),
            owner_id: String::new(),
            owner_name: String::new(),
            folders: folders.iter().map(|path| (*path).to_owned()).collect(),
            own_folders: Vec::new(),
            movable: true,
        }
    }

    fn grouped(tasks: &[Task], filter: Filter) -> Vec<(Group, Vec<String>)> {
        let contents = Contents {
            tasks: tasks.to_vec(),
            ..Default::default()
        };
        groups(&contents, &filter, "2026-12-28")
            .into_iter()
            .map(|(group, tasks)| (group, tasks.into_iter().map(|task| task.id).collect()))
            .collect()
    }

    #[test]
    fn a_folder_filter_reaches_its_subfolders_and_each_group_of_a_task() {
        let tasks = [
            task("1", "", "n1", &["work/a", "Home"]),
            task("2", "2026-12-28", "", &["work"]),
            task("3", "2026-12-20", "n1", &[]),
        ];
        let by_folder = |folders: &[&str]| {
            let filter = Filter {
                folders: folders.iter().map(|path| (*path).to_owned()).collect(),
                group_by: GroupBy::Folder,
                ..Default::default()
            };
            grouped(&tasks, filter)
        };
        let paths = |groups: Vec<(Group, Vec<String>)>| -> Vec<(String, Vec<String>)> {
            groups
                .into_iter()
                .map(|(group, tasks)| match group {
                    Group::Folder(_, path) => (path, tasks),
                    _ => (String::new(), tasks),
                })
                .collect()
        };
        let group = |path: &str, id: &str| (path.to_owned(), vec![id.to_owned()]);
        assert_eq!(
            paths(by_folder(&[])),
            [
                group("Home", "1"),
                group("work", "2"),
                group("work/a", "1"),
                group("", "3")
            ]
        );
        assert_eq!(
            paths(by_folder(&["work"])),
            [group("Home", "1"), group("work", "2"), group("work/a", "1")]
        );
    }

    #[test]
    fn tasks_without_a_note_or_a_date_come_last() {
        let tasks = [
            task("1", "", "n1", &[]),
            task("2", "2026-12-28", "", &[]),
            task("3", "2026-12-30", "n2", &[]),
        ];
        let by_note = Filter {
            group_by: GroupBy::Note,
            ..Default::default()
        };
        let ids: Vec<_> = grouped(&tasks, by_note)
            .into_iter()
            .flat_map(|(_, tasks)| tasks)
            .collect();
        assert_eq!(ids, ["3", "1", "2"]);
        let flat = Filter {
            group_by: GroupBy::Nothing,
            ..Default::default()
        };
        assert_eq!(grouped(&tasks, flat)[0].1, ["2", "3", "1"]);
    }

    #[test]
    fn a_folder_of_the_filter_takes_the_place_of_its_subfolders() {
        let mut folders = vec!["work/a".to_owned(), "home".to_owned()];
        toggle_folder(&mut folders, "work");
        assert_eq!(folders, ["home", "work"]);
        toggle_folder(&mut folders, "home");
        assert_eq!(folders, ["work"]);
    }
}
