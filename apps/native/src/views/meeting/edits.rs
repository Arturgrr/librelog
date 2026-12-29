use std::rc::Rc;

use gpui::{
    Context, Entity, Focusable as _, KeyDownEvent, MouseButton, Pixels, Point, Subscription, Task,
    Window, div, prelude::*, px,
};
use tokio::task::JoinHandle;

use super::MeetingView;
use crate::{
    i18n::tr,
    recorder::recorder,
    store::{self, Part, Store, Turn},
    transcriber::transcriber,
    ui::{components::TEXT, input::TextInput},
    views::{overlays::succeeded, speaker_picker::SpeakerPicker},
};

/// The text of a turn while it is corrected.
pub(super) struct Edit {
    part: Part,
    input: Entity<TextInput>,
    /// What is stored.
    base: String,
    _blur: Subscription,
}

fn tidy(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What tells a turn from the others while the transcript changes.
pub(super) fn turn_key(turn: &Turn) -> Option<String> {
    part_key(turn.part.as_ref()?)
}

fn part_key(part: &Part) -> Option<String> {
    Some(format!("{}:{}", part.transcript, part.words.first()?))
}

impl MeetingView {
    pub fn can_edit(&self, cx: &gpui::App) -> bool {
        !recorder(cx).read(cx).hears(&self.note)
            && transcriber(cx).read(cx).progress(&self.note).is_none()
            && self.transcript.turns.iter().any(|turn| turn.part.is_some())
    }

    pub fn editing(&self) -> bool {
        self.editing
    }

    pub fn toggle_editing(&mut self, cx: &mut Context<Self>) {
        if self.editing {
            self.store_edits(cx).detach();
        } else if !self.can_edit(cx) {
            return;
        }
        self.editing = !self.editing;
        self.words.clear();
        self.turns.remeasure();
        cx.notify();
    }

    fn edit_input(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<TextInput>> {
        let turn = self.transcript.turns.get(index)?;
        let key = turn_key(turn)?;
        if let Some(edit) = self.edits.get(&key) {
            return Some(edit.input.clone());
        }
        let (part, text) = (turn.part.clone()?, turn.whole.clone());
        let base = text.clone();
        let input = cx.new(|cx| {
            let mut input = TextInput::new("", cx)
                .inline()
                .multiline()
                .text_size(TEXT)
                .label(tr("Transcript"));
            input.set_text(text, cx);
            input
        });
        let blur = {
            let key = key.clone();
            cx.on_blur(&input.focus_handle(cx), window, move |this, _, cx| {
                if !this.splitting {
                    this.store_edit(&key, cx)
                        .unwrap_or(Task::ready(true))
                        .detach();
                }
            })
        };
        let edit = Edit {
            part,
            base,
            _blur: blur,
            input: input.clone(),
        };
        self.edits.insert(key, edit);
        Some(input)
    }

    /// The transcript came again from the store.
    pub(super) fn follow_edits(&mut self, cx: &mut Context<Self>) {
        let turns: std::collections::HashMap<String, &Turn> = self
            .transcript
            .turns
            .iter()
            .filter_map(|turn| Some((turn_key(turn)?, turn)))
            .collect();
        self.edits.retain(|key, edit| {
            let text = edit.input.read(cx).buffer.text.clone();
            let changed = tidy(&text) != edit.base;
            let Some(turn) = turns.get(key) else {
                return changed;
            };
            if !changed && turn.whole != text {
                edit.input
                    .update(cx, |input, cx| input.set_text(turn.whole.clone(), cx));
            }
            if !changed {
                edit.base = turn.whole.clone();
            }
            if let Some(part) = &turn.part {
                edit.part = part.clone();
            }
            true
        });
    }

    fn start_edit(
        &mut self,
        key: &str,
        cx: &mut Context<Self>,
    ) -> Option<(String, JoinHandle<anyhow::Result<()>>)> {
        let edit = self.edits.get_mut(key)?;
        let text = tidy(&edit.input.read(cx).buffer.text);
        if text == edit.base {
            return None;
        }
        let before = std::mem::replace(&mut edit.base, text.clone());
        let part = edit.part.clone();
        let work = cx
            .global::<Store>()
            .spawn(move |db| async move { store::rewrite_words(&db, &[part], &text).await });
        Some((before, work))
    }

    /// Writes what was corrected in a turn. It is still there, to be written
    /// again, when that fails.
    fn store_edit(&mut self, key: &str, cx: &mut Context<Self>) -> Option<Task<bool>> {
        let (before, work) = self.start_edit(key, cx)?;
        let key = key.to_owned();
        Some(cx.spawn(async move |this, cx| {
            let stored = succeeded(work).await;
            if !stored {
                let _ = this.update(cx, |this, cx| {
                    if let Some(edit) = this.edits.get_mut(&key) {
                        edit.base = before;
                    }
                    this.overlays.update(cx, |overlays, cx| {
                        overlays.say_failed(tr("Something went wrong"), cx);
                    });
                });
            }
            stored
        }))
    }

    fn edited(&self) -> Vec<String> {
        self.edits.keys().cloned().collect()
    }

    pub fn unsaved(&self, cx: &gpui::App) -> bool {
        self.edits
            .values()
            .any(|edit| tidy(&edit.input.read(cx).buffer.text) != edit.base)
    }

    /// Writes everything that was corrected, and says whether that went well.
    pub fn store_edits(&mut self, cx: &mut Context<Self>) -> Task<bool> {
        let work: Vec<_> = self
            .edited()
            .iter()
            .filter_map(|key| self.store_edit(key, cx))
            .collect();
        cx.spawn(async move |_, _| {
            let mut stored = true;
            for work in work {
                stored &= work.await;
            }
            stored
        })
    }

    pub fn last_writes(&mut self, cx: &mut Context<Self>) -> Vec<JoinHandle<bool>> {
        let work: Vec<_> = self
            .edited()
            .iter()
            .filter_map(|key| self.start_edit(key, cx))
            .collect();
        work.into_iter()
            .map(|(_, work)| {
                cx.global::<Store>()
                    .spawn(|_| async move { succeeded(work).await })
            })
            .collect()
    }

    /// Starts to correct the text, with the caret at a word.
    pub(super) fn edit_at(
        &mut self,
        (turn, word): (usize, usize),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.editing {
            self.toggle_editing(cx);
        }
        let at = self
            .transcript
            .turns
            .get(turn)
            .and_then(|turn| turn.whole_start(word));
        let Some((input, at)) = self.edit_input(turn, window, cx).zip(at) else {
            return;
        };
        input.update(cx, |input, cx| input.set_caret(at, cx));
        window.focus(&input.focus_handle(cx), cx);
    }

    pub(super) fn ask_who_speaks_from(
        &mut self,
        (turn, word): (usize, usize),
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(turn) = self.transcript.turns.get(turn) else {
            return;
        };
        if let Some((part, at)) = turn.part.clone().zip(turn.whole_start(word)) {
            let text = turn.whole.clone();
            self.ask_split(part, text, at, position, window, cx);
        }
    }

    /// Asks who says what comes after `at`, and gives it to them.
    fn ask_split(
        &mut self,
        part: Part,
        text: String,
        at: usize,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.splitting = true;
        let (note, view) = (self.note.clone(), cx.weak_entity());
        let key = part_key(&part).unwrap_or_default();
        let picked = Rc::new((part, text));
        let picker = cx.new(|cx| {
            SpeakerPicker::new(
                &self.note,
                false,
                move |who, _, _, _, cx| {
                    let (note, picked) = (note.clone(), picked.clone());
                    let (part, text) = (*picked).clone();
                    let work = cx.global::<Store>().spawn(move |db| async move {
                        let human = store::speaker_contact(&db, &note, who).await?;
                        store::split_turn(&db, &part, &text, at, &human).await
                    });
                    let _ = view.update(cx, |view, cx| {
                        view.edits.remove(&key);
                        view.watch(work, cx);
                    });
                },
                cx,
            )
        });
        cx.observe_release(&picker, |this, _, _| this.splitting = false)
            .detach();
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_at(position, picker, window, cx);
        });
    }

    fn edit_key(
        &mut self,
        index: usize,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (key, modifiers) = (&event.keystroke.key, event.keystroke.modifiers);
        if key == "escape" || key == "enter" && modifiers.secondary(cx) {
            window.focus(&self.focus, cx);
            cx.stop_propagation();
            return;
        }
        if key != "enter" || modifiers.modified() {
            return;
        }
        cx.stop_propagation();
        let Some(input) = self.edit_input(index, window, cx) else {
            return;
        };
        let (text, at) = {
            let buffer = &input.read(cx).buffer;
            (buffer.text.clone(), buffer.cursor)
        };
        let part = self.transcript.turns[index].part.clone();
        if let Some(part) = part.filter(|_| !text[at..].trim().is_empty()) {
            let position = window.mouse_position();
            self.ask_split(part, text, at, position, window, cx);
        }
    }

    pub(super) fn render_edit(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let input = self.edit_input(index, window, cx)?;
        Some(
            div()
                .debug_selector(|| format!("edit-{index}"))
                .capture_key_down(cx.listener(move |this, event, window, cx| {
                    this.edit_key(index, event, window, cx);
                }))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .min_h(px(22.))
                .child(input)
                .into_any_element(),
        )
    }
}
