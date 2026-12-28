use std::collections::BTreeMap;

use chrono::{Local, NaiveDate};
use gpui::{
    Context, Entity, EventEmitter, Render, SharedString, Subscription, Window, div, prelude::*, px,
};

use crate::{
    i18n::{day, fill, tr, tr_in},
    library::Library,
    store::{self, Contents, Store, Task},
    ui::{
        a11y::Accessible,
        components::{
            TEXT_XS, button, checkbox, chip, empty_state, field, segment, segments,
            title_or_untitled,
        },
        input::{InputEvent, TextInput},
        theme::{MEDIUM, MONO, radius, theme},
    },
};

const RECENT_NOTES: usize = 4;

pub enum TasksEvent {
    OpenNote(String),
    ShowNotes,
}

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
    input: Entity<TextInput>,
    done: bool,
    mine: bool,
    error: Option<SharedString>,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<TasksEvent> for TasksPage {}

impl TasksPage {
    pub fn new(library: Entity<Library>, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            TextInput::new(tr("Add a task for today..."), cx)
                .inline()
                .text_size(px(13.))
                .label(tr("New task"))
        });
        let subscriptions = [
            cx.observe(&library, |_, _, cx| cx.notify()),
            cx.subscribe(&input, |this, _, event, cx| {
                if matches!(event, InputEvent::Submitted) {
                    this.add(cx);
                }
            }),
        ];
        Self {
            library,
            input,
            done: false,
            mine: false,
            error: None,
            _subscriptions: subscriptions,
        }
    }

    fn add(&mut self, cx: &mut Context<Self>) {
        let text = self.input.read(cx).buffer.text.trim().to_owned();
        if text.is_empty() {
            return;
        }
        self.done = false;
        let kept = text.clone();
        self.input
            .update(cx, |input, cx| input.set_text(String::new(), cx));
        self.write(
            cx.global::<Store>()
                .spawn(|db| async move { store::add_task(&db, &text, "").await }),
            tr("Could not save the task."),
            Some(kept),
            cx,
        );
    }

    fn set_done(&mut self, id: String, done: bool, cx: &mut Context<Self>) {
        self.write(
            cx.global::<Store>()
                .spawn(move |db| async move { store::set_task_done(&db, &id, done).await }),
            tr("Could not update the task."),
            None,
            cx,
        );
    }

    /// Says when a write failed, and gives back the text that would be lost.
    fn write(
        &mut self,
        work: tokio::task::JoinHandle<anyhow::Result<()>>,
        failed: SharedString,
        text: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.error = None;
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(())) = work.await {
                return;
            }
            let _ = this.update(cx, |this, cx| {
                this.error = Some(failed);
                if let Some(text) = text {
                    this.input.update(cx, |input, cx| {
                        if input.buffer.text.is_empty() {
                            input.set_text(text, cx);
                        }
                    });
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn groups(&self, contents: &Contents) -> BTreeMap<Due, Vec<Task>> {
        let today = today();
        let mut groups: BTreeMap<Due, Vec<Task>> = BTreeMap::new();
        for task in &contents.tasks {
            if task.done == self.done && (!self.mine || task.owner_id == contents.owner_id) {
                groups
                    .entry(Due::of(&task.due, &today))
                    .or_default()
                    .push(task.clone());
            }
        }
        for tasks in groups.values_mut() {
            tasks.sort_by(|left, right| {
                let due = if self.done {
                    std::cmp::Ordering::Equal
                } else {
                    left.due.cmp(&right.due)
                };
                due.then_with(|| right.date.cmp(&left.date))
            });
        }
        groups
    }

    fn render_task(
        &self,
        task: &Task,
        owner_id: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = theme(window);
        let owner = if task.owner_id == owner_id {
            Some(tr("Me"))
        } else {
            (!task.owner_name.is_empty()).then(|| task.owner_name.clone().into())
        };
        let due = NaiveDate::parse_from_str(&task.due, "%Y-%m-%d")
            .ok()
            .map(|date| fill(tr("Due {due}"), "due", &day(date, false)));
        let overdue = !task.done && Due::of(&task.due, &today()) == Due::Overdue;
        let folders = task
            .folders
            .iter()
            .map(|path| path.replace('/', " / "))
            .collect::<Vec<_>>()
            .join(", ");
        let note = (!task.note_id.is_empty()).then(|| title_or_untitled(&task.note_title));
        let toggle = (task.id.clone(), !task.done);
        let note_id = task.note_id.clone();
        let opens = !note_id.is_empty();
        div()
            .flex()
            .items_start()
            .gap_3()
            .px_2()
            .py_2()
            .rounded(radius::LG)
            .hover(|view| view.bg(colors.overlay_hover))
            .child(
                checkbox(
                    SharedString::from(format!("done-{}", task.id)),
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
                    .id(SharedString::from(format!("task-{}", task.id)))
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .when(opens, |view| {
                        view.a11y_button(task.text.clone())
                            .cursor_pointer()
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(TasksEvent::OpenNote(note_id.clone()));
                            }))
                    })
                    .child(
                        div()
                            .text_size(px(13.))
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
                            .when(!folders.is_empty(), |view| view.child(div().child(folders)))
                            .children(note.map(|note| div().child(note))),
                    ),
            )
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
                note.created_at.format("%H:%M")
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
        let colors = theme(window);
        let library = self.library.read(cx);
        let loaded = library.loaded();
        let contents = library.contents();
        let groups = self.groups(&contents);
        let wide = window.viewport_size().width >= px(1000.);
        let sections: Vec<_> = groups
            .iter()
            .map(|(due, tasks)| {
                let rows: Vec<_> = tasks
                    .iter()
                    .map(|task| self.render_task(task, &contents.owner_id, window, cx))
                    .collect();
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .px_2()
                            .flex()
                            .gap_1()
                            .text_size(TEXT_XS)
                            .font_weight(MEDIUM)
                            .text_color(if *due == Due::Overdue && !self.done {
                                colors.danger
                            } else {
                                colors.text_muted
                            })
                            .child(due.label())
                            .child(
                                div()
                                    .font_family(MONO)
                                    .text_color(colors.text_faint)
                                    .child(tasks.len().to_string()),
                            ),
                    )
                    .children(rows)
            })
            .collect();
        let empty = sections.is_empty().then(|| {
            if self.done {
                empty_state("ListChecksIcon", tr("Nothing done yet"), None, window)
            } else if self.mine {
                empty_state("ListChecksIcon", tr("Nothing with your name"), None, window)
            } else {
                empty_state(
                    "ListChecksIcon",
                    tr("No open tasks"),
                    Some(tr("Tasks from your meetings appear here on their own. You can also write one above.")),
                    window,
                )
            }
        });
        div()
            .id("tasks-page")
            .size_full()
            .overflow_y_scroll()
            .flex()
            .justify_center()
            .child(
                div()
                    .w_full()
                    .max_w(px(1024.))
                    .h_auto()
                    .px_8()
                    .py_10()
                    .flex()
                    .flex_col()
                    .gap_6()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .child(
                                div()
                                    .id("tasks-title")
                                    .a11y_heading(tr("Tasks"), 1)
                                    .flex_1()
                                    .text_size(px(20.))
                                    .line_height(px(28.))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(tr("Tasks")),
                            )
                            .child(
                                segments(tr("Status"), window)
                                    .child(
                                        segment(
                                            "tasks-open",
                                            tr_in("task status", "Open"),
                                            !self.done,
                                            window,
                                        )
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.done = false;
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                    .child(
                                        segment(
                                            "tasks-done",
                                            tr_in("task status", "Done"),
                                            self.done,
                                            window,
                                        )
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.done = true;
                                                cx.notify();
                                            }),
                                        ),
                                    ),
                            ),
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
                                    .child(
                                        div()
                                            .flex()
                                            .gap_2()
                                            .child(field(self.input.clone(), None, window))
                                            .child(
                                                button("add-task", tr("Add"), "PlusIcon", window)
                                                    .flex_shrink_0()
                                                    .on_click(
                                                        cx.listener(|this, _, _, cx| this.add(cx)),
                                                    ),
                                            ),
                                    )
                                    .children(self.error.clone().map(|error| {
                                        div()
                                            .id("tasks-error")
                                            .a11y_status(error.clone(), true)
                                            .text_size(px(13.))
                                            .text_color(colors.danger)
                                            .child(error)
                                    }))
                                    .child(
                                        div().flex().child(
                                            chip("only-mine", tr("Only mine"), self.mine, window)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.mine = !this.mine;
                                                    cx.notify();
                                                })),
                                        ),
                                    )
                                    .children(sections)
                                    .children(empty.filter(|_| loaded)),
                            )
                            .when(wide, |view| {
                                view.child(self.recent_notes(&contents, window, cx))
                            }),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::Due;

    #[test]
    fn due_dates_group_against_today() {
        let of = |due| Due::of(due, "2026-12-28");
        assert_eq!(of("2026-12-27"), Due::Overdue);
        assert_eq!(of("2026-12-28"), Due::Today);
        assert_eq!(of("2027-01-01"), Due::Upcoming);
        assert_eq!(of(""), Due::None);
        assert!(Due::Overdue < Due::Today && Due::Upcoming < Due::None);
    }
}
