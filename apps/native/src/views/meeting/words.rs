use std::{cell::RefCell, collections::HashMap, rc::Rc};

use gpui::{
    Bounds, ClipboardItem, Context, KeyDownEvent, Modifiers, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, StyledText, TextLayout, Window, canvas, div, prelude::*, px,
};

use super::MeetingView;
use crate::{
    i18n::tr,
    store::{Mark, Part, Transcript},
    ui::theme::{Theme, theme},
    views::menu::MenuItem,
};

/// A word that is shown: the turn it is in, and which of its words it is.
type Place = (usize, usize);

type Shown = HashMap<usize, (Bounds<Pixels>, TextLayout)>;

/// Where the text of the turns on screen is.
#[derive(Clone, Default)]
pub(super) struct Layouts(Rc<RefCell<Shown>>);

impl Layouts {
    pub fn clear(&self) {
        self.0.borrow_mut().clear();
    }

    /// The text of a turn, whose place is known from then on.
    fn track(&self, turn: usize, text: StyledText) -> gpui::Div {
        let (layouts, layout) = (self.0.clone(), text.layout().clone());
        div().relative().child(text).child(
            canvas(
                move |bounds, _, _| {
                    layouts.borrow_mut().insert(turn, (bounds, layout));
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        )
    }

    /// The turn and the place of its text that are nearest to one of the window.
    fn nearest(&self, position: Point<Pixels>) -> Option<(usize, usize)> {
        let layouts = self.0.borrow();
        let away = |bounds: &Bounds<Pixels>| {
            (bounds.top() - position.y)
                .max(position.y - bounds.bottom())
                .max(px(0.))
        };
        let (turn, (_, layout)) = layouts.iter().min_by(|(_, (one, _)), (_, (other, _))| {
            f32::from(away(one)).total_cmp(&f32::from(away(other)))
        })?;
        let at = layout.index_for_position(position).unwrap_or_else(|at| at);
        Some((*turn, at))
    }

    fn covers(&self, turn: usize, position: Point<Pixels>) -> bool {
        let layouts = self.0.borrow();
        layouts
            .get(&turn)
            .is_some_and(|(_, layout)| layout.index_for_position(position).is_ok())
    }
}

/// The words that the person chose with the pointer.
#[derive(Default)]
pub(super) struct Words {
    /// The one that was pressed, and the one the pointer is over.
    ends: Option<(Place, Place)>,
    pressed: Option<Point<Pixels>>,
}

/// What a choice of words means to the rest of the app.
pub(super) struct Passage {
    pub parts: Vec<Part>,
    pub text: String,
    pub start: i64,
    pub end: i64,
    pub first: Place,
}

impl Words {
    pub fn clear(&mut self) -> bool {
        self.pressed = None;
        self.ends.take().is_some()
    }

    fn ordered(&self) -> Option<(Place, Place)> {
        let (from, to) = self.ends?;
        Some(if from <= to { (from, to) } else { (to, from) })
    }

    /// The words of a turn that are chosen, as a part of its text.
    fn in_turn(&self, turn: usize, transcript: &Transcript) -> Option<std::ops::Range<usize>> {
        let (from, to) = self.ordered()?;
        if !(from.0..=to.0).contains(&turn) {
            return None;
        }
        let words = &transcript.turns.get(turn)?.words;
        let first = if turn == from.0 { from.1 } else { 0 };
        let last = if turn == to.0 {
            to.1
        } else {
            words.len().checked_sub(1)?
        };
        Some(words.get(first)?.range.start..words.get(last)?.range.end)
    }

    pub fn passage(&self, transcript: &Transcript) -> Option<Passage> {
        let (from, to) = self.ordered()?;
        let mut passage = Passage {
            parts: Vec::new(),
            text: String::new(),
            start: transcript.turns.get(from.0)?.words.get(from.1)?.start,
            end: transcript.turns.get(to.0)?.words.get(to.1)?.end,
            first: from,
        };
        for index in from.0..=to.0 {
            let turn = transcript.turns.get(index)?;
            let Some(range) = self.in_turn(index, transcript) else {
                continue;
            };
            let first = if index == from.0 { from.1 } else { 0 };
            let last = if index == to.0 {
                to.1
            } else {
                turn.words.len() - 1
            };
            passage.parts.extend(turn.part_of(first..=last));
            if !passage.text.is_empty() {
                passage.text.push(' ');
            }
            passage.text.push_str(&turn.text[range]);
        }
        Some(passage)
    }
}

impl MeetingView {
    fn word_at(&self, position: Point<Pixels>) -> Option<Place> {
        let (turn, at) = self.layouts.nearest(position)?;
        let words = &self.transcript.turns.get(turn)?.words;
        let word = words
            .iter()
            .position(|word| at < word.range.end)
            .unwrap_or(words.len().checked_sub(1)?);
        Some((turn, word))
    }

    fn press(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.picks_turns(event.modifiers, cx) {
            return;
        }
        window.focus(&self.focus, cx);
        self.words.ends = None;
        self.words.pressed = Some(event.position);
        cx.notify();
    }

    pub(super) fn drag(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(from) = self.words.pressed else {
            return;
        };
        if event.pressed_button != Some(gpui::MouseButton::Left) {
            self.words.pressed = None;
            return;
        }
        let far = (event.position - from).magnitude() > 4.;
        if !far && self.words.ends.is_none() {
            return;
        }
        let ends = self.word_at(from).zip(self.word_at(event.position));
        if ends != self.words.ends {
            self.words.ends = ends;
            cx.notify();
        }
    }

    pub(super) fn release(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(from) = self.words.pressed.take() else {
            return;
        };
        if self.words.ends.is_some() {
            self.open_words_menu(event.position, window, cx);
            return;
        }
        let Some((turn, word)) = self.word_at(from) else {
            return;
        };
        let word = &self.transcript.turns[turn].words[word];
        if self.player.is_some() && word.timed && self.layouts.covers(turn, from) {
            self.play_from(word.start, cx);
        }
    }

    /// The menu of what is chosen, or of the turn when nothing is.
    pub(super) fn open_menu_at(
        &mut self,
        index: usize,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.picks_turns(Modifiers::default(), cx) {
            return;
        }
        let over = self.word_at(position);
        let inside = self
            .words
            .ordered()
            .zip(over)
            .is_some_and(|((from, to), over)| (from..=to).contains(&over));
        if !inside {
            let words = self
                .transcript
                .turns
                .get(index)
                .map(|turn| turn.words.len());
            self.words.ends = words
                .and_then(|count| count.checked_sub(1))
                .map(|last| ((index, 0), (index, last)));
        }
        if self.words.ends.is_some() {
            self.open_words_menu(position, window, cx);
        } else {
            self.open_turn_menu(index, position, window, cx);
        }
        cx.notify();
    }

    fn open_words_menu(
        &self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(passage) = self.words.passage(&self.transcript) else {
            return;
        };
        let item = |icon, label, run: fn(&mut Self, Passage, Point<Pixels>, &mut Window, &mut Context<Self>)| {
            let view = cx.weak_entity();
            MenuItem::new(icon, label, move |window, cx| {
                let _ = view.update(cx, |view, cx| {
                    if let Some(passage) = view.words.passage(&view.transcript) {
                        run(view, passage, position, window, cx);
                    }
                    cx.notify();
                });
            })
        };
        let mut items = Vec::new();
        if self.can_edit(cx) && !passage.parts.is_empty() {
            items.push(item(
                "PencilIcon",
                tr("Edit"),
                |view, passage, _, window, cx| {
                    view.words.clear();
                    view.edit_at(passage.first, window, cx);
                },
            ));
            items.push(item(
                "UserSwitchIcon",
                tr("Change speaker from here"),
                |view, passage, position, window, cx| {
                    view.words.clear();
                    view.ask_who_speaks_from(passage.first, position, window, cx);
                },
            ));
        }
        if self.player.is_some() {
            items.push(item(
                "PlayIcon",
                tr("Play from here"),
                |view, passage, _, _, cx| {
                    view.words.clear();
                    view.play_from(passage.start, cx);
                },
            ));
        }
        items.push(item(
            "HighlighterIcon",
            tr("Highlight"),
            |view, passage, _, window, cx| {
                view.words.clear();
                view.ask_mark(
                    Mark {
                        id: String::new(),
                        start: passage.start,
                        end: passage.end,
                        text: passage.text,
                        comment: String::new(),
                    },
                    window,
                    cx,
                );
            },
        ));
        items.push(item("CopyIcon", tr("Copy"), |view, passage, _, _, cx| {
            view.words.clear();
            cx.write_to_clipboard(ClipboardItem::new_string(passage.text));
        }));
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_menu(items, position, window, cx);
        });
    }

    /// Copies or lets go of the words. Says whether the key was for that.
    pub(super) fn words_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let keystroke = &event.keystroke;
        if keystroke.key == "escape" {
            let cleared = self.words.clear() | self.chosen.clear();
            if cleared {
                cx.notify();
            }
            return cleared;
        }
        if keystroke.key == "c"
            && keystroke.modifiers.secondary(cx)
            && let Some(passage) = self.words.passage(&self.transcript)
        {
            cx.write_to_clipboard(ClipboardItem::new_string(passage.text));
            return true;
        }
        false
    }

    pub(super) fn render_words(
        &self,
        index: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = theme(window);
        let text = StyledText::new(self.transcript.turns[index].text.clone())
            .with_highlights(self.looks_of(index, colors, cx));
        let presses = !self.transcript.turns[index].words.is_empty();
        self.layouts
            .track(index, text)
            .id(("said", index))
            .debug_selector(|| format!("said-{index}"))
            .cursor(if self.player.is_some() && presses {
                gpui::CursorStyle::PointingHand
            } else {
                gpui::CursorStyle::IBeam
            })
            .when(presses, |view| {
                view.on_mouse_down(gpui::MouseButton::Left, cx.listener(Self::press))
            })
    }

    /// What is painted on the words: the sentence that plays, the marks, the
    /// doubts of the model, what was looked for and what is chosen.
    fn looks_of(
        &self,
        index: usize,
        colors: Theme,
        cx: &gpui::App,
    ) -> Vec<(std::ops::Range<usize>, gpui::HighlightStyle)> {
        let turn = &self.transcript.turns[index];
        let fill = |color| gpui::HighlightStyle {
            background_color: Some(color),
            ..Default::default()
        };
        let mut looks = Vec::new();
        looks.extend(
            self.playing_at(cx)
                .and_then(|now| turn.sentence_at(now))
                .map(|sentence| (sentence.range.clone(), fill(colors.layer_2))),
        );
        for word in &turn.words {
            let marked = |mark: &Mark| (mark.start..=mark.end).contains(&word.start);
            if self.transcript.marks.iter().any(marked) {
                looks = over(
                    looks,
                    (word.range.clone(), fill(colors.primary.opacity(0.15))),
                );
            }
            if let Some(doubt) = word.doubt {
                let line = gpui::HighlightStyle {
                    underline: Some(gpui::UnderlineStyle {
                        thickness: px(2.),
                        color: Some(doubt_color(doubt)),
                        wavy: false,
                    }),
                    ..Default::default()
                };
                looks = over(looks, (word.range.clone(), line));
            }
        }
        for (at, (turn, range)) in self.hits.iter().enumerate() {
            if *turn == index {
                let color = if at == self.hit {
                    colors.search_match_active
                } else {
                    colors.search_match
                };
                looks = over(looks, (range.clone(), fill(color)));
            }
        }
        if let Some(range) = self.words.in_turn(index, &self.transcript) {
            looks = over(looks, (range, fill(colors.selection)));
        }
        looks
    }
}

/// Paints one more part over what is there.
fn over(
    looks: Vec<(std::ops::Range<usize>, gpui::HighlightStyle)>,
    look: (std::ops::Range<usize>, gpui::HighlightStyle),
) -> Vec<(std::ops::Range<usize>, gpui::HighlightStyle)> {
    gpui::combine_highlights(looks, [look]).collect()
}

fn doubt_color(doubt: crate::store::Doubt) -> gpui::Hsla {
    match doubt {
        crate::store::Doubt::Much => gpui::rgba(0xfb2c3699).into(),
        crate::store::Doubt::Some => gpui::rgba(0xfe9a0080).into(),
    }
}
