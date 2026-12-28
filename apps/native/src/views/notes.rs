use std::{collections::HashSet, rc::Rc};

use chrono::{DateTime, Datelike as _, Local};
use gpui::{
    App, Context, Entity, EventEmitter, MouseButton, MouseDownEvent, Pixels, Point, Render,
    SharedString, Subscription, Window, div, list, prelude::*, px,
};

use super::folders::{Dragged, NoteDrag};

use crate::{
    i18n::{day, fill, tr},
    library::Library,
    store::{NoteItem, is_under},
    ui::{
        a11y::Accessible,
        components::{field, folder_line, icon, mono, small_label, title_or_untitled},
        input::{InputEvent, TextInput},
        theme::{MEDIUM, radius, theme},
    },
};

pub const WIDTH: Pixels = px(252.);

pub enum NotesEvent {
    Open(String),
    Menu(Rc<NoteItem>, Point<Pixels>),
}

#[derive(Clone)]
enum Line {
    Day(SharedString),
    Note(Rc<NoteItem>, SharedString),
}

/// The second column: the notes, or the ones of a folder and its subfolders.
pub struct NotesList {
    library: Entity<Library>,
    query: Entity<TextInput>,
    folder: Option<String>,
    selected: Option<String>,
    lines: Rc<Vec<Line>>,
    list: gpui::ListState,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<NotesEvent> for NotesList {}

impl NotesList {
    pub fn new(library: Entity<Library>, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| {
            TextInput::new(tr("Search notes or folders..."), cx)
                .inline()
                .text_size(px(13.))
                .label(tr("Search"))
        });
        let subscriptions = [
            cx.observe(&library, |this, _, cx| this.arrange(cx)),
            cx.subscribe(&query, |this, _, event, cx| {
                if matches!(event, InputEvent::Changed) {
                    this.arrange(cx);
                }
            }),
        ];
        let mut notes = Self {
            library,
            query,
            folder: None,
            selected: None,
            lines: Rc::default(),
            list: gpui::ListState::new(0, gpui::ListAlignment::Top, px(300.)),
            _subscriptions: subscriptions,
        };
        notes.arrange(cx);
        notes
    }

    pub fn show_folder(&mut self, folder: Option<String>, cx: &mut Context<Self>) {
        if self.folder != folder {
            self.folder = folder;
            self.query
                .update(cx, |query, cx| query.set_text(String::new(), cx));
            self.arrange(cx);
            self.list.scroll_to(gpui::ListOffset::default());
        }
    }

    pub fn select(&mut self, note: Option<String>, cx: &mut Context<Self>) {
        self.selected = note;
        cx.notify();
    }

    pub fn focus_search(&self, window: &mut Window, cx: &mut App) {
        self.query.update(cx, |query, cx| {
            query.select_all(cx);
            gpui::Focusable::focus_handle(query, cx).focus(window, cx);
        });
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let contents = self.library.read(cx).contents();
        let query = self.query.read(cx).buffer.text.trim().to_lowercase();
        let now = Local::now();
        let mut lines = Vec::new();
        let mut last: Option<SharedString> = None;
        for note in &contents.notes {
            let here = self
                .folder
                .as_ref()
                .is_none_or(|folder| note.folders.iter().any(|path| is_under(path, folder)));
            let found = query.is_empty()
                || note.title.to_lowercase().contains(&query)
                || note
                    .folders
                    .iter()
                    .any(|path| path.to_lowercase().contains(&query));
            if !here || !found {
                continue;
            }
            let (group, timed) = day_group(note.created_at, now);
            if last.as_ref() != Some(&group) {
                lines.push(Line::Day(group.clone()));
                last = Some(group);
            }
            let time = note.created_at.format("%H:%M");
            let when = if timed {
                time.to_string()
            } else {
                let short = note.created_at.year() == now.year();
                format!("{}, {time}", day(note.created_at.date_naive(), short))
            };
            lines.push(Line::Note(Rc::new(note.clone()), when.into()));
        }
        let top = self.list.logical_scroll_top();
        self.list.reset(lines.len());
        self.list.scroll_to(top);
        self.lines = Rc::new(lines);
        cx.notify();
    }

    fn render_note(
        &self,
        index: usize,
        note: &Rc<NoteItem>,
        when: SharedString,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let colors = theme(window);
        let selected = self.selected.as_deref() == Some(&note.id);
        let id = note.id.clone();
        let title = title_or_untitled(&note.title);
        let menu = note.clone();
        let drag = NoteDrag {
            id: note.id.clone(),
            title: title.clone(),
        };
        div()
            .pb(px(2.))
            .child(
                div()
                    .id(("note", index))
                    .a11y_row(title.clone(), selected)
                    .w_full()
                    .px_3()
                    .py_2()
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(radius::MD)
                    .cursor_pointer()
                    .map(|view| {
                        if selected {
                            view.bg(colors.layer_2)
                        } else {
                            view.hover(|view| view.bg(colors.overlay_hover))
                        }
                    })
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(NotesEvent::Open(id.clone()));
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                            // The window would take the focus from the menu.
                            cx.stop_propagation();
                            cx.emit(NotesEvent::Menu(menu.clone(), event.position));
                        }),
                    )
                    .on_drag(drag, |drag, _, _, cx| {
                        let label = drag.title.clone();
                        cx.new(|_| Dragged {
                            icon: "NoteIcon",
                            label,
                        })
                    })
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .children(folder_line(&note.folders, colors))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(13.))
                                    .line_height(px(20.))
                                    .font_weight(MEDIUM)
                                    .child(title),
                            )
                            .child(mono(when).text_color(colors.text_muted)),
                    )
                    .when(note.locked, |view| {
                        view.child(icon("LockPasswordIcon", px(14.), colors.text_muted))
                    }),
            )
            .into_any_element()
    }
}

/// The group a day is in, and whether the time alone tells its notes apart.
fn day_group(date: DateTime<Local>, now: DateTime<Local>) -> (SharedString, bool) {
    let days = (now.date_naive() - date.date_naive()).num_days();
    let label = match days {
        ..=0 => return (tr("Today"), true),
        1 => return (tr("Yesterday"), true),
        2..=6 => {
            let text = fill(tr("{absDays} days ago"), "absDays", &days.to_string());
            return (text, true);
        }
        7..=27 => match (days as f32 / 7.).round() as i64 {
            1 => tr("a week ago"),
            weeks => fill(tr("{weeks} weeks ago"), "weeks", &weeks.to_string()),
        },
        _ => {
            let months = (now.year() - date.year()) * 12 + now.month() as i32 - date.month() as i32;
            match months.max(1) {
                1 => tr("a month ago"),
                months => fill(tr("{months} months ago"), "months", &months.to_string()),
            }
        }
    };
    (label, false)
}

/// The folders to show in a tree where `closed` ones hide what they hold.
pub fn visible_folders<'a>(folders: &'a [String], closed: &HashSet<String>) -> Vec<&'a String> {
    folders
        .iter()
        .filter(|path| {
            path.match_indices('/')
                .all(|(end, _)| !closed.contains(&path[..end]))
        })
        .collect()
}

impl Render for NotesList {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let title: SharedString = match &self.folder {
            Some(path) => path.rsplit('/').next().unwrap_or(path).to_owned().into(),
            None => tr("Notes"),
        };
        let loaded = self.library.read(cx).loaded();
        let lines = self.lines.clone();
        let rows = cx.entity();
        div()
            .w(WIDTH)
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .px_2()
            .border_l_1()
            .border_color(colors.border_muted)
            .child(
                div()
                    .h_12()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .pl(px(6.))
                    .text_size(px(13.))
                    .font_weight(MEDIUM)
                    .when(self.folder.is_some(), |view| {
                        view.child(icon("Folder01Icon", px(16.), colors.icon_muted))
                    })
                    .child(div().truncate().child(title)),
            )
            .child(
                div()
                    .pb_2()
                    .child(field(self.query.clone(), Some("Search01Icon"), window)),
            )
            .child(if lines.is_empty() {
                div()
                    .px_3()
                    .py_6()
                    .text_center()
                    .text_size(px(13.))
                    .text_color(colors.text_muted)
                    .when(loaded, |view| view.child(tr("No notes here.")))
                    .into_any_element()
            } else {
                list(self.list.clone(), move |index, window, cx| {
                    match lines.get(index).cloned() {
                        Some(Line::Day(day)) => small_label(day, window).into_any_element(),
                        Some(Line::Note(note, when)) => rows.update(cx, |this, cx| {
                            this.render_note(index, &note, when, window, cx)
                        }),
                        None => div().into_any_element(),
                    }
                })
                .flex_1()
                .min_h_0()
                .into_any_element()
            })
    }
}

#[cfg(test)]
mod tests {
    use chrono::{Duration, TimeZone as _};

    use super::*;

    #[test]
    fn days_group_as_the_current_list_does() {
        let now = Local.with_ymd_and_hms(2026, 12, 28, 12, 0, 0).unwrap();
        let group = |days: i64| {
            let (label, timed) = day_group(now - Duration::days(days), now);
            (label.to_string(), timed)
        };
        assert_eq!(group(0), ("Today".into(), true));
        assert_eq!(group(1), ("Yesterday".into(), true));
        assert_eq!(group(6), ("6 days ago".into(), true));
        assert_eq!(group(10), ("a week ago".into(), false));
        assert_eq!(group(11), ("2 weeks ago".into(), false));
        assert_eq!(group(28), ("a month ago".into(), false));
        assert_eq!(group(70), ("2 months ago".into(), false));
    }

    #[test]
    fn a_closed_folder_hides_everything_under_it() {
        let folders = ["work", "work/a", "work/a/b", "workshop"].map(String::from);
        let closed = HashSet::from(["work".to_owned()]);
        assert_eq!(visible_folders(&folders, &closed), ["work", "workshop"]);
        let closed = HashSet::from(["work/a".to_owned()]);
        assert_eq!(
            visible_folders(&folders, &closed),
            ["work", "work/a", "workshop"]
        );
    }
}
