use std::{collections::HashSet, rc::Rc};

use chrono::{DateTime, Datelike as _, TimeZone};
use gpui::{
    Context, Entity, EventEmitter, MouseButton, MouseDownEvent, Pixels, Point, Render,
    SharedString, Subscription, Window, div, list, prelude::*, px,
};

use super::{
    folders::{Dragged, NoteDrag},
    list_column,
    menu::MenuItem,
    overlays::{Anchor, Overlays},
    picker::{FolderChoices, Picker, folder_choices},
    task_list::{folder_chip, toggle_folder},
};

use crate::{
    clock::Zone,
    i18n::{day, fill, plural, time_text, tr},
    library::Library,
    preferences::preferences,
    store::{NoteItem, folders, is_under},
    ui::{
        a11y::Accessible,
        components::{
            TEXT_XS, field, folder_line, icon, icon_button, mono, small_label, title_or_untitled,
        },
        input::{InputEvent, TextInput},
        template_icon::folder_icon,
        theme::{MEDIUM, radius, theme},
    },
};

pub enum NotesEvent {
    Open(String),
    Menu(Rc<NoteItem>, Point<Pixels>),
}

/// How the notes are listed.
#[derive(Clone, Default, PartialEq)]
struct View {
    by_folder: bool,
    oldest_first: bool,
    /// Only the notes in one of these or under it; all when empty.
    folders: Vec<String>,
}

#[derive(Clone)]
enum Line {
    Group(SharedString),
    Note(Rc<NoteItem>, SharedString),
}

/// The second column: the notes, or the ones of a folder and its subfolders.
pub struct NotesList {
    library: Entity<Library>,
    query: Entity<TextInput>,
    overlays: Entity<Overlays>,
    folder: Option<String>,
    view: View,
    view_anchor: Anchor,
    selected: Option<String>,
    lines: Rc<Vec<Line>>,
    list: gpui::ListState,
    _subscriptions: [Subscription; 3],
}

impl EventEmitter<NotesEvent> for NotesList {}

impl NotesList {
    pub fn new(
        library: Entity<Library>,
        overlays: Entity<Overlays>,
        cx: &mut Context<Self>,
    ) -> Self {
        let query = cx.new(|cx| {
            TextInput::new(tr("Search notes or folders..."), cx)
                .inline()
                .text_size(px(13.))
                .label(tr("Search"))
        });
        let subscriptions = [
            cx.observe(&library, |this, _, cx| this.arrange(cx)),
            cx.observe(&preferences(cx), |this, _, cx| this.arrange(cx)),
            cx.subscribe(&query, |this, _, event, cx| {
                if matches!(event, InputEvent::Changed) {
                    this.arrange(cx);
                }
            }),
        ];
        let mut notes = Self {
            library,
            query,
            overlays,
            folder: None,
            view: View::default(),
            view_anchor: Anchor::default(),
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
            let hint = match &self.folder {
                Some(_) => tr("Search this folder..."),
                None => tr("Search notes or folders..."),
            };
            self.query.update(cx, |query, cx| {
                query.set_placeholder(hint);
                query.set_text(String::new(), cx);
            });
            self.arrange(cx);
            self.list.scroll_to(gpui::ListOffset::default());
        }
    }

    pub fn select(&mut self, note: Option<String>, cx: &mut Context<Self>) {
        self.selected = note;
        cx.notify();
    }

    fn change_view(&mut self, change: impl FnOnce(&mut View), cx: &mut Context<Self>) {
        change(&mut self.view);
        self.arrange(cx);
        self.list.scroll_to(gpui::ListOffset::default());
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let contents = self.library.read(cx).contents();
        let query = self.query.read(cx).buffer.text.trim().to_lowercase();
        let found: Vec<_> = contents
            .notes
            .iter()
            .filter(|note| {
                let is_in =
                    |folder: &String| note.folders.iter().any(|path| is_under(path, folder));
                match &self.folder {
                    Some(folder) => is_in(folder),
                    None => self.view.folders.is_empty() || self.view.folders.iter().any(is_in),
                }
            })
            .filter(|note| is_found(note, &query))
            .collect();
        let lines = lines(&found, &self.view, Zone::now());
        let top = self.list.logical_scroll_top();
        self.list.reset(lines.len());
        self.list.scroll_to(top);
        self.lines = Rc::new(lines);
        cx.notify();
    }

    fn open_view_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let notes = cx.weak_entity();
        let choice = |label, chosen, change: fn(&mut View)| {
            let notes = notes.clone();
            MenuItem::choice(label, chosen, move |_, cx| {
                let _ = notes.update(cx, |notes, cx| notes.change_view(change, cx));
            })
        };
        let View {
            by_folder,
            oldest_first,
            ..
        } = self.view;
        let mut items = vec![
            choice(tr("Date"), !by_folder, |view| view.by_folder = false).under(tr("Grouping")),
            choice(tr("Folder"), by_folder, |view| view.by_folder = true),
            choice(tr("Newest"), !oldest_first, |view| {
                view.oldest_first = false;
            })
            .apart()
            .under(tr("Ordering")),
            choice(tr("Oldest"), oldest_first, |view| view.oldest_first = true),
        ];
        if !self.library.read(cx).contents().folders.is_empty() {
            items.push(
                MenuItem::new("Folder01Icon", tr("In folders"), move |window, cx| {
                    let _ = notes.update(cx, |notes, cx| notes.choose_folders(window, cx));
                })
                .apart(),
            );
        }
        let position = self.view_anchor.below();
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_menu(items, position, window, cx);
        });
    }

    fn choose_folders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (library, chosen, notes) = (self.library.clone(), cx.weak_entity(), cx.weak_entity());
        let picker = cx.new(|cx| {
            Picker::new(
                tr("Find a folder..."),
                tr("No folder with this name."),
                move |query, cx| {
                    let folders = chosen
                        .upgrade()
                        .map(|notes| notes.read(cx).view.folders.clone());
                    let options = FolderChoices {
                        chosen: &folders.unwrap_or_default(),
                        with_subfolders: true,
                        ..Default::default()
                    };
                    folder_choices(&library.read(cx).contents().folders, query, options)
                },
                move |path, _, cx| {
                    let _ = notes.update(cx, |notes, cx| {
                        notes.change_view(|view| toggle_folder(&mut view.folders, path), cx);
                    });
                },
                cx,
            )
            .several()
        });
        let position = self.view_anchor.below();
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_at(position, picker, window, cx);
        });
    }

    /// What the screens say of a folder that moved, or that is gone.
    pub fn follow_folder(&mut self, from: &str, to: Option<&str>, cx: &mut Context<Self>) {
        let folders = std::mem::take(&mut self.view.folders);
        self.view.folders = folders
            .iter()
            .filter_map(|path| folders::moved(path, from, to))
            .collect();
        self.arrange(cx);
    }

    fn render_view_button(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        icon_button("notes-view", tr("Sort notes"), "FilterIcon", window)
            .debug_selector(|| "notes-view".into())
            .when(self.view != View::default(), |view| {
                view.bg(theme(window).layer_2)
            })
            .relative()
            .child(self.view_anchor.track())
            .on_click(cx.listener(|this, _, window, cx| this.open_view_menu(window, cx)))
    }

    /// The folders the list is limited to, and how many notes that leaves.
    fn render_filter(&self, window: &Window, cx: &mut Context<Self>) -> Option<gpui::Div> {
        if self.folder.is_some() || self.view.folders.is_empty() {
            return None;
        }
        let chips = self.view.folders.iter().map(|path| {
            let left = path.clone();
            folder_chip(
                path,
                fill(tr("Stop filtering by {path}"), "path", path),
                true,
                window,
                cx.listener(move |this, _, _, cx| {
                    this.change_view(|view| toggle_folder(&mut view.folders, &left), cx);
                }),
            )
        });
        let mut ids: Vec<_> = self
            .lines
            .iter()
            .filter_map(|line| match line {
                Line::Note(note, _) => Some(note.id.as_str()),
                Line::Group(_) => None,
            })
            .collect();
        ids.sort_unstable();
        ids.dedup();
        let count = plural(
            tr("{count, plural, one {# note} other {# notes}}"),
            ids.len(),
        );
        Some(
            div()
                .pb_2()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(6.))
                .children(chips)
                .child(
                    div()
                        .text_size(TEXT_XS)
                        .text_color(theme(window).text_muted)
                        .child(count),
                ),
        )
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
        let folders = preferences(cx)
            .read(cx)
            .settings()
            .is_on("sidebar_show_folder")
            .then(|| folder_line(&note.folders, colors))
            .flatten();
        let drag = NoteDrag {
            id: note.id.clone(),
            title: title.clone(),
        };
        div()
            .pb(px(2.))
            .child(
                div()
                    .id(("note", index))
                    .debug_selector(|| format!("note-row-{}", note.id))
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
                            .children(folders)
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

/// Whether the title or a folder has the text, or a folder alone after a `#`.
fn is_found(note: &NoteItem, query: &str) -> bool {
    let (query, only_folders) = match query.strip_prefix('#') {
        Some(query) => (query, true),
        None => (query, false),
    };
    query.is_empty()
        || (!only_folders && note.title.to_lowercase().contains(query))
        || note
            .folders
            .iter()
            .any(|path| path.to_lowercase().contains(query))
}

/// The notes, which come newest first, under their groups. One in several
/// folders is under each of them.
fn lines(notes: &[&NoteItem], view: &View, now: DateTime<Zone>) -> Vec<Line> {
    let ordered: Vec<_> = if view.oldest_first {
        notes.iter().rev().copied().collect()
    } else {
        notes.to_vec()
    };
    let line = |note: &NoteItem, timed: bool| {
        let time = time_text(note.at().time());
        let when = if timed {
            time.to_string()
        } else {
            let short = note.at().year() == now.year();
            format!("{}, {time}", day(note.at().date_naive(), short))
        };
        Line::Note(Rc::new(note.clone()), when.into())
    };
    let mut lines = Vec::new();
    if view.by_folder {
        let mut paths: Vec<_> = ordered.iter().flat_map(|note| &note.folders).collect();
        paths.sort_by_cached_key(|path| folders::sort_key(path));
        paths.dedup();
        for path in paths {
            lines.push(Line::Group(path.replace('/', " / ").into()));
            let here = ordered.iter().filter(|note| note.folders.contains(path));
            lines.extend(here.map(|note| line(note, false)));
        }
        let mut unfiled = ordered
            .iter()
            .filter(|note| note.folders.is_empty())
            .peekable();
        if unfiled.peek().is_some() {
            lines.push(Line::Group(tr("No folder")));
            lines.extend(unfiled.map(|note| line(note, false)));
        }
        return lines;
    }
    let mut last: Option<SharedString> = None;
    for note in ordered {
        let (group, timed) = day_group(note.at(), now);
        if last.as_ref() != Some(&group) {
            lines.push(Line::Group(group.clone()));
            last = Some(group);
        }
        lines.push(line(note, timed));
    }
    lines
}

/// The group a day is in, and whether the time alone tells its notes apart.
pub(super) fn day_group<Tz: TimeZone>(
    date: DateTime<Tz>,
    now: DateTime<Tz>,
) -> (SharedString, bool) {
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
        let column = div().h_full().flex_shrink_0().flex().flex_col();
        list_column::sized(column.px_2(), cx)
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
                    .children(
                        self.folder
                            .clone()
                            .map(|path| folder_icon(path, px(16.), colors.icon_muted)),
                    )
                    .child(div().min_w_0().flex_1().truncate().child(title))
                    .when(self.folder.is_none(), |view| {
                        view.child(self.render_view_button(window, cx))
                    }),
            )
            .child(
                div()
                    .pb_2()
                    .child(field(self.query.clone(), Some("Search01Icon"), window)),
            )
            .children(self.render_filter(window, cx))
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
                        Some(Line::Group(group)) => small_label(group, window).into_any_element(),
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
    use chrono::Duration;

    use super::*;

    #[test]
    fn days_group_as_the_current_list_does() {
        let now = Zone.with_ymd_and_hms(2026, 12, 28, 12, 0, 0).unwrap();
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
    fn notes_are_listed_by_date_or_under_each_of_their_folders() {
        let now = Zone.with_ymd_and_hms(2026, 12, 28, 12, 0, 0).unwrap();
        let note = |id: &str, days: i64, folders: &[&str]| NoteItem {
            id: id.into(),
            title: format!("Title {id}"),
            created_at: (now - Duration::days(days)).to_utc(),
            folders: folders.iter().map(|path| (*path).to_owned()).collect(),
            locked: false,
            sensitive: false,
        };
        let notes = [
            note("a", 0, &["work/b", "Home"]),
            note("b", 0, &[]),
            note("c", 1, &["work/b"]),
        ];
        let shown = |by_folder, oldest_first| {
            let view = View {
                by_folder,
                oldest_first,
                folders: Vec::new(),
            };
            lines(&notes.iter().collect::<Vec<_>>(), &view, now)
                .into_iter()
                .map(|line| match line {
                    Line::Group(group) => format!("[{group}]"),
                    Line::Note(note, _) => note.id.clone(),
                })
                .collect::<String>()
        };
        assert_eq!(shown(false, false), "[Today]ab[Yesterday]c");
        assert_eq!(shown(false, true), "[Yesterday]c[Today]ba");
        assert_eq!(shown(true, false), "[Home]a[work / b]ac[No folder]b");
        assert!(is_found(&notes[0], "title"));
        assert!(!is_found(&notes[0], "#title"));
        assert!(is_found(&notes[0], "#home"));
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
