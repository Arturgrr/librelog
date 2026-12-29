use std::ops::Range;

use gpui::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, KeyDownEvent, Render, SharedString,
    Stateful, Subscription, Window, actions, div, prelude::*, px,
};

use crate::{
    i18n::tr,
    ui::{
        a11y::{Accessible, toggled},
        components::{TEXT_XS, icon, raise},
        input::{InputEvent, TextInput},
        theme::{radius, theme},
        tooltip::tooltip,
    },
};

actions!(note, [Find, Replace]);

/// What is looked for in an open note.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Query {
    pub text: String,
    pub match_case: bool,
    pub whole_word: bool,
}

impl Query {
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty()
    }

    /// Where the text has it.
    pub fn places(&self, text: &str) -> Vec<Range<usize>> {
        let wanted: Vec<char> = self.fold(self.text.trim()).map(|(_, c)| c).collect();
        if wanted.is_empty() {
            return Vec::new();
        }
        let folded: Vec<(usize, char)> = self.fold(text).collect();
        let mut places: Vec<Range<usize>> = Vec::new();
        for (at, window) in folded.windows(wanted.len()).enumerate() {
            if !window.iter().map(|(_, c)| c).eq(&wanted) {
                continue;
            }
            let start = window[0].0;
            let last = window[window.len() - 1].0;
            let end = last + text[last..].chars().next().map_or(0, char::len_utf8);
            let part_of_a_letter = at > 0 && folded[at - 1].0 == start;
            let overlaps = places.last().is_some_and(|place| start < place.end);
            if part_of_a_letter || overlaps || self.whole_word && !stands_alone(text, start..end) {
                continue;
            }
            places.push(start..end);
        }
        places
    }

    /// The letters to compare, with the place of the one each comes from.
    fn fold<'a>(&self, text: &'a str) -> impl Iterator<Item = (usize, char)> + 'a {
        let match_case = self.match_case;
        text.char_indices().flat_map(move |(at, letter)| {
            let exact = match_case.then_some(letter);
            let lower = (!match_case).then(|| letter.to_lowercase());
            exact
                .into_iter()
                .chain(lower.into_iter().flatten())
                .map(move |letter| (at, letter))
        })
    }
}

fn stands_alone(text: &str, place: Range<usize>) -> bool {
    let is_word = |letter: char| letter.is_alphanumeric() || letter == '_';
    !text[..place.start].chars().next_back().is_some_and(is_word)
        && !text[place.end..].chars().next().is_some_and(is_word)
}

pub enum FindEvent {
    /// What to look for changed, or which of the places is the one in use.
    Changed,
    Replace {
        with: String,
        all: bool,
    },
    Closed,
}

/// The bar that looks for a text in what is open.
pub struct FindBar {
    query: Entity<TextInput>,
    with: Entity<TextInput>,
    match_case: bool,
    whole_word: bool,
    /// Whether what is open can be written in.
    writes: bool,
    replaces: bool,
    at: usize,
    total: usize,
    _typed: Subscription,
}

impl EventEmitter<FindEvent> for FindBar {}

impl Focusable for FindBar {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.query.focus_handle(cx)
    }
}

impl FindBar {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let line = |hint: SharedString, cx: &mut Context<Self>| {
            cx.new(|cx| {
                TextInput::new(hint.clone(), cx)
                    .inline()
                    .text_size(TEXT_XS)
                    .label(hint)
            })
        };
        let query = line(tr("Search..."), cx);
        let with = line(tr("Replace with..."), cx);
        let typed = cx.subscribe(&query, |this, _, event, cx| {
            if matches!(event, InputEvent::Changed) {
                this.changed(cx);
            }
        });
        Self {
            query,
            with,
            match_case: false,
            whole_word: false,
            writes: false,
            replaces: false,
            at: 0,
            total: 0,
            _typed: typed,
        }
    }

    pub fn query(&self, cx: &App) -> Query {
        Query {
            text: self.query.read(cx).buffer.text.clone(),
            match_case: self.match_case,
            whole_word: self.whole_word,
        }
    }

    /// Which of the places is the one in use.
    pub fn at(&self) -> usize {
        self.at
    }

    #[cfg(test)]
    pub fn total(&self) -> usize {
        self.total
    }

    pub fn found(&mut self, total: usize, cx: &mut Context<Self>) {
        let at = self.at.min(total.saturating_sub(1));
        if (self.at, self.total) != (at, total) {
            (self.at, self.total) = (at, total);
            cx.notify();
        }
    }

    pub fn set_writes(&mut self, writes: bool, cx: &mut Context<Self>) {
        if self.writes != writes {
            self.writes = writes;
            cx.notify();
        }
    }

    pub fn toggle_replace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.replaces = !self.replaces;
        let input = if self.replaces && self.writes {
            &self.with
        } else {
            &self.query
        };
        window.focus(&input.focus_handle(cx), cx);
        cx.notify();
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.at = 0;
        cx.emit(FindEvent::Changed);
        cx.notify();
    }

    fn step(&mut self, back: bool, cx: &mut Context<Self>) {
        if self.total == 0 {
            return;
        }
        let step = if back { self.total - 1 } else { 1 };
        self.at = (self.at + step) % self.total;
        cx.emit(FindEvent::Changed);
        cx.notify();
    }

    fn replace(&self, all: bool, cx: &mut Context<Self>) {
        if self.total > 0 {
            let with = self.with.read(cx).buffer.text.clone();
            cx.emit(FindEvent::Replace { with, all });
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let modifiers = event.keystroke.modifiers;
        match event.keystroke.key.as_str() {
            "escape" => cx.emit(FindEvent::Closed),
            "enter" if self.with.focus_handle(cx).is_focused(window) => {
                self.replace(modifiers.secondary(cx), cx);
            }
            "enter" => self.step(modifiers.shift, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn sign(
        id: &'static str,
        label: SharedString,
        icon_name: &'static str,
        window: &Window,
    ) -> Stateful<gpui::Div> {
        let colors = theme(window);
        div()
            .id(id)
            .debug_selector(|| id.into())
            .a11y_button(label.clone())
            .p(px(2.))
            .rounded(radius::SM)
            .cursor_pointer()
            .hover(|view| view.bg(colors.overlay_hover))
            .tooltip(tooltip(label, None))
            .child(icon(icon_name, px(14.), colors.icon_muted))
    }

    fn line(input: &Entity<TextInput>, window: &Window) -> gpui::Div {
        raise(div(), window)
            .h_7()
            .px_2()
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(radius::MD)
            .bg(theme(window).card)
            .child(div().flex_1().min_w_0().child(input.clone()))
    }
}

impl Render for FindBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let none = self.total == 0;
        let choice = |view: Stateful<gpui::Div>, on: bool| {
            view.aria_toggled(toggled(on))
                .when(on, |view| view.bg(colors.overlay_pressed))
        };
        let count = if none {
            "0/0".to_owned()
        } else {
            format!("{}/{}", self.at + 1, self.total)
        };
        div()
            .id("find")
            .debug_selector(|| "find".into())
            .role(gpui::Role::Search)
            .capture_key_down(cx.listener(Self::key))
            .flex()
            .flex_col()
            .gap_1()
            .child(
                Self::line(&self.query, window)
                    .child(
                        choice(
                            Self::sign("find-case", tr("Match case"), "TextFontIcon", window),
                            self.match_case,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.match_case = !this.match_case;
                            this.changed(cx);
                        })),
                    )
                    .child(
                        choice(
                            Self::sign(
                                "find-word",
                                tr("Match whole word"),
                                "TextSquareIcon",
                                window,
                            ),
                            self.whole_word,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.whole_word = !this.whole_word;
                            this.changed(cx);
                        })),
                    )
                    .when(self.writes, |view| {
                        view.child(
                            choice(
                                Self::sign("find-replace", tr("Replace"), "Exchange01Icon", window),
                                self.replaces,
                            )
                            .on_click(cx.listener(
                                |this, _, window, cx| {
                                    this.toggle_replace(window, cx);
                                },
                            )),
                        )
                    })
                    .child(
                        div()
                            .id("find-count")
                            .a11y_status(count.clone(), false)
                            .text_size(px(10.))
                            .text_color(colors.text_muted)
                            .child(count),
                    )
                    .child(
                        Self::sign(
                            "find-previous",
                            tr("Previous match"),
                            "ArrowUp01Icon",
                            window,
                        )
                        .when(none, |view| view.opacity(0.5))
                        .on_click(cx.listener(|this, _, _, cx| this.step(true, cx))),
                    )
                    .child(
                        Self::sign("find-next", tr("Next match"), "ArrowDown01Icon", window)
                            .when(none, |view| view.opacity(0.5))
                            .on_click(cx.listener(|this, _, _, cx| this.step(false, cx))),
                    )
                    .child(
                        Self::sign("find-close", tr("Close"), "Cancel01Icon", window)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(FindEvent::Closed))),
                    ),
            )
            .when(self.replaces && self.writes, |view| {
                view.child(
                    Self::line(&self.with, window)
                        .child(
                            Self::sign("replace-one", tr("Replace"), "Exchange01Icon", window)
                                .on_click(cx.listener(|this, _, _, cx| this.replace(false, cx))),
                        )
                        .child(
                            Self::sign("replace-all", tr("Replace all"), "RepeatIcon", window)
                                .on_click(cx.listener(|this, _, _, cx| this.replace(true, cx))),
                        ),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn places(text: &str, wanted: &str, match_case: bool, whole_word: bool) -> Vec<Range<usize>> {
        let query = Query {
            text: wanted.into(),
            match_case,
            whole_word,
        };
        query.places(text)
    }

    #[test]
    fn a_text_is_found_whatever_the_case_and_its_letters() {
        assert_eq!(places("Ação e reação", "ação", false, false).len(), 2);
        assert_eq!(places("Ação e reação", "ação", false, true), vec![0..6]);
        assert_eq!(places("Ação e reação", "ação", true, false).len(), 1);
        assert_eq!(places("aaaa", "aa", false, false), [0..2, 2..4]);
        assert_eq!(places("İstanbul", "stan", false, false), vec![2..6]);
        assert!(places("nada", "  ", false, false).is_empty());
    }
}
