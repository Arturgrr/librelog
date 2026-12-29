use std::collections::{HashMap, VecDeque};

use gpui::{
    Context, Div, Entity, Focusable as _, KeyDownEvent, SharedString, Subscription, Window, div,
    prelude::*, px,
};

use super::{ChatView, Mode};
use crate::{
    assistant::{SavedPrompt, Status, To, assistant, expand, prompt_name},
    i18n::{fill, tr},
    preferences::preferences,
    store::folders,
    ui::{
        a11y::Accessible,
        components::{
            TEXT, TEXT_SMALL, floating, icon, icon_button, primary_icon_button, raise,
            title_or_untitled,
        },
        input::{InputEvent, TextInput},
        theme::{radius, theme},
    },
    views::folders::NoteDrag,
};

const MOST_SENT: usize = 50;
const MOST_DRAFTS: usize = 50;
const MOST_OFFERS: usize = 8;

#[derive(Clone, Debug, Default, PartialEq)]
struct Draft {
    text: String,
    /// What the names after an @ stand for.
    named: Vec<(String, To)>,
}

/// Where the question is written, with what was asked before.
pub(super) struct Composer {
    pub(super) input: Entity<TextInput>,
    named: Vec<(String, To)>,
    /// The conversation that the text is for.
    talk: String,
    drafts: HashMap<String, Draft>,
    sent: VecDeque<Draft>,
    /// Which of the sent ones is shown, from the last.
    recalled: Option<usize>,
    before: Draft,
    offered: usize,
    /// The list was closed for this text.
    refused: Option<String>,
    _typed: Subscription,
}

/// What the list over the question offers for what is being typed.
#[derive(Clone, Debug, PartialEq)]
struct Offer {
    label: String,
    icon: &'static str,
    to: Option<To>,
}

/// The name being typed after an `@` or a `[[`, and where it starts.
fn mention_at(text: &str, cursor: usize) -> Option<(usize, &str)> {
    let typed = text.get(..cursor)?;
    let line = typed.rfind('\n').map_or(0, |at| at + 1);
    let brackets = typed[line..].rfind("[[").map(|at| (line + at, 2));
    let at = typed[line..]
        .rfind('@')
        .map(|at| (line + at, 1))
        .filter(|(at, _)| {
            typed[..*at]
                .chars()
                .next_back()
                .is_none_or(char::is_whitespace)
        });
    let (start, len) = brackets.max(at)?;
    let name = &typed[start + len..];
    let is_name = !name.starts_with(' ') && !name.contains("]]") && name.chars().count() <= 60;
    is_name.then_some((start, name))
}

/// The start of the name of a saved prompt, when that is all there is.
fn prompt_at(text: &str, cursor: usize) -> Option<&str> {
    let typed = text.get(..cursor)?.strip_prefix('/')?;
    (!typed.contains(char::is_whitespace)).then_some(typed)
}

impl Composer {
    pub fn new(window: &mut Window, cx: &mut Context<ChatView>) -> Self {
        let input = cx.new(|cx| {
            TextInput::new(tr("Ask anything"), cx)
                .multiline()
                .rows(1, Some(7))
                .inline()
                .text_size(px(14.))
                .label(tr("Ask Librelog anything"))
        });
        let typed = cx.subscribe_in(&input, window, |this: &mut ChatView, _, event, _, cx| {
            if matches!(event, InputEvent::Changed) {
                this.composer.recalled = None;
                this.composer.offered = 0;
                cx.notify();
            }
        });
        Self {
            input,
            named: Vec::new(),
            talk: assistant(cx)
                .read(cx)
                .talk(crate::assistant::Topic::General)
                .id
                .clone(),
            drafts: HashMap::new(),
            sent: VecDeque::new(),
            recalled: None,
            before: Draft::default(),
            offered: 0,
            refused: None,
            _typed: typed,
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<ChatView>) {
        self.input
            .update(cx, |input, cx| input.focus_at_end(window, cx));
    }

    pub fn is_focused(&self, window: &Window, cx: &gpui::App) -> bool {
        self.input.focus_handle(cx).is_focused(window)
    }

    fn text(&self, cx: &gpui::App) -> String {
        self.input.read(cx).buffer.text.clone()
    }

    pub fn has_draft(&self, cx: &gpui::App) -> bool {
        !self.input.read(cx).buffer.text.trim().is_empty()
    }

    fn draft(&self, cx: &gpui::App) -> Draft {
        Draft {
            text: self.text(cx),
            named: self.named.clone(),
        }
    }

    fn put(&mut self, draft: Draft, cx: &mut Context<ChatView>) {
        self.named = draft.named;
        self.input
            .update(cx, |input, cx| input.set_text(draft.text, cx));
        cx.notify();
    }

    /// Goes back through what was asked, or forward to what was being typed.
    fn recall(&mut self, back: bool, cx: &mut Context<ChatView>) -> bool {
        let next = match (self.recalled, back) {
            (None, true) if self.sent.is_empty() => return false,
            (None, true) => {
                self.before = self.draft(cx);
                Some(0)
            }
            (Some(at), true) => Some((at + 1).min(self.sent.len() - 1)),
            (None, false) => return false,
            (Some(at), false) => at.checked_sub(1),
        };
        let draft = match next {
            Some(at) => self.sent[at].clone(),
            None => std::mem::take(&mut self.before),
        };
        self.put(draft, cx);
        self.recalled = next;
        true
    }

    /// The names in the text, with what they stand for.
    pub(super) fn mentions(&self, text: &str) -> Vec<To> {
        self.named
            .iter()
            .filter(|(label, _)| text.contains(&format!("@{label}")))
            .map(|(_, to)| to.clone())
            .collect()
    }
}

impl ChatView {
    /// Keeps what was typed for each conversation while others are open.
    pub(super) fn follow_draft(&mut self, cx: &mut Context<Self>) {
        let talk = assistant(cx).read(cx).talk(self.topic()).id.clone();
        if talk == self.composer.talk {
            return;
        }
        let draft = self.composer.draft(cx);
        let left = std::mem::replace(&mut self.composer.talk, talk.clone());
        if draft.text.trim().is_empty() {
            self.composer.drafts.remove(&left);
        } else if self.composer.drafts.len() < MOST_DRAFTS {
            self.composer.drafts.insert(left, draft);
        }
        let draft = self.composer.drafts.remove(&talk).unwrap_or_default();
        self.composer.recalled = None;
        self.composer.put(draft, cx);
    }

    /// Names a note in the question, as when it is dropped on the chat.
    pub(super) fn name_note(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let contents = self.library.read(cx).contents();
        let Some(note) = contents
            .notes
            .iter()
            .find(|note| note.id == id && !note.locked)
        else {
            return;
        };
        let label = title_or_untitled(&note.title).to_string();
        let mut text = self.composer.text(cx);
        if !text.is_empty() && !text.ends_with(char::is_whitespace) {
            text.push(' ');
        }
        text.push_str(&format!("@{label} "));
        let session_id = id.to_owned();
        let mut named = self.composer.named.clone();
        named.push((label, To::Session { session_id }));
        self.composer.put(Draft { text, named }, cx);
        self.composer.focus(window, cx);
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let draft = self.composer.draft(cx);
        let prompts = SavedPrompt::all(&preferences(cx).read(cx).settings());
        let text = expand(draft.text.trim(), &prompts);
        if text.trim().is_empty() {
            return;
        }
        let named = self.composer.mentions(&draft.text);
        self.composer.recalled = None;
        self.composer.put(Draft::default(), cx);
        if self.composer.sent.front() != Some(&draft) {
            self.composer.sent.push_front(draft);
            self.composer.sent.truncate(MOST_SENT);
        }
        self.send(text, named, cx);
    }

    fn offers(&self, cx: &gpui::App) -> Vec<Offer> {
        let input = self.composer.input.read(cx);
        let buffer = &input.buffer;
        if !buffer.selection().is_empty() || self.composer.refused.as_ref() == Some(&buffer.text) {
            return Vec::new();
        }
        if let Some(typed) = prompt_at(&buffer.text, buffer.cursor) {
            let typed = typed.to_lowercase();
            return SavedPrompt::all(&preferences(cx).read(cx).settings())
                .iter()
                .map(|prompt| prompt_name(&prompt.name))
                .filter(|name| name.starts_with(&typed) && *name != typed)
                .take(MOST_OFFERS)
                .map(|label| Offer {
                    label,
                    icon: "TextIcon",
                    to: None,
                })
                .collect();
        }
        let Some((_, name)) = mention_at(&buffer.text, buffer.cursor) else {
            return Vec::new();
        };
        let wanted = name.trim().to_lowercase();
        let has = |text: &str| !text.trim().is_empty() && text.to_lowercase().contains(&wanted);
        let contents = self.library.read(cx).contents();
        let mut offers = Vec::new();
        let is_done = |offers: &[Offer]| offers.len() >= MOST_OFFERS;
        let notes = contents.notes.iter().filter(|note| !note.locked);
        for note in notes.filter(|note| has(&note.title)) {
            if offers.len() >= MOST_OFFERS / 2 {
                break;
            }
            offers.push(Offer {
                label: note.title.trim().to_owned(),
                icon: "NoteIcon",
                to: Some(To::Session {
                    session_id: note.id.clone(),
                }),
            });
        }
        for path in contents.folders.iter().filter(|path| has(path)) {
            if is_done(&offers) {
                break;
            }
            offers.push(Offer {
                label: folders::name(path).to_owned(),
                icon: "Folder01Icon",
                to: Some(To::Folder {
                    folder_id: path.clone(),
                }),
            });
        }
        let known = self.contacts.read(cx).value();
        for person in known.people.iter().filter(|person| has(person.label())) {
            if is_done(&offers) {
                break;
            }
            offers.push(Offer {
                label: person.label().to_owned(),
                icon: "UserIcon",
                to: Some(To::Human {
                    human_id: person.id.clone(),
                }),
            });
        }
        for organization in known.organizations.iter().filter(|it| has(&it.name)) {
            if is_done(&offers) {
                break;
            }
            offers.push(Offer {
                label: organization.name.trim().to_owned(),
                icon: "Building03Icon",
                to: Some(To::Organization {
                    organization_id: organization.id.clone(),
                }),
            });
        }
        offers
    }

    fn take_offer(&mut self, offer: Offer, window: &mut Window, cx: &mut Context<Self>) {
        let (text, cursor) = {
            let buffer = &self.composer.input.read(cx).buffer;
            (buffer.text.clone(), buffer.cursor)
        };
        let after = text[cursor..].trim_start();
        let (before, name) = match (&offer.to, mention_at(&text, cursor)) {
            (Some(_), Some((start, _))) => (&text[..start], format!("@{} ", offer.label)),
            _ => ("", format!("/{} ", offer.label)),
        };
        let cursor = before.len() + name.len();
        let text = format!("{before}{name}{after}");
        if let Some(to) = offer.to {
            self.composer.named.push((offer.label, to));
        }
        self.composer.input.update(cx, |input, cx| {
            input.set_text(text, cx);
            input.focus_at_end(window, cx);
            input.buffer.move_to(cursor, false);
        });
        self.composer.offered = 0;
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (composing, at_start, at_end) = {
            let buffer = &self.composer.input.read(cx).buffer;
            (
                buffer.marked.is_some(),
                buffer.selection() == (0..0),
                buffer.selection() == (buffer.text.len()..buffer.text.len()),
            )
        };
        let modifiers = event.keystroke.modifiers;
        if composing || modifiers.modified() {
            return;
        }
        let offers = self.offers(cx);
        let at = self.composer.offered.min(offers.len().saturating_sub(1));
        let recalls = self.composer.recalled.is_some();
        match event.keystroke.key.as_str() {
            "down" if !offers.is_empty() => self.composer.offered = (at + 1) % offers.len(),
            "up" if !offers.is_empty() => {
                self.composer.offered = (at + offers.len() - 1) % offers.len();
            }
            "enter" | "tab" if !offers.is_empty() => {
                self.take_offer(offers[at].clone(), window, cx);
            }
            "escape" if !offers.is_empty() => {
                self.composer.refused = Some(self.composer.text(cx));
            }
            "enter" => self.submit(cx),
            "up" if at_start || recalls => {
                if !self.composer.recall(true, cx) {
                    return;
                }
            }
            "down" if recalls && at_end => {
                self.composer.recall(false, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn render_offers(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let offers = self.offers(cx);
        if offers.is_empty() || !self.composer.input.focus_handle(cx).is_focused(window) {
            return None;
        }
        let colors = theme(window);
        let chosen = self.composer.offered.min(offers.len() - 1);
        let rows = offers.into_iter().enumerate().map(|(at, offer)| {
            let label = SharedString::from(match offer.to {
                Some(_) => offer.label.clone(),
                None => format!("/{}", offer.label),
            });
            div()
                .id(("chat-offer", at))
                .debug_selector(move || format!("chat-offer-{at}"))
                .a11y_option(label.clone(), at == chosen)
                .h_7()
                .px_2()
                .flex()
                .items_center()
                .gap_2()
                .rounded(radius::SM)
                .cursor_pointer()
                .when(at == chosen, |view| view.bg(colors.overlay_hover))
                .child(icon(offer.icon, px(14.), colors.icon_muted))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.take_offer(offer.clone(), window, cx);
                }))
                .child(div().min_w_0().truncate().child(label))
        });
        Some(
            floating(window)
                .mx_1()
                .mb_1()
                .p_1()
                .max_w(px(320.))
                .text_size(TEXT)
                .children(rows),
        )
    }

    pub(super) fn render_composer(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let colors = theme(window);
        let panel = self.mode() == Mode::Panel;
        let topic = self.topic();
        let status = assistant(cx).read(cx).talk(topic).status;
        let busy = matches!(status, Status::Submitted | Status::Streaming);
        let has_text = self.composer.has_draft(cx);
        let position = self.composer.recalled.map(|at| {
            let text = fill(tr("History {0}/{1}"), "0", &(at + 1).to_string());
            fill(text, "1", &self.composer.sent.len().to_string())
        });
        let button = if busy {
            icon_button("chat-stop", tr("Stop response"), "SquareIcon", window)
                .on_click(cx.listener(move |_, _, _, cx| {
                    assistant(cx).update(cx, |assistant, cx| assistant.stop(topic, cx));
                }))
                .into_any_element()
        } else {
            primary_icon_button("chat-send", tr("Send message"), "ArrowUp02Icon", window)
                .when(!has_text, |view| view.opacity(0.4))
                .on_click(cx.listener(|this, _, _, cx| this.submit(cx)))
                .into_any_element()
        };
        let buttons = if busy {
            Vec::new()
        } else {
            self.voice_buttons(window, cx)
        };
        let (voice, button) = if self.voice.is_on() {
            let send = (busy || has_text || panel).then_some(button);
            (self.render_voice(send, window, cx), None)
        } else {
            (None, Some(button))
        };
        let input = div()
            .min_w_0()
            .flex_1()
            .capture_key_down(cx.listener(Self::key))
            .child(self.composer.input.clone());
        let field = raise(div(), window)
            .id("chat-field")
            .rounded(radius::LG)
            .bg(colors.card)
            .on_drop(cx.listener(|this, drag: &NoteDrag, window, cx| {
                this.name_note(&drag.id, window, cx);
            }));
        div()
            .flex_shrink_0()
            .min_w_0()
            .map(|view| {
                if panel {
                    view.px_2().pb_3()
                } else {
                    view.px_1().pb_1()
                }
            })
            .children(self.render_offers(window, cx))
            .children(position.map(|text| {
                div()
                    .px(px(if panel { 8. } else { 16. }))
                    .pb_1()
                    .text_size(TEXT_SMALL)
                    .text_color(colors.text_muted)
                    .child(text)
            }))
            .when(topic != super::Topic::Help, |view| {
                view.child(self.render_scope(window, cx))
            })
            .child(if let Some(voice) = voice {
                let field = field.flex().flex_col().gap_2().py_2();
                let field = if panel {
                    field.px_2()
                } else {
                    field.pl_4().pr(px(6.))
                };
                field.child(input.flex_none()).child(voice)
            } else if panel {
                field
                    .px_2()
                    .pt_3()
                    .pb_2()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(input.flex_none())
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap_1()
                            .children(buttons)
                            .children(button),
                    )
            } else {
                field
                    .min_h(px(40.))
                    .pl_4()
                    .pr(px(6.))
                    .py(px(5.))
                    .flex()
                    .items_end()
                    .gap_2()
                    .child(input.py(px(4.)))
                    .child(
                        div()
                            .flex()
                            .gap_1()
                            .children(buttons)
                            .when(busy || has_text, |view| view.children(button)),
                    )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_typed_after_an_at_or_brackets() {
        let at = |text: &str| mention_at(text, text.len()).map(|(at, name)| (at, name.to_owned()));
        assert_eq!(at("What did @An"), Some((9, "An".to_owned())));
        assert_eq!(at("In [[Kick off"), Some((3, "Kick off".to_owned())));
        assert_eq!(at("ana@example"), None);
        assert_eq!(at("[[Done]] and"), None);
        assert_eq!(at("@ a"), None);
        assert_eq!(mention_at("@Ana x", 4), Some((0, "Ana")));
    }

    #[test]
    fn a_prompt_is_offered_only_at_the_start() {
        assert_eq!(prompt_at("/fo", 3), Some("fo"));
        assert_eq!(prompt_at("/fo bar", 7), None);
        assert_eq!(prompt_at("a /fo", 5), None);
    }
}
