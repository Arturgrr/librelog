use std::rc::Rc;

use gpui::{
    App, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, KeyDownEvent, Render,
    ScrollHandle, SharedString, Subscription, Window, div, prelude::*, px,
};

use crate::{
    i18n::{fill, tr},
    store::{folders, is_under},
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, field, floating, icon, title_or_untitled},
        input::{InputEvent, TextInput},
        template_icon::folder_icon,
        theme::{radius, theme},
    },
};

const MAX_NOTES: usize = 30;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Mark {
    #[default]
    None,
    /// Chosen through a folder above it.
    Covered,
    Chosen,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choice {
    pub key: String,
    pub label: SharedString,
    pub icon: Option<&'static str>,
    /// The folder whose icon it has.
    pub folder: Option<String>,
    pub depth: usize,
    pub mark: Mark,
}

type Choices = Rc<dyn Fn(&str, &App) -> Vec<Choice>>;
type Pick = Rc<dyn Fn(&str, &mut Window, &mut App)>;

/// A list to choose from, with a search.
pub struct Picker {
    query: Entity<TextInput>,
    choices: Choices,
    pick: Pick,
    nothing: SharedString,
    hint: Option<SharedString>,
    title: Option<(SharedString, SharedString)>,
    /// Stays open, for a choice of several.
    several: bool,
    /// Drawn inside a dialog or another list, which has its own surface.
    bare: bool,
    active: usize,
    scroll: ScrollHandle,
    _typed: Subscription,
}

impl EventEmitter<DismissEvent> for Picker {}

impl Focusable for Picker {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.query.focus_handle(cx)
    }
}

impl Picker {
    pub fn new(
        placeholder: SharedString,
        nothing: SharedString,
        choices: impl Fn(&str, &App) -> Vec<Choice> + 'static,
        pick: impl Fn(&str, &mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        let query = cx.new(|cx| {
            TextInput::new(placeholder.clone(), cx)
                .inline()
                .text_size(TEXT)
                .label(placeholder)
        });
        let typed = cx.subscribe(&query, |this, _, event, cx| {
            if matches!(event, InputEvent::Changed) {
                this.active = 0;
                this.scroll.scroll_to_item(0);
                cx.notify();
            }
        });
        Self {
            query,
            choices: Rc::new(choices),
            pick: Rc::new(pick),
            nothing,
            hint: None,
            title: None,
            several: false,
            bare: false,
            active: 0,
            scroll: ScrollHandle::new(),
            _typed: typed,
        }
    }

    pub fn several(mut self) -> Self {
        self.several = true;
        self
    }

    pub fn bare(mut self) -> Self {
        self.bare = true;
        self
    }

    /// For a list that is a dialog of its own.
    pub fn titled(mut self, title: SharedString, description: SharedString) -> Self {
        self.title = Some((title, description));
        self
    }

    pub fn hint(mut self, hint: SharedString) -> Self {
        self.hint = Some(hint);
        self
    }

    fn listed(&self, cx: &App) -> Vec<Choice> {
        (self.choices)(self.query.read(cx).buffer.text.trim(), cx)
    }

    fn choose(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (pick, key) = (self.pick.clone(), key.to_owned());
        if !self.several {
            cx.emit(DismissEvent);
        }
        window.defer(cx, move |window, cx| pick(&key, window, cx));
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let choices = self.listed(cx);
        if choices.is_empty() {
            return;
        }
        let at = self.active.min(choices.len() - 1);
        match event.keystroke.key.as_str() {
            "down" => self.active = (at + 1) % choices.len(),
            "up" => self.active = (at + choices.len() - 1) % choices.len(),
            "enter" => {
                let key = choices[at].key.clone();
                self.choose(&key, window, cx);
            }
            _ => return,
        }
        self.scroll.scroll_to_item(self.active);
        cx.stop_propagation();
        cx.notify();
    }
}

impl Render for Picker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let choices = self.listed(cx);
        let active = self.active.min(choices.len().saturating_sub(1));
        let empty = choices.is_empty();
        let rows = choices.into_iter().enumerate().map(|(index, choice)| {
            let key = choice.key;
            div()
                .id(("choice", index))
                .a11y_option(choice.label.clone(), choice.mark == Mark::Chosen)
                .h_7()
                .flex_shrink_0()
                .pl(px(8. + 14. * choice.depth as f32))
                .pr_2()
                .flex()
                .items_center()
                .gap_2()
                .rounded(radius::SM)
                .cursor_pointer()
                .when(index == active, |view| view.bg(colors.overlay_hover))
                .on_mouse_move(cx.listener(move |this, _, _, cx| {
                    if this.active != index {
                        this.active = index;
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.choose(&key, window, cx);
                }))
                .children(
                    choice
                        .icon
                        .map(|name| icon(name, px(14.), colors.icon_muted)),
                )
                .children(
                    choice
                        .folder
                        .map(|path| folder_icon(path, px(14.), colors.icon_muted)),
                )
                .child(div().min_w_0().flex_1().truncate().child(choice.label))
                .children(match choice.mark {
                    Mark::None => None,
                    Mark::Covered => Some(icon("CheckIcon", px(14.), colors.icon_faint)),
                    Mark::Chosen => Some(icon("CheckIcon", px(14.), colors.icon_base)),
                })
        });
        let note = |text: SharedString| {
            div()
                .px_2()
                .text_size(TEXT_XS)
                .line_height(px(16.))
                .text_color(colors.text_muted)
                .child(text)
        };
        let surface = if self.bare {
            div().w_full()
        } else if self.title.is_some() {
            floating(window).w(px(384.)).p_4()
        } else {
            floating(window).w(px(288.)).p(px(6.))
        };
        let heading = self.title.clone().map(|(title, description)| {
            div()
                .pb_2()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(title))
                .child(div().text_color(colors.text_muted).child(description))
        });
        surface
            .capture_key_down(cx.listener(Self::key))
            .flex()
            .flex_col()
            .gap_1()
            .text_size(TEXT)
            .children(heading)
            .child(field(self.query.clone(), Some("Search01Icon"), window))
            .child(
                div()
                    .id("choices")
                    .role(gpui::Role::ListBox)
                    .max_h(px(256.))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .flex()
                    .flex_col()
                    .children(rows),
            )
            .when(empty, |view| {
                view.child(note(self.nothing.clone()).py(px(6.)))
            })
            .children(self.hint.clone().map(|hint| {
                note(hint)
                    .pt(px(6.))
                    .border_t_1()
                    .border_color(colors.border_muted)
            }))
    }
}

/// Which folders a list offers, and how.
#[derive(Default)]
pub struct FolderChoices<'a> {
    pub chosen: &'a [String],
    /// A folder that can't be chosen, with everything in it.
    pub without: Option<&'a str>,
    /// A chosen folder stands for its subfolders too.
    pub with_subfolders: bool,
    /// Offers to make the folder that was typed and doesn't exist.
    pub can_create: bool,
    /// An option above the folders, with an empty path.
    pub first: Option<(SharedString, bool)>,
}

pub fn folder_choices(paths: &[String], query: &str, options: FolderChoices) -> Vec<Choice> {
    let wanted = query.trim_start_matches('#').to_lowercase();
    let mark = |path: &String| {
        if options.chosen.contains(path) {
            Mark::Chosen
        } else if options.with_subfolders
            && options.chosen.iter().any(|other| is_under(path, other))
        {
            Mark::Covered
        } else {
            Mark::None
        }
    };
    let first = options
        .first
        .filter(|_| wanted.is_empty())
        .map(|(label, chosen)| Choice {
            label,
            mark: if chosen { Mark::Chosen } else { Mark::None },
            ..Default::default()
        });
    let found = paths
        .iter()
        .filter(|path| {
            path.to_lowercase().contains(&wanted)
                && !options.without.is_some_and(|folder| is_under(path, folder))
        })
        .map(|path| Choice {
            key: path.clone(),
            label: if wanted.is_empty() {
                folders::name(path).to_owned().into()
            } else {
                path.replace('/', " / ").into()
            },
            folder: Some(path.clone()),
            icon: None,
            depth: if wanted.is_empty() {
                path.matches('/').count()
            } else {
                0
            },
            mark: mark(path),
        });
    let new = folders::typed_path(query)
        .filter(|typed| {
            let typed = typed.to_lowercase();
            options.can_create && !paths.iter().any(|path| path.to_lowercase() == typed)
        })
        .map(|typed| Choice {
            label: fill(tr("Create “{typed}”"), "typed", &typed),
            key: typed,
            icon: Some("PlusIcon"),
            ..Default::default()
        });
    first.into_iter().chain(found).chain(new).collect()
}

pub fn note_choices(
    notes: &[crate::store::NoteItem],
    query: &str,
    chosen: Option<&str>,
) -> Vec<Choice> {
    let wanted = query.to_lowercase();
    notes
        .iter()
        .filter(|note| note.title.to_lowercase().contains(&wanted))
        .take(MAX_NOTES)
        .map(|note| Choice {
            key: note.id.clone(),
            label: title_or_untitled(&note.title),
            mark: if chosen == Some(&note.id) {
                Mark::Chosen
            } else {
                Mark::None
            },
            ..Default::default()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(choices: &[Choice]) -> Vec<&str> {
        choices.iter().map(|choice| choice.key.as_str()).collect()
    }

    #[test]
    fn folders_are_offered_as_a_tree_or_as_what_was_searched() {
        let paths = ["home", "work", "work/a", "work/a/b"].map(String::from);
        let chosen = ["work/a".to_owned()];
        let options = || FolderChoices {
            chosen: &chosen,
            with_subfolders: true,
            ..Default::default()
        };
        let tree = folder_choices(&paths, "", options());
        assert_eq!(keys(&tree), ["home", "work", "work/a", "work/a/b"]);
        assert_eq!((tree[3].label.as_ref(), tree[3].depth), ("b", 2));
        assert_eq!(
            tree.iter().map(|choice| choice.mark).collect::<Vec<_>>(),
            [Mark::None, Mark::None, Mark::Chosen, Mark::Covered]
        );
        let found = folder_choices(&paths, "#A/B", options());
        assert_eq!(keys(&found), ["work/a/b"]);
        assert_eq!(
            (found[0].label.as_ref(), found[0].depth),
            ("work / a / b", 0)
        );
    }

    #[test]
    fn a_folder_does_not_move_into_itself_and_a_new_one_is_offered_once() {
        let paths = ["work", "work/a", "workshop"].map(String::from);
        let without = FolderChoices {
            without: Some("work"),
            first: Some(("Top level".into(), true)),
            ..Default::default()
        };
        assert_eq!(keys(&folder_choices(&paths, "", without)), ["", "workshop"]);
        let create = |query| {
            let options = FolderChoices {
                can_create: true,
                ..Default::default()
            };
            folder_choices(&paths, query, options)
        };
        assert_eq!(keys(&create("Work/A")), ["work/a"]);
        assert_eq!(keys(&create("work / b")), ["work/b"]);
        assert_eq!(keys(&create("../x")), Vec::<&str>::new());
    }
}
