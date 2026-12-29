//! A shortcut, the same wherever it is shown: its keys, the other ways to press
//! it, a switch that keeps them while it is off and the way back to the default.

use std::rc::Rc;

use gpui::{AnyElement, App, SharedString, Window, div, prelude::*, px};

use super::{
    form::Form,
    index,
    keys::{
        Binding, Bindings, DICTATION, MAX_SHORTCUTS, Mode, Shortcut, conflict, read, sides, usual,
        written,
    },
    recorder::{Slot, in_conflict, keycaps, store_shortcut},
};
use crate::{
    hotkeys::Kind,
    i18n::{fill, tr},
    ui::{
        a11y::Accessible,
        components::{TEXT, TEXT_XS, icon, icon_button, raise},
        controls::switch,
        theme::{MEDIUM, radius, theme},
    },
    views::menu::MenuItem,
};

impl Form<'_, '_> {
    /// The shortcuts of a group as rows of one card.
    pub fn shortcuts<'s>(
        &mut self,
        shortcuts: impl IntoIterator<Item = &'s Shortcut>,
    ) -> AnyElement {
        let colors = theme(self.window);
        let rows: Vec<_> = shortcuts
            .into_iter()
            .map(|shortcut| self.shortcut(Shortcut::of(shortcut.key)))
            .collect();
        div()
            .rounded(radius::LG)
            .border_1()
            .border_color(colors.border_muted)
            .p_1()
            .flex()
            .flex_col()
            .children(rows)
            .into_any_element()
    }

    fn shortcut(&mut self, shortcut: &'static Shortcut) -> AnyElement {
        let colors = theme(self.window);
        let key = shortcut.key;
        let title = index::title(shortcut.id);
        let state = read(shortcut, &self.settings);
        let trouble = conflict(shortcut, &self.settings)
            .map(|(keys, other)| in_conflict(&written(&keys), index::title(other.id)));
        let refused = self
            .view
            .refused
            .as_ref()
            .filter(|(of, _)| *of == key)
            .map(|(_, problem)| problem.clone());
        let recorded = match self.view.recording.as_ref().map(|recording| recording.slot) {
            Some(Slot::Of(of, index)) if of == key => Some(index),
            _ => None,
        };
        let mut chips: Vec<AnyElement> = Vec::new();
        for (at, binding) in state.list.iter().enumerate() {
            chips.push(if recorded == Some(at) {
                self.recording_chip(&title)
            } else {
                self.binding(shortcut, &state, at, binding)
            });
        }
        if recorded.is_some_and(|at| at >= state.list.len()) {
            chips.push(self.recording_chip(&title));
        } else if state.list.len() < MAX_SHORTCUTS {
            let at = state.list.len();
            let start = self.cx.listener(move |view, _, window, cx| {
                view.record_keys(Slot::Of(key, at), window, cx);
            });
            let id = SharedString::from(format!("add-{key}"));
            chips.push(if at == 0 {
                div()
                    .id(id.clone())
                    .debug_selector(|| id.to_string())
                    .a11y_button(tr("Add shortcut"))
                    .h_7()
                    .px_2()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .rounded(radius::MD)
                    .text_size(TEXT)
                    .font_weight(MEDIUM)
                    .cursor_pointer()
                    .hover(|view| view.bg(colors.overlay_hover))
                    .on_click(start)
                    .child(icon("PlusIcon", px(14.), colors.text_base))
                    .child(tr("Add shortcut"))
                    .into_any_element()
            } else {
                icon_button(id, tr("Add another shortcut"), "PlusIcon", self.window)
                    .on_click(start)
                    .into_any_element()
            });
        }
        let usual = usual(shortcut);
        let back = (!state.are_usual(&usual)).then(|| {
            let id = SharedString::from(format!("usual-{key}"));
            let next = Bindings {
                on: !usual.is_empty(),
                list: usual,
            };
            icon_button(id, tr("Back to the default"), "RotateCcwIcon", self.window)
                .on_click(move |_, _, cx| store_shortcut(shortcut, &next, cx))
        });
        let has_keys = !state.list.is_empty();
        let turned = Bindings {
            on: !state.on,
            list: state.list.clone(),
        };
        let turn = switch(
            SharedString::from(format!("switch-{key}")),
            fill(tr("Turn on {title}"), "title", &title),
            state.on,
            has_keys,
            self.window,
        )
        .when(has_keys, |view| {
            view.on_click(move |_, _, cx| store_shortcut(shortcut, &turned, cx))
        });
        let small = |text: SharedString| {
            div()
                .text_size(TEXT_XS)
                .line_height(px(16.))
                .mt(px(2.))
                .child(text)
        };
        let view = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_x_6()
            .gap_y_2()
            .px(px(14.))
            .py_3()
            .rounded(radius::SM)
            .child(
                div()
                    .min_w(px(208.))
                    .flex_1()
                    .child(
                        div()
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .font_weight(MEDIUM)
                            .child(title.clone()),
                    )
                    .child(small((shortcut.description)()).text_color(colors.text_muted))
                    .children(trouble.map(|text| small(text).text_color(colors.danger)))
                    .children(refused.map(|text| {
                        div()
                            .id(SharedString::from(format!("refused-{key}")))
                            .a11y_status(text.clone(), true)
                            .child(small(text).text_color(colors.danger))
                    })),
            )
            .child(
                div()
                    .ml_auto()
                    .max_w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_end()
                            .gap(px(6.))
                            .children(chips),
                    )
                    .children(back)
                    .child(turn),
            );
        self.found(shortcut.id, view)
    }

    fn recording_chip(&mut self, title: &SharedString) -> AnyElement {
        let label = fill(tr("New shortcut for {title}"), "title", title);
        self.view
            .render_recording(label, self.window, self.cx)
            .map_or_else(|| div().into_any_element(), IntoElement::into_any_element)
    }

    fn binding(
        &mut self,
        shortcut: &'static Shortcut,
        state: &Bindings,
        at: usize,
        binding: &Binding,
    ) -> AnyElement {
        let colors = theme(self.window);
        let key = shortcut.key;
        let name = written(&binding.shortcut);
        let segment = |id: String, label: SharedString| {
            div()
                .debug_selector(|| id.clone())
                .id(SharedString::from(id))
                .a11y_button(label)
                .h_7()
                .flex()
                .items_center()
                .cursor_pointer()
                .hover(|view| view.bg(colors.overlay_hover))
        };
        let menu = (shortcut.kind == Kind::Dictation).then(|| {
            let items = binding_menu(shortcut, state, at, binding);
            let anchor_id = SharedString::from(format!("menu-{key}-{at}"));
            let anchor = self.view.anchors.entry(anchor_id).or_default().clone();
            let overlays = self.view.overlays.clone();
            (!items.is_empty()).then(|| {
                segment(
                    format!("mode-{key}-{at}"),
                    fill(tr("Mode for {label}"), "label", &name),
                )
                .relative()
                .px_1()
                .gap_1()
                .text_size(TEXT_XS)
                .text_color(colors.text_muted)
                .child(anchor.track())
                .children(binding.mode.map(Mode::label))
                .child(icon("ArrowDown01Icon", px(12.), colors.icon_muted))
                .on_click(move |_, window, cx| {
                    let (items, at) = (items.clone(), anchor.below());
                    overlays.update(cx, |overlays, cx| {
                        overlays.open_menu(items, at, window, cx);
                    });
                })
            })
        });
        let mut without = state.clone();
        without.list.remove(at);
        raise(div(), self.window)
            .h_7()
            .flex()
            .items_center()
            .rounded(radius::MD)
            .bg(colors.bg_button_neutral)
            .child(
                segment(
                    format!("keys-{key}-{at}"),
                    fill(tr("Change shortcut {0}"), "0", &name),
                )
                .px(px(6.))
                .when(!state.on, |view| view.opacity(0.5))
                .on_click(self.cx.listener(move |view, _, window, cx| {
                    view.record_keys(Slot::Of(key, at), window, cx);
                }))
                .child(keycaps(&binding.shortcut, self.window)),
            )
            .children(menu.flatten())
            .child(
                segment(
                    format!("remove-{key}-{at}"),
                    fill(tr("Remove shortcut {0}"), "0", &name),
                )
                .px_1()
                .on_click(move |_, _, cx| store_shortcut(shortcut, &without, cx))
                .child(icon("XIcon", px(13.), colors.icon_muted)),
            )
            .into_any_element()
    }
}

/// How the keys start a dictation, and which side of a modifier alone they are.
fn binding_menu(
    shortcut: &'static Shortcut,
    state: &Bindings,
    at: usize,
    binding: &Binding,
) -> Vec<MenuItem> {
    let item = |label, is_chosen, next: Binding| {
        let mut state = state.clone();
        state.list[at] = next;
        let run = Rc::new(move |_: &mut Window, cx: &mut App| store_shortcut(shortcut, &state, cx));
        MenuItem::choice(label, is_chosen, move |window, cx| run(window, cx))
    };
    let mut items = Vec::new();
    if shortcut.key == DICTATION {
        for mode in Mode::ALL {
            let next = Binding {
                mode: Some(mode),
                ..binding.clone()
            };
            items.push(item(mode.label(), binding.mode == Some(mode), next));
        }
    }
    let Some([either, left, right]) = sides(&binding.shortcut) else {
        return items;
    };
    let names = [
        (left, tr("Left")),
        (either, tr("Either side")),
        (right, tr("Right")),
    ];
    for (index, (key, name)) in names.into_iter().enumerate() {
        let next = Binding {
            shortcut: (*key).to_owned(),
            mode: binding.mode,
        };
        let mut side = item(name, *key == binding.shortcut, next);
        if index == 0 {
            side = side.under(tr("Which key"));
            if !items.is_empty() {
                side = side.apart();
            }
        }
        items.push(side);
    }
    items
}
