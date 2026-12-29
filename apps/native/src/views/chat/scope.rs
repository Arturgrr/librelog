use chrono::{Days, Local, NaiveDate};
use gpui::{
    App, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, Render, SharedString,
    Stateful, Subscription, Window, div, prelude::*, px,
};

use super::ChatView;
use crate::{
    assistant::{QuestionScope, Range, ScopeNote, assistant},
    i18n::{day, fill, tr},
    library::Library,
    store::folders,
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, floating, icon, text_button, title_or_untitled},
        controls::select_button,
        theme::{MEDIUM, radius, theme},
    },
    views::{
        calendar::Calendar,
        picker::{Choice, FolderChoices, Mark, Picker, folder_choices, note_choices},
    },
};

const PRESETS: [u64; 3] = [7, 30, 90];

fn preset_label(days: u64) -> SharedString {
    match days {
        7 => tr("Last 7 days"),
        30 => tr("Last 30 days"),
        _ => tr("Last 90 days"),
    }
}

fn change_scope(change: impl FnOnce(&mut QuestionScope), cx: &mut App) {
    assistant(cx).update(cx, |assistant, cx| {
        let mut scope = assistant.scope.clone();
        change(&mut scope);
        assistant.set_scope(scope, cx);
    });
}

fn toggle_folder(chosen: &mut Vec<String>, path: &str) {
    if chosen.iter().any(|other| other == path) {
        chosen.retain(|other| other != path);
    } else {
        // A folder stands for the ones inside it.
        chosen.retain(|other| !crate::store::is_under(other, path));
        chosen.push(path.to_owned());
    }
}

/// Chooses the time, the folders and the meetings of the next questions.
pub(super) struct ScopePicker {
    folders: Option<Entity<Picker>>,
    notes: Entity<Picker>,
    /// The first or the last day is being chosen.
    dating: Option<(bool, Entity<Calendar>, Subscription)>,
    _scope: Subscription,
}

impl EventEmitter<DismissEvent> for ScopePicker {}

impl Focusable for ScopePicker {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.notes.focus_handle(cx)
    }
}

impl ScopePicker {
    pub fn new(library: Entity<Library>, cx: &mut Context<Self>) -> Self {
        let has_folders = !library.read(cx).contents().folders.is_empty();
        let folders = has_folders.then(|| {
            let library = library.clone();
            cx.new(|cx| {
                Picker::new(
                    tr("Folders"),
                    tr("No folder with this name."),
                    move |query, cx| {
                        let chosen = assistant(cx).read(cx).scope.folders.clone();
                        let options = FolderChoices {
                            chosen: &chosen,
                            with_subfolders: true,
                            ..FolderChoices::default()
                        };
                        folder_choices(&library.read(cx).contents().folders, query, options)
                    },
                    |path, _, cx| {
                        change_scope(|scope| toggle_folder(&mut scope.folders, path), cx);
                    },
                    cx,
                )
                .several()
                .bare()
            })
        });
        let known = library.clone();
        let notes = cx.new(|cx| {
            Picker::new(
                tr("Search meetings"),
                tr("No results found"),
                move |query, cx| {
                    let contents = library.read(cx).contents();
                    let open: Vec<_> = contents
                        .notes
                        .iter()
                        .filter(|note| !note.locked)
                        .cloned()
                        .collect();
                    let entity = assistant(cx);
                    let chosen = &entity.read(cx).scope.meetings;
                    let mark = |choice: Choice| Choice {
                        mark: if chosen.iter().any(|note| note.id == choice.key) {
                            Mark::Chosen
                        } else {
                            Mark::None
                        },
                        ..choice
                    };
                    let found = note_choices(&open, query, None).into_iter();
                    found.take(8).map(mark).collect()
                },
                move |id, _, cx| {
                    let contents = known.read(cx).contents();
                    let title = contents.notes.iter().find(|note| note.id == id);
                    let title = title.map(|note| note.title.clone()).unwrap_or_default();
                    change_scope(
                        |scope| {
                            let before = scope.meetings.len();
                            scope.meetings.retain(|note| note.id != id);
                            if scope.meetings.len() == before {
                                let id = id.to_owned();
                                scope.meetings.push(ScopeNote { id, title });
                            }
                        },
                        cx,
                    );
                },
                cx,
            )
            .several()
            .bare()
        });
        Self {
            folders,
            notes,
            dating: None,
            _scope: cx.observe(&assistant(cx), |_, _, cx| cx.notify()),
        }
    }

    fn date(&mut self, first: bool, window: &mut Window, cx: &mut Context<Self>) {
        let days = assistant(cx)
            .read(cx)
            .scope
            .range
            .as_ref()
            .and_then(Range::days);
        let chosen = days.map(|(from, to)| if first { from } else { to });
        let calendar = cx.new(|cx| {
            Calendar::new(
                chosen,
                move |day, _, cx| {
                    let range = day.map(|day| {
                        let today = Local::now().date_naive();
                        let (from, to) = if first {
                            (day, days.map_or(today, |(_, to)| to))
                        } else {
                            (days.map_or(NaiveDate::default(), |(from, _)| from), day)
                        };
                        Range::between(from, to + Days::new(1))
                    });
                    change_scope(|scope| scope.range = range, cx);
                },
                cx,
            )
        });
        let closed = cx.subscribe(&calendar, |this, _, _: &DismissEvent, cx| {
            this.dating = None;
            cx.notify();
        });
        calendar.focus_handle(cx).focus(window, cx);
        self.dating = Some((first, calendar, closed));
        cx.notify();
    }
}

impl Render for ScopePicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let heading = |text| {
            div()
                .text_size(TEXT_XS)
                .font_weight(MEDIUM)
                .text_color(colors.text_muted)
                .child(text)
        };
        let days = assistant(cx)
            .read(cx)
            .scope
            .range
            .as_ref()
            .and_then(Range::days);
        let presets = PRESETS.into_iter().map(|days| {
            text_button(("scope-days", days as usize), preset_label(days), window)
                .h_6()
                .px_2()
                .text_size(TEXT_XS)
                .on_click(move |_, _, cx| {
                    change_scope(|scope| scope.range = Some(Range::last_days(days)), cx);
                })
        });
        let date = |first: bool, label: SharedString, cx: &mut Context<Self>| {
            let chosen = days.map(|(from, to)| if first { from } else { to });
            let shown = chosen.map_or(label.clone(), |date| day(date, false).into());
            select_button(
                ("scope-date", usize::from(first)),
                label,
                shown,
                chosen.is_none(),
                window,
            )
            .w(px(132.))
            .on_click(cx.listener(move |this, _, window, cx| this.date(first, window, cx)))
        };
        let section = || div().flex().flex_col().gap(px(6.));
        floating(window)
            .id("scope-picker")
            .debug_selector(|| "scope-picker".into())
            .w(px(320.))
            .p_3()
            .flex()
            .flex_col()
            .gap_3()
            .text_size(TEXT)
            .child(
                section()
                    .child(heading(tr("Time range")))
                    .child(div().flex().flex_wrap().gap_1().children(presets))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(date(true, tr("From"), cx))
                            .child("–")
                            .child(date(false, tr("To"), cx)),
                    )
                    .children(
                        self.dating
                            .as_ref()
                            .map(|(_, calendar, _)| calendar.clone()),
                    ),
            )
            .children(
                self.folders
                    .clone()
                    .map(|folders| section().child(heading(tr("Folders"))).child(folders)),
            )
            .child(
                section()
                    .child(heading(tr("Meetings")))
                    .child(self.notes.clone()),
            )
    }
}

impl ChatView {
    fn choose_scope(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let library = self.library.clone();
        let picker = cx.new(|cx| ScopePicker::new(library, cx));
        let position = self.limit.below();
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_at(position, picker, window, cx);
        });
    }

    /// What the next questions are limited to, and the way to change it.
    pub(super) fn render_scope(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = theme(window);
        let scope = assistant(cx).read(cx).scope.clone();
        let chip = |at: usize,
                    image: &'static str,
                    label: SharedString,
                    remove: Box<dyn Fn(&mut QuestionScope)>| {
            div()
                .max_w(px(192.))
                .h(px(20.))
                .pl(px(6.))
                .pr(px(2.))
                .flex()
                .items_center()
                .gap_1()
                .rounded(radius::MD)
                .bg(colors.layer_2)
                .child(icon(image, px(12.), colors.icon_muted))
                .child(div().min_w_0().truncate().child(label.clone()))
                .child(remove_button(at, label, window).on_click(move |_, _, cx| {
                    change_scope(|scope| remove(scope), cx);
                }))
        };
        let mut chips = Vec::new();
        if let Some((from, to)) = scope.range.as_ref().and_then(Range::days) {
            let label = format!("{} – {}", day(from, true), day(to, true));
            let remove = Box::new(|scope: &mut QuestionScope| scope.range = None);
            chips.push(chip(0, "Calendar03Icon", label.into(), remove));
        }
        for path in scope.folders {
            let label = folders::name(&path).to_owned().into();
            let remove = Box::new(move |scope: &mut QuestionScope| {
                scope.folders.retain(|other| *other != path);
            });
            chips.push(chip(chips.len(), "Folder01Icon", label, remove));
        }
        for note in scope.meetings {
            let label = title_or_untitled(&note.title);
            let remove = Box::new(move |scope: &mut QuestionScope| {
                scope.meetings.retain(|other| other.id != note.id);
            });
            chips.push(chip(chips.len(), "NoteEditIcon", label, remove));
        }
        div()
            .px_1()
            .pb_1()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .text_size(TEXT_XS)
            .child(
                div()
                    .id("chat-limit")
                    .debug_selector(|| "chat-limit".into())
                    .a11y_button(tr("Limit to…"))
                    .relative()
                    .h(px(20.))
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .gap_1()
                    .rounded(radius::MD)
                    .text_color(colors.text_muted)
                    .cursor_pointer()
                    .hover(|view| view.bg(colors.overlay_hover).text_color(colors.text_base))
                    .on_click(cx.listener(|this, _, window, cx| this.choose_scope(window, cx)))
                    .child(icon("FilterIcon", px(12.), colors.icon_muted))
                    .child(tr("Limit to…"))
                    .child(self.limit.track()),
            )
            .children(chips)
    }
}

fn remove_button(at: usize, label: SharedString, window: &Window) -> Stateful<gpui::Div> {
    let colors = theme(window);
    div()
        .id(("scope-remove", at))
        .debug_selector(move || format!("scope-remove-{at}"))
        .a11y_button(fill(tr("Remove {label} from the scope"), "label", &label))
        .p(px(2.))
        .flex_shrink_0()
        .rounded(radius::SM)
        .cursor_pointer()
        .hover(|view| view.bg(colors.overlay_hover))
        .child(icon("XIcon", px(12.), colors.icon_muted))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_stands_for_the_ones_in_it() {
        let mut chosen = vec!["work/a".to_owned(), "home".to_owned()];
        toggle_folder(&mut chosen, "work");
        assert_eq!(chosen, ["home", "work"]);
        toggle_folder(&mut chosen, "work");
        assert_eq!(chosen, ["home"]);
    }
}
