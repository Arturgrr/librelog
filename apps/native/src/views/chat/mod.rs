//! The conversation with the assistant, over the note or at the right of it.

mod history;
mod input;
mod message;
mod scope;
mod tools;
mod voice;

pub(super) use message::spinner;

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
};

use chrono::{DateTime, Local, Utc};
use gpui::{
    AnyElement, App, Context, Div, Entity, EventEmitter, FocusHandle, Pixels, Point, Render,
    ScrollEvent, ScrollHandle, SharedString, Stateful, Subscription, Task, Window, div, prelude::*,
    px,
};

use self::{input::Composer, message::Read};
use super::{
    folders::NoteDrag,
    overlays::{Anchor, Overlays},
};
use crate::{
    assistant::{self, Around, AssistantEvent, QuestionScope, Status, To, Topic, assistant},
    i18n::{date_text, fill, time_text, tr},
    library::{Library, Live},
    preferences::preferences,
    recorder::recorder,
    store::{self, Contacts, Store, Undone, has_assistant_model},
    ui::{
        a11y::Accessible,
        components::{TEXT_SMALL, TEXT_XS, floating, icon, icon_button, primary_button},
        selection::Selection,
        theme::{MEDIUM, radius, theme},
        tooltip::tooltip,
    },
    view_state,
};

const WIDEST: Pixels = px(650.);
const TOP_CLEARANCE: Pixels = px(46.);
const TALLEST: Pixels = px(576.);
const NARROWEST_PANEL: Pixels = px(320.);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Closed,
    /// Over the page.
    Floating,
    /// At the right of the page.
    Panel,
}

/// What the person has in front of them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Looking {
    pub around: Around,
    /// The summary on screen has a text.
    pub has_summary: bool,
}

pub enum ChatEvent {
    OpenNote {
        note: String,
        ms: Option<i64>,
    },
    OpenAiSettings,
    /// The person said what to do with a change that the assistant proposed. What
    /// is being typed in the note is stored first.
    Settle {
        call: String,
        agreed: bool,
    },
    /// Take back a change of a summary.
    Undo(String),
    /// It opened, closed or moved.
    Moved,
}

pub struct ChatView {
    library: Entity<Library>,
    overlays: Entity<Overlays>,
    looking: Rc<dyn Fn(&App) -> Looking>,
    mode: Mode,
    docked: bool,
    help: bool,
    composer: Composer,
    /// Who can be named in a question.
    contacts: Entity<Live<Contacts>>,
    scroll: ScrollHandle,
    /// Keeps the end in sight, until the person scrolls away from it.
    follows: bool,
    /// The answer that is on screen was read for these texts.
    read: RefCell<HashMap<String, Read>>,
    unfolded: HashSet<String>,
    copied: Option<(String, Task<()>)>,
    /// The changes of summaries that can still be undone.
    undoable: HashSet<String>,
    undoable_load: Task<()>,
    history: Anchor,
    limit: Anchor,
    voice: voice::Voice,
    /// What is selected of the messages, and what has the keyboard then.
    selection: Selection,
    reads: FocusHandle,
    /// Part of the window that the panel takes.
    share: f32,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<ChatEvent> for ChatView {}

impl ChatView {
    pub fn new(
        library: Entity<Library>,
        contacts: Entity<Live<Contacts>>,
        overlays: Entity<Overlays>,
        looking: impl Fn(&App) -> Looking + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let composer = Composer::new(window, cx);
        let subscriptions = vec![
            cx.observe(&assistant(cx), |_, _, cx| cx.notify()),
            cx.subscribe(&assistant(cx), |this, _, event, cx| match event {
                AssistantEvent::Said(text) => this
                    .overlays
                    .update(cx, |overlays, cx| overlays.say_failed(text.clone(), cx)),
                AssistantEvent::Moved => {
                    this.follows = true;
                    this.follow_draft(cx);
                    this.look_for_undoable(cx);
                }
                AssistantEvent::Proposed { .. } => {
                    this.follows = true;
                    if this.mode() == Mode::Closed {
                        this.go(Mode::Floating, cx);
                    }
                }
            }),
            cx.observe(&preferences(cx), |_, _, cx| cx.notify()),
            cx.observe(&recorder(cx), |_, _, cx| cx.notify()),
            cx.observe(&library, |this, _, cx| {
                this.look_for_undoable(cx);
                cx.notify();
            }),
        ];
        let mut this = Self {
            library,
            overlays,
            looking: Rc::new(looking),
            mode: Mode::Closed,
            docked: false,
            help: false,
            composer,
            contacts,
            scroll: ScrollHandle::new(),
            follows: true,
            read: RefCell::default(),
            unfolded: HashSet::new(),
            copied: None,
            undoable: HashSet::new(),
            undoable_load: Task::ready(()),
            history: Anchor::default(),
            limit: Anchor::default(),
            voice: voice::Voice::default(),
            selection: Selection::default(),
            reads: cx.focus_handle(),
            share: view_state::chat_share(cx),
            _subscriptions: subscriptions,
        };
        this.follow_voice(cx);
        this
    }

    pub fn mode(&self) -> Mode {
        if self.docked { Mode::Panel } else { self.mode }
    }

    /// Beside the automations it is always there, and talks about them.
    pub fn dock(&mut self, docked: bool, cx: &mut Context<Self>) {
        if self.docked != docked {
            self.docked = docked;
            self.hush(cx);
            self.follows = true;
            self.follow_draft(cx);
            self.look_for_undoable(cx);
            cx.notify();
        }
    }

    pub fn is_writing(&self, window: &Window, cx: &App) -> bool {
        self.composer.is_focused(window, cx) || self.reads.is_focused(window)
    }

    fn topic(&self) -> Topic {
        if self.docked {
            Topic::Automations
        } else if self.help {
            Topic::Help
        } else {
            Topic::General
        }
    }

    fn go(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.mode = mode;
        self.follows = true;
        if self.mode() == Mode::Closed {
            self.hush(cx);
        }
        cx.emit(ChatEvent::Moved);
        cx.notify();
    }

    pub fn show(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        self.go(mode, cx);
        self.look_for_undoable(cx);
        if mode != Mode::Closed {
            self.composer.focus(window, cx);
        }
    }

    pub fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.docked {
            self.composer.focus(window, cx);
            return;
        }
        let next = match self.mode() {
            Mode::Closed => Mode::Floating,
            _ => Mode::Closed,
        };
        self.show(next, window, cx);
    }

    /// Answers from the notes of one folder.
    pub fn ask_about(&mut self, folder: String, window: &mut Window, cx: &mut Context<Self>) {
        self.help = false;
        self.follow_draft(cx);
        let scope = QuestionScope {
            folders: vec![folder],
            ..QuestionScope::default()
        };
        assistant(cx).update(cx, |assistant, cx| assistant.set_scope(scope, cx));
        if self.mode() == Mode::Closed {
            self.show(Mode::Floating, window, cx);
        } else {
            self.composer.focus(window, cx);
        }
    }

    pub fn ask_help(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode() == Mode::Closed {
            self.show(Mode::Floating, window, cx);
        }
        if !self.help {
            self.toggle_help(window, cx);
        }
    }

    fn toggle_help(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.help = !self.help;
        self.follows = true;
        self.follow_draft(cx);
        self.composer.focus(window, cx);
        cx.notify();
    }

    fn send(&mut self, text: String, named: Vec<To>, cx: &mut Context<Self>) {
        let around = (self.looking)(cx).around;
        let topic = self.topic();
        self.follows = true;
        assistant(cx).update(cx, |assistant, cx| {
            assistant.set_around(around, cx);
            let refs = named.into_iter().map(To::mentioned).collect();
            assistant.send(topic, text, refs, cx);
        });
    }

    fn watch_scroll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.on_next_frame(window, |this, _, cx| {
            let left = this.scroll.max_offset().y + this.scroll.offset().y;
            let follows = left < px(8.);
            if this.follows != follows {
                this.follows = follows;
                cx.notify();
            }
        });
    }

    /// Finds which of the changes in this conversation can be undone.
    fn look_for_undoable(&mut self, cx: &mut Context<Self>) {
        if self.mode() == Mode::Closed {
            return;
        }
        let assistant = assistant(cx);
        let messages = &assistant.read(cx).talk(self.topic()).messages;
        let edits: Vec<String> = messages
            .iter()
            .flat_map(|message| &message.parts)
            .filter_map(|part| part["output"]["editId"].as_str())
            .map(str::to_owned)
            .collect();
        if edits.is_empty() {
            return;
        }
        let found = cx
            .global::<Store>()
            .spawn(|db| async move { store::undoable_edits(&db, &edits).await });
        self.undoable_load = cx.spawn(async move |this, cx| {
            let Ok(Ok(found)) = found.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if this.undoable != found {
                    this.undoable = found;
                    cx.notify();
                }
            });
        });
    }

    fn open_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let topic = self.topic();
        let assistant = assistant(cx);
        let (chats, open) = {
            let assistant = assistant.read(cx);
            (
                assistant.chats(topic).clone(),
                assistant.talk(topic).id.clone(),
            )
        };
        let view = cx.weak_entity();
        let list = cx.new(|cx| history::History::new(chats, open, topic, view, cx));
        let position = self.history.below();
        self.overlays.update(cx, |overlays, cx| {
            overlays.open_at(position, list, window, cx)
        });
    }

    fn render_toolbar(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let colors = theme(window);
        let panel = self.mode() == Mode::Panel;
        let action = |id: &'static str, label: SharedString, name| {
            icon_button(id, label.clone(), name, window)
                .when(!panel, |view| view.size_8())
                .tooltip(tooltip(label, None))
        };
        let history = div()
            .id("chat-history")
            .debug_selector(|| "chat-history".into())
            .a11y_button(tr("Chat history"))
            .relative()
            .ml(px(-8.))
            .h(px(if panel { 28. } else { 32. }))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(radius::MD)
            .cursor_pointer()
            .hover(|view| view.bg(colors.overlay_hover))
            .on_click(cx.listener(|this, _, window, cx| this.open_history(window, cx)))
            .child(icon("HistoryIcon", px(16.), colors.text_muted))
            .child(icon("ArrowDown01Icon", px(14.), colors.text_muted))
            .child(self.history.track());
        div()
            .flex_shrink_0()
            .h(px(if panel { 37. } else { 44. }))
            .when(panel, |view| view.pt(px(9.)).pr_1())
            .when(!panel, |view| view.pr_3())
            .pl_3()
            .flex()
            .items_center()
            .justify_between()
            .child(history)
            .child(
                div()
                    .flex()
                    .child(
                        action(
                            "chat-help",
                            if self.help {
                                tr("Back to chat")
                            } else {
                                tr("Ask how to use Librelog")
                            },
                            if self.help {
                                "MessageCircleIcon"
                            } else {
                                "BookOpenTextIcon"
                            },
                        )
                        .on_click(cx.listener(|this, _, window, cx| this.toggle_help(window, cx))),
                    )
                    .child(
                        action("chat-new", tr("New chat"), "PlusIcon").on_click(cx.listener(
                            |this, _, window, cx| {
                                let topic = this.topic();
                                assistant(cx)
                                    .update(cx, |assistant, cx| assistant.new_talk(topic, cx));
                                this.composer.focus(window, cx);
                            },
                        )),
                    )
                    .map(|view| {
                        if panel {
                            view.child(
                                action("chat-float", tr("Float chat"), "PictureInPictureIcon")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.show(Mode::Floating, window, cx);
                                    })),
                            )
                            .child(
                                action("chat-close", tr("Close chat"), "XIcon").on_click(
                                    cx.listener(|this, _, window, cx| {
                                        this.show(Mode::Closed, window, cx);
                                    }),
                                ),
                            )
                        } else {
                            view.child(
                                action("chat-panel", tr("Open in right panel"), "SidebarLeftIcon")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.show(Mode::Panel, window, cx);
                                    })),
                            )
                        }
                    }),
            )
    }

    fn render_not_set_up(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let colors = theme(window);
        div()
            .py_2()
            .flex()
            .flex_col()
            .items_start()
            .gap_2()
            .text_size(px(14.))
            .line_height(px(20.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().font_weight(MEDIUM).child("Librelog AI"))
                    .child(
                        div()
                            .h(px(18.))
                            .px(px(6.))
                            .flex()
                            .items_center()
                            .rounded(radius::XS)
                            .border(px(0.5))
                            .border_color(colors.border_base)
                            .bg(colors.layer_2)
                            .text_size(TEXT_SMALL)
                            .font_weight(MEDIUM)
                            .text_color(colors.text_muted)
                            .child(tr("Beta")),
                    ),
            )
            .child(div().text_color(colors.text_muted).child(tr(
                "Hi, I'm Librelog AI. Set up a language model and I'll be ready to help.",
            )))
            .child(
                primary_button("chat-set-up", tr("Open AI Settings"), window)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::OpenAiSettings))),
            )
    }

    fn render_suggestions(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let colors = theme(window);
        let looking = (self.looking)(cx);
        let live = looking
            .around
            .note
            .as_ref()
            .is_some_and(|note| recorder(cx).read(cx).hears(note));
        let has_context = looking.around.note.is_some() || looking.around.folder.is_some();
        let rows = suggestions(live, has_context, looking.has_summary)
            .into_iter()
            .enumerate()
            .map(|(at, (name, label, question))| {
                div()
                    .id(("suggestion", at))
                    .debug_selector(move || format!("suggestion-{at}"))
                    .a11y_button(label.clone())
                    .w_full()
                    .py_2()
                    .pr_3()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .rounded(radius::MD)
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .text_color(colors.text_muted)
                    .cursor_pointer()
                    .hover(|view| view.bg(colors.overlay_hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.send(question.to_string(), Vec::new(), cx);
                    }))
                    .child(
                        div()
                            .size_6()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon(name, px(16.), colors.icon_muted)),
                    )
                    .child(div().min_w_0().truncate().child(label))
            });
        div().pb_1().flex().flex_col().gap(px(2.)).children(rows)
    }

    fn render_talk(&self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let entity = assistant(cx);
        let topic = self.topic();
        let (messages, status, error, too_long, kept) = {
            let talk = entity.read(cx).talk(topic);
            (
                talk.messages.clone(),
                talk.status,
                talk.error.clone(),
                talk.too_long,
                talk.is_kept(),
            )
        };
        self.selection.begin();
        let mut rows = Vec::new();
        if let Some(first) = messages.first() {
            rows.push(
                div()
                    .pt_2()
                    .pb_4()
                    .text_center()
                    .text_size(TEXT_XS)
                    .text_color(theme(window).text_muted)
                    .child(day_and_time(first.time()))
                    .into_any_element(),
            );
        }
        let last_answer = messages
            .iter()
            .rposition(|message| message.role == assistant::Role::Assistant);
        for (at, message) in messages.iter().enumerate() {
            if message.says_something() {
                let can_branch = kept && topic == Topic::General && status == Status::Ready;
                rows.push(self.render_message(
                    message,
                    Some(at) == last_answer,
                    can_branch,
                    window,
                    cx,
                ));
            }
        }
        let busy = matches!(status, Status::Submitted | Status::Streaming);
        if busy && messages.last().is_none_or(message::waits_for_more) {
            rows.push(message::thinking(window));
        }
        if let (Status::Failed, Some(error)) = (status, error) {
            rows.push(self.render_error(error, too_long, window, cx));
        }
        rows
    }

    fn render_body(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let panel = self.mode() == Mode::Panel;
        let has_model = has_assistant_model(&preferences(cx).read(cx).settings());
        let entity = assistant(cx);
        let talk = entity.read(cx).talk(self.topic());
        let (empty, loading) = (talk.messages.is_empty(), talk.is_loading());
        let inside: Vec<AnyElement> = if loading {
            Vec::new()
        } else if !empty {
            self.render_talk(window, cx)
        } else if !has_model {
            vec![self.render_not_set_up(window, cx).into_any_element()]
        } else if self.topic() == Topic::Help {
            Vec::new()
        } else {
            vec![self.render_suggestions(window, cx).into_any_element()]
        };
        if self.follows {
            self.scroll.scroll_to_bottom();
        }
        let tallest = TALLEST.min(window.viewport_size().height * 0.7);
        div()
            .relative()
            .min_h_0()
            .flex()
            .flex_col()
            .when(panel, |view| view.flex_1())
            .child(
                self.selection
                    .over(div().id("chat-messages"), &self.reads, cx.entity_id())
                    .debug_selector(|| "chat-messages".into())
                    .a11y_group(gpui::Role::Log, tr("Chat"))
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .on_scroll(cx.listener(|this, _: &ScrollEvent, window, cx| {
                        this.watch_scroll(window, cx);
                    }))
                    .map(|view| {
                        if panel {
                            view.flex_1()
                        } else {
                            view.max_h(tallest)
                        }
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .map(|view| {
                                if panel {
                                    view.min_h_full().justify_end().px_3().py_5()
                                } else {
                                    view.px_5().py_3()
                                }
                            })
                            .children(inside),
                    ),
            )
            .when(!empty && !self.follows, |view| {
                view.child(
                    div()
                        .absolute()
                        .bottom_3()
                        .left_0()
                        .right_0()
                        .flex()
                        .justify_center()
                        .child(self.render_go_to_recent(window, cx)),
                )
            })
    }

    fn render_go_to_recent(&self, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let colors = theme(window);
        floating(window)
            .id("chat-recent")
            .a11y_button(tr("Go to recent"))
            .h_7()
            .px_3()
            .flex()
            .items_center()
            .gap_1()
            .bg(colors.layer_1)
            .text_size(TEXT_XS)
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| {
                this.follows = true;
                cx.notify();
            }))
            .child(icon("ArrowDown01Icon", px(12.), colors.icon_base))
            .child(tr("Go to recent"))
    }

    fn render_queue(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let colors = theme(window);
        let topic = self.topic();
        let entity = assistant(cx);
        let queue = entity.read(cx).talk(topic).queue.clone();
        if queue.is_empty() {
            return None;
        }
        let rows = queue.into_iter().map(|question| {
            let label = fill(tr("Remove queued message: {0}"), "0", &question.text);
            let id = question.id.clone();
            div()
                .min_h_7()
                .px_2()
                .py_1()
                .flex()
                .items_center()
                .gap_2()
                .rounded(radius::MD)
                .hover(|view| view.bg(colors.overlay_hover))
                .child(icon("ArrowTurnForwardIcon", px(14.), colors.text_muted))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .child(SharedString::from(question.text)),
                )
                .child(
                    icon_button(
                        SharedString::from(format!("unqueue-{id}")),
                        label,
                        "TrashIcon",
                        window,
                    )
                    .size_6()
                    .on_click(cx.listener(move |_, _, _, cx| {
                        assistant(cx).update(cx, |it, cx| it.remove_queued(topic, &id, cx));
                    })),
                )
        });
        Some(
            div()
                .flex_shrink_0()
                .px_3()
                .pb(px(6.))
                .flex()
                .flex_col()
                .gap(px(2.))
                .text_size(TEXT_XS)
                .text_color(colors.text_muted)
                .children(rows),
        )
    }

    /// Where the panel is, over the page or beside it.
    pub fn width(&self, window: &Window) -> Pixels {
        (window.viewport_size().width * self.share).max(NARROWEST_PANEL)
    }

    pub fn resize(&mut self, to: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let whole = window.viewport_size().width;
        self.share =
            ((whole - to.x) / whole).clamp(view_state::CHAT_SHARES.0, view_state::CHAT_SHARES.1);
        view_state::set_chat_share(self.share, cx);
        cx.notify();
    }
}

/// Takes back a change that the assistant made to a summary.
pub fn undo_edit(edit: String, overlays: &Entity<Overlays>, cx: &mut App) {
    let undone = cx
        .global::<Store>()
        .spawn(|db| async move { store::undo_summary_edit(&db, &edit).await });
    let overlays = overlays.clone();
    cx.spawn(async move |cx| {
        let undone = undone.await;
        overlays.update(cx, |overlays, cx| match undone {
            Ok(Ok(Undone::Whole)) => {}
            Ok(Ok(Undone::ExceptEdits)) => overlays.say(
                tr("Change undone. What you rewrote since was kept."),
                None,
                cx,
            ),
            Ok(Ok(Undone::Nothing)) => overlays.say(
                tr("You rewrote this since, so there is nothing left to undo."),
                None,
                cx,
            ),
            failed => {
                tracing::error!(?failed, "could not undo a change of a summary");
                overlays.say_failed(tr("Could not undo the change."), cx);
            }
        });
    })
    .detach();
}

type Suggestion = (&'static str, SharedString, SharedString);

fn suggestions(live: bool, has_context: bool, has_summary: bool) -> Vec<Suggestion> {
    if live {
        return vec![
            (
                "HistoryIcon",
                tr("Recap the last 5 minutes."),
                tr(
                    "Recap what was discussed in the last 5 minutes of this meeting. Use the transcript timestamps, where the latest one is now.",
                ),
            ),
            (
                "LightbulbIcon",
                tr("Suggest what to ask next."),
                tr("Based on the conversation so far, suggest a few questions I could ask next."),
            ),
            (
                "ListChecksIcon",
                tr("List action items so far."),
                tr("What action items have come up so far in this meeting?"),
            ),
            (
                "Target01Icon",
                tr("Coach me toward my goal."),
                tr(
                    "Be my live coach for this meeting. My goal is in my notes for it; if I didn't write one, ask me for it in one line and stop. From the latest minutes of the transcript, where the latest timestamp is now, give me two or three short, concrete tips for what to say or ask next to reach the goal, and one thing to avoid. Keep it brief enough to read while I talk.",
                ),
            ),
        ];
    }
    let mut list = Vec::new();
    if has_summary {
        list.push((
            "ArrowShrinkIcon",
            tr("Make the summary shorter."),
            tr(
                "Make the current summary noticeably shorter than it is now. Keep every decision, owner, deadline, and open question; cut repetition and secondary detail.",
            ),
        ));
        list.push((
            "ArrowExpandIcon",
            tr("Make the summary longer."),
            tr(
                "Make the current summary more detailed than it is now. Add supporting context, rationale, and examples from the transcript without inventing anything.",
            ),
        ));
    }
    if has_context {
        list.extend([
            (
                "ListChecksIcon",
                tr("List action items."),
                tr("What are my action items from this meeting?"),
            ),
            (
                "Mail01Icon",
                tr("Draft follow-up email."),
                tr("Draft a follow-up email to the participants"),
            ),
            (
                "Search01Icon",
                tr("Find key decisions."),
                tr("What were the key decisions that have been made?"),
            ),
            (
                "TrophyIcon",
                tr("Feedback on how I did."),
                tr(
                    "Give me feedback on how I did in this meeting, as a coach would. Judge it against the goal in my notes if I wrote one. Say what went well and what to do differently next time, each point tied to a moment in the transcript, and how much of the time I spoke compared to the others.",
                ),
            ),
        ]);
    } else {
        list.extend([
            (
                "ListChecksIcon",
                tr("List action items."),
                tr("What are my outstanding action items across my meetings?"),
            ),
            (
                "Mail01Icon",
                tr("Draft follow-up email."),
                tr("Draft a follow-up email for my most recent meeting."),
            ),
            (
                "UserGroupIcon",
                tr("Commitments by person."),
                tr(
                    "Report the commitments people made in my meetings of the last 30 days, grouped by person: what each one committed to, the due date if one was said, whether it is done, and the meeting it came from.",
                ),
            ),
            (
                "Search01Icon",
                tr("Decisions and open questions."),
                tr(
                    "Report the decisions made and the questions still open across my meetings of the last 30 days, each with its meeting and date. Leave out questions a later meeting answered.",
                ),
            ),
            (
                "HistoryIcon",
                tr("Follow a topic across meetings."),
                tr(
                    "Ask me which topic to follow. Then find every meeting where it came up and report, oldest first, what was said, decided and left open each time, citing the meetings.",
                ),
            ),
        ]);
    }
    list
}

fn day_and_time(time: DateTime<Utc>) -> SharedString {
    let time = time.with_timezone(&Local);
    let days = (Local::now().date_naive() - time.date_naive()).num_days();
    let day = match days {
        0 => tr("Today"),
        1 => tr("Yesterday"),
        _ => date_text(time.date_naive()).into(),
    };
    format!("{day} {}", time_text(time.time())).into()
}

impl Render for ChatView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        if self.mode() == Mode::Closed {
            return div().into_any_element();
        }
        let has_model = has_assistant_model(&preferences(cx).read(cx).settings());
        let content = div()
            .id("chat")
            .debug_selector(|| "chat".into())
            .a11y_group(gpui::Role::Region, tr("Chat"))
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .on_drop(cx.listener(|this, drag: &NoteDrag, window, cx| {
                this.name_note(&drag.id, window, cx);
            }))
            .when(!self.docked, |view| {
                view.child(self.render_toolbar(window, cx))
            })
            .child(self.render_body(window, cx))
            .children(has_model.then(|| self.render_queue(window, cx)).flatten())
            .children(has_model.then(|| self.render_composer(window, cx)));
        if self.mode() == Mode::Panel {
            return content
                .size_full()
                .rounded(radius::LG)
                .border_1()
                .border_color(colors.border_muted)
                .bg(colors.card)
                .into_any_element();
        }
        div()
            .id("chat-outside")
            .absolute()
            .inset_0()
            .occlude()
            .pt(TOP_CLEARANCE)
            .px(px(11.))
            .pb(px(7.))
            .flex()
            .items_end()
            .justify_center()
            .on_click(cx.listener(|this, _, window, cx| {
                if !this.composer.has_draft(cx) {
                    this.show(Mode::Closed, window, cx);
                }
            }))
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.show(Mode::Closed, window, cx);
                }
            }))
            .child(
                floating(window)
                    .rounded(radius::XL)
                    .bg(colors.layer_1)
                    .w_full()
                    .max_w(WIDEST)
                    .max_h_full()
                    .flex()
                    .flex_col()
                    .occlude()
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(content),
            )
            .into_any_element()
    }
}
