use std::collections::HashSet;

use gpui::{Context, Modifiers, Pixels, Point, SharedString, Window, div, prelude::*, px};

use super::{MeetingView, edits::turn_key};
use crate::{
    i18n::tr,
    store::{self, Part, Store, Turn},
    ui::{
        components::{TEXT_XS, floating, icon, icon_button, primary_button},
        theme::{MEDIUM, radius, theme},
    },
    views::speaker_picker::SpeakerPicker,
};

/// The turns that are chosen, to change them together.
#[derive(Default)]
pub(super) struct Chosen {
    keys: HashSet<String>,
    last: Option<String>,
}

impl Chosen {
    pub fn clear(&mut self) -> bool {
        self.last = None;
        !std::mem::take(&mut self.keys).is_empty()
    }

    pub fn has(&self, turn: &Turn) -> bool {
        !self.keys.is_empty() && turn_key(turn).is_some_and(|key| self.keys.contains(&key))
    }
}

/// The voice that turns become when they are joined: that of the first one, when
/// they are next to each other in the same recording.
fn joined(turns: &[Turn], chosen: &Chosen) -> Option<(Vec<Part>, Part)> {
    let places: Vec<usize> = (0..turns.len())
        .filter(|index| chosen.has(&turns[*index]))
        .collect();
    let (first, last) = (*places.first()?, *places.last()?);
    let parts: Vec<Part> = places
        .iter()
        .filter_map(|index| turns[*index].part.clone())
        .collect();
    let to = parts.first()?.clone();
    let together = places.len() > 1 && last - first + 1 == places.len();
    let same = parts
        .iter()
        .all(|part| part.transcript == to.transcript && part.key.channel == to.key.channel);
    let known = to.key.speaker_human_id.is_some() || to.key.speaker_index.is_some();
    (together && same && known).then_some((parts, to))
}

impl MeetingView {
    /// Whether a click chooses turns.
    pub(super) fn picks_turns(&self, modifiers: Modifiers, cx: &gpui::App) -> bool {
        !self.chosen.keys.is_empty() || modifiers.shift || modifiers.secondary(cx)
    }

    pub(super) fn choose_turn(
        &mut self,
        index: usize,
        modifiers: Modifiers,
        cx: &mut Context<Self>,
    ) {
        if !self.picks_turns(modifiers, cx) {
            return;
        }
        let turns = &self.transcript.turns;
        let Some(key) = turns.get(index).and_then(turn_key) else {
            return;
        };
        self.words.clear();
        let from = self
            .chosen
            .last
            .as_ref()
            .filter(|_| modifiers.shift)
            .and_then(|last| {
                turns
                    .iter()
                    .position(|turn| turn_key(turn).as_ref() == Some(last))
            });
        if let Some(from) = from {
            let range = from.min(index)..=from.max(index);
            self.chosen
                .keys
                .extend(turns[range].iter().filter_map(turn_key));
        } else if !self.chosen.keys.remove(&key) {
            self.chosen.keys.insert(key.clone());
        }
        self.chosen.last = Some(key);
        cx.notify();
    }

    /// Lets go of the turns that are no longer in the transcript.
    /// What can be done with the chosen turns shows over the bottom.
    pub fn chooses(&self) -> bool {
        !self.chosen.keys.is_empty()
    }

    pub(super) fn follow_chosen(&mut self) {
        let left: HashSet<String> = self.transcript.turns.iter().filter_map(turn_key).collect();
        self.chosen.keys.retain(|key| left.contains(key));
    }

    fn chosen_parts(&self) -> Vec<Part> {
        let turns = self.transcript.turns.iter();
        turns
            .filter(|turn| self.chosen.has(turn))
            .filter_map(|turn| turn.part.clone())
            .collect()
    }

    fn name_chosen(&self, position: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let (view, parts) = (cx.weak_entity(), self.chosen_parts());
        let picker = cx.new(|cx| {
            SpeakerPicker::new(
                &self.note,
                false,
                move |who, _, reach, _, cx| {
                    let _ = view.update(cx, |view, cx| {
                        view.name(parts.clone(), who, reach, cx);
                        view.chosen.clear();
                    });
                },
                cx,
            )
        });
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_at(position, picker, window, cx);
        });
    }

    fn join_chosen(&mut self, cx: &mut Context<Self>) {
        let Some((parts, to)) = joined(&self.transcript.turns, &self.chosen) else {
            return;
        };
        let work = cx
            .global::<Store>()
            .spawn(move |db| async move { store::join_voices(&db, &parts, &to.key).await });
        self.watch(work, cx);
        self.chosen.clear();
        cx.notify();
    }

    fn delete_chosen(&mut self, cx: &mut Context<Self>) {
        let parts = self.chosen_parts();
        let work = cx
            .global::<Store>()
            .spawn(move |db| async move { store::rewrite_words(&db, &parts, "").await });
        self.watch(work, cx);
        self.chosen.clear();
        cx.notify();
    }

    pub(super) fn render_chosen(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let count = self.chosen.keys.len();
        if count == 0 {
            return None;
        }
        let colors = theme(window);
        let joins = joined(&self.transcript.turns, &self.chosen).is_some();
        let action = |id: &'static str, label: SharedString, sign, color| {
            use crate::ui::a11y::Accessible;
            div()
                .id(id)
                .debug_selector(|| id.into())
                .a11y_button(label.clone())
                .h_7()
                .px_2()
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(radius::MD)
                .font_weight(MEDIUM)
                .text_color(color)
                .cursor_pointer()
                .hover(|view| view.bg(colors.overlay_hover))
                .child(icon(sign, px(14.), color))
                .child(label)
        };
        Some(
            div()
                .absolute()
                .bottom_4()
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(
                    floating(window)
                        .occlude()
                        .debug_selector(|| "chosen-turns".into())
                        .bg(colors.layer_1)
                        .rounded(radius::LG)
                        .p_1()
                        .pl_3()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_size(TEXT_XS)
                        .child(div().text_color(colors.text_muted).child(crate::i18n::fill(
                            tr("{entryCount} selected"),
                            "entryCount",
                            &count.to_string(),
                        )))
                        .child(
                            primary_button("chosen-speaker", tr("Change speaker"), window)
                                .text_size(TEXT_XS)
                                .on_click(cx.listener(
                                    |this, event: &gpui::ClickEvent, window, cx| {
                                        this.name_chosen(event.position(), window, cx);
                                    },
                                )),
                        )
                        .child(
                            action(
                                "chosen-merge",
                                tr("Merge"),
                                "GitMergeIcon",
                                colors.text_base,
                            )
                            .when(!joins, |view| view.opacity(0.5).cursor_default())
                            .on_click(cx.listener(|this, _, _, cx| this.join_chosen(cx))),
                        )
                        .when(self.editing, |view| {
                            view.child(
                                action("chosen-delete", tr("Delete"), "TrashIcon", colors.danger)
                                    .on_click(cx.listener(|this, _, _, cx| this.delete_chosen(cx))),
                            )
                        })
                        .child(
                            icon_button(
                                "chosen-clear",
                                tr("Clear selection"),
                                "Cancel01Icon",
                                window,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.chosen.clear();
                                cx.notify();
                            })),
                        ),
                ),
        )
    }
}
