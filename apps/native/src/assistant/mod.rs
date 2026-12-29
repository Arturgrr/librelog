//! The assistant: conversations about the notes, and the help. The rules of an
//! answer are in `turn.rs` and what it may do in `tools`.

pub mod citations;
pub mod drafts;
mod help;
mod message;
mod scope;
mod skills;
#[cfg(test)]
mod tests;
mod titles;
mod tools;
mod turn;

use std::{collections::HashMap, time::Duration};

use futures::{StreamExt as _, channel::mpsc, channel::oneshot};
use gpui::{App, AppContext as _, Context, Entity, EventEmitter, Global, SharedString, Task};
use serde_json::{Value, json};
use tokio::runtime::Runtime;
use uuid::Uuid;

pub use self::{
    citations::Citation,
    message::{Message, Ref, Role, Source, To, ToolPart, Use},
    scope::{QuestionScope, Range, Reach, ScopeNote},
    skills::{
        BadSkill, LONGEST_PROMPT, LONGEST_PROMPT_NAME, MOST_SKILLS, SavedPrompt, Skill, expand,
        prompt_name,
    },
    tools::{Editable, Question, editable},
};
use self::{
    titles::{fallback_title, generate_title},
    turn::{Failure, Job, Live, last_question},
};
use crate::{
    i18n::{fill, tr},
    lock::Locks,
    models,
    recorder::recorder,
    store::{self, Chats, Keys, Store},
    transcriber::transcriber,
};

/// How often the text on screen follows the model.
const PACE: Duration = Duration::from_millis(60);
/// Another program can hold the database for a moment.
const TRIES: [Duration; 2] = [Duration::from_millis(120), Duration::from_millis(360)];
const RECENT: usize = 5;

/// What a conversation is about, which decides where it is listed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Topic {
    #[default]
    General,
    Automations,
    Help,
}

impl Topic {
    pub fn name(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::Automations => "automations",
            Self::Help => "help",
        }
    }
}

/// What the person has in front of them, which goes with their question.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Around {
    pub note: Option<String>,
    /// The summary of the note that is open.
    pub summary: Option<String>,
    /// The folder that the notes are narrowed to.
    pub folder: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Ready,
    /// The question is on its way.
    Submitted,
    Streaming,
    Failed,
}

/// A question for after the answer that is being written.
#[derive(Clone, Debug, PartialEq)]
pub struct Queued {
    pub id: String,
    pub text: String,
    pub refs: Vec<Ref>,
}

/// Something the assistant may only do once the person says yes.
pub struct Approval {
    pub question: Question,
    reply: oneshot::Sender<bool>,
}

impl Approval {
    /// The use of the tool that waits for it.
    pub fn call(&self) -> &str {
        match &self.question {
            Question::Edit(proposal) => &proposal.id,
            Question::Setting { call, .. } => call,
            Question::IsBusy(_) => "",
        }
    }
}

struct Writing {
    live: Live,
    work: tokio::task::AbortHandle,
    /// The answer that this one takes the place of, once it is complete.
    instead_of: Option<Message>,
    _shown: Task<()>,
}

impl Drop for Writing {
    fn drop(&mut self) {
        self.work.abort();
    }
}

/// A conversation that is open.
#[derive(Default)]
pub struct Talk {
    pub id: String,
    pub title: SharedString,
    pub messages: Vec<Message>,
    pub status: Status,
    pub error: Option<SharedString>,
    /// The error is that the conversation does not fit in the model.
    pub too_long: bool,
    pub queue: Vec<Queued>,
    /// What waits for the person to say yes.
    pub approvals: Vec<Approval>,
    /// It is in the database.
    kept: bool,
    loading: bool,
    writing: Option<Writing>,
}

impl Talk {
    fn new() -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            ..Self::default()
        }
    }

    pub fn is_busy(&self) -> bool {
        matches!(self.status, Status::Submitted | Status::Streaming)
    }

    pub fn is_loading(&self) -> bool {
        self.loading
    }

    pub fn is_kept(&self) -> bool {
        self.kept
    }

    pub fn approval(&self, call: &str) -> Option<&Approval> {
        self.approvals.iter().find(|it| it.call() == call)
    }
}

pub enum AssistantEvent {
    /// Something to tell the person in passing.
    Said(SharedString),
    /// An edit waits for the person, in this note.
    Proposed { note: String },
    /// A conversation got a message, or another one is open.
    Moved,
}

pub struct Assistant {
    runtime: Runtime,
    keys: Keys,
    talks: HashMap<String, Talk>,
    /// The conversation of each topic that is open.
    open: HashMap<Topic, String>,
    /// What the next question is limited to.
    pub scope: QuestionScope,
    around: Around,
    lists: HashMap<Topic, Chats>,
}

impl EventEmitter<AssistantEvent> for Assistant {}

struct Assisting(Entity<Assistant>);

impl Global for Assisting {}

/// The assistant of the app.
pub fn assistant(cx: &App) -> Entity<Assistant> {
    cx.global::<Assisting>().0.clone()
}

/// Makes the assistant, with the `keys` of the providers.
pub fn install(keys: Keys, cx: &mut App) -> anyhow::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("librelog-assistant")
        .enable_all()
        .build()?;
    let assistant = cx.new(|cx| {
        let mut this = Assistant {
            runtime,
            keys,
            talks: HashMap::new(),
            open: HashMap::new(),
            scope: QuestionScope::default(),
            around: Around::default(),
            lists: HashMap::new(),
        };
        for topic in [Topic::General, Topic::Automations, Topic::Help] {
            this.new_talk(topic, cx);
            this.reload(topic, cx);
        }
        this
    });
    cx.set_global(Assisting(assistant));
    Ok(())
}

impl Assistant {
    /// The conversation of a topic that is open.
    pub fn talk(&self, topic: Topic) -> &Talk {
        &self.talks[&self.open[&topic]]
    }

    fn talk_mut(&mut self, topic: Topic) -> &mut Talk {
        self.talks
            .get_mut(&self.open[&topic])
            .expect("the open conversation")
    }

    pub fn chats(&self, topic: Topic) -> &Chats {
        &self.lists[&topic]
    }

    pub fn around(&self) -> &Around {
        &self.around
    }

    pub fn set_around(&mut self, around: Around, cx: &mut Context<Self>) {
        if self.around != around {
            self.around = around;
            cx.notify();
        }
    }

    pub fn set_scope(&mut self, scope: QuestionScope, cx: &mut Context<Self>) {
        self.scope = scope;
        cx.notify();
    }

    /// Reads again which conversations there are.
    pub fn reload(&mut self, topic: Topic, cx: &mut Context<Self>) {
        self.lists.entry(topic).or_default();
        let load = cx
            .global::<Store>()
            .spawn(move |db| async move { store::load_chats(&db, topic, RECENT).await });
        cx.spawn(async move |this, cx| {
            let loaded = load.await;
            let _ = this.update(cx, |this, cx| match loaded {
                Ok(Ok(chats)) => {
                    this.lists.insert(topic, chats);
                    cx.notify();
                }
                failed => tracing::error!(?failed, "the conversations were not read"),
            });
        })
        .detach();
    }

    /// Lets go of the conversations that nobody looks at or waits for.
    fn tidy(&mut self) {
        let open: Vec<_> = self.open.values().cloned().collect();
        self.talks
            .retain(|id, talk| open.contains(id) || talk.is_busy() || !talk.queue.is_empty());
    }

    pub fn new_talk(&mut self, topic: Topic, cx: &mut Context<Self>) {
        let talk = Talk::new();
        self.open.insert(topic, talk.id.clone());
        self.talks.insert(talk.id.clone(), talk);
        self.tidy();
        cx.emit(AssistantEvent::Moved);
        cx.notify();
    }

    /// Opens a conversation that was kept.
    pub fn open(&mut self, topic: Topic, id: &str, title: &str, cx: &mut Context<Self>) {
        self.open.insert(topic, id.to_owned());
        let known = self.talks.contains_key(id);
        if !known {
            let talk = Talk {
                id: id.to_owned(),
                title: title.to_owned().into(),
                kept: true,
                loading: true,
                ..Talk::default()
            };
            self.talks.insert(id.to_owned(), talk);
            let of = id.to_owned();
            let load = cx
                .global::<Store>()
                .spawn(move |db| async move { store::load_messages(&db, &of).await });
            let id = id.to_owned();
            cx.spawn(async move |this, cx| {
                let loaded = load.await;
                let _ = this.update(cx, |this, cx| {
                    let Some(talk) = this.talks.get_mut(&id) else {
                        return;
                    };
                    talk.loading = false;
                    match loaded {
                        Ok(Ok(messages)) => talk.messages = messages,
                        failed => tracing::error!(?failed, "a conversation was not read"),
                    }
                    cx.emit(AssistantEvent::Moved);
                    cx.notify();
                });
            })
            .detach();
        }
        self.tidy();
        cx.emit(AssistantEvent::Moved);
        cx.notify();
    }

    pub fn archive(&mut self, topic: Topic, id: &str, archived: bool, cx: &mut Context<Self>) {
        let of = id.to_owned();
        let kept = cx
            .global::<Store>()
            .spawn(move |db| async move { store::archive_chat(&db, &of, archived).await });
        if archived && self.open[&topic] == id {
            self.new_talk(topic, cx);
        }
        cx.spawn(async move |this, cx| {
            let outcome = kept.await;
            let _ = this.update(cx, |this, cx| {
                if !matches!(outcome, Ok(Ok(()))) {
                    tracing::error!(?outcome, "a conversation was not archived");
                }
                this.reload(topic, cx);
            });
        })
        .detach();
    }

    /// Goes on from a message in a conversation of its own.
    pub fn branch(&mut self, topic: Topic, message: &str, cx: &mut Context<Self>) {
        let talk = self.talk(topic);
        if !talk.kept {
            return;
        }
        let title = fill(tr("{title} (branch)"), "title", &talk.title);
        let (chat, message, name) = (talk.id.clone(), message.to_owned(), title.to_string());
        let branch = cx
            .global::<Store>()
            .spawn(move |db| async move { store::branch_chat(&db, &chat, &message, &name).await });
        cx.spawn(async move |this, cx| {
            let outcome = branch.await;
            let _ = this.update(cx, |this, cx| match outcome {
                Ok(Ok(id)) => {
                    this.open(topic, &id, &title, cx);
                    this.reload(topic, cx);
                }
                failed => {
                    tracing::error!(?failed, "a conversation was not branched");
                    cx.emit(AssistantEvent::Said(tr("Could not branch this chat.")));
                }
            });
        })
        .detach();
    }

    /// What goes with a question besides what the person named in it.
    pub fn refs_around(&self, topic: Topic, named: &[Ref]) -> Vec<Ref> {
        let mut refs = Vec::new();
        if topic == Topic::Help {
            return refs;
        }
        if let Some(session_id) = self.around.note.clone() {
            refs.push(To::Session { session_id }.on_screen());
        }
        if let Some(folder_id) = self.around.folder.clone() {
            let to = To::Folder { folder_id };
            if !named.iter().any(|it| it.to == to) {
                refs.push(to.on_screen());
            }
        }
        refs
    }

    /// Asks, or waits for the answer that is being written to ask.
    pub fn send(&mut self, topic: Topic, text: String, named: Vec<Ref>, cx: &mut Context<Self>) {
        let text = text.trim().to_owned();
        if text.is_empty() {
            return;
        }
        let mut refs = self.refs_around(topic, &named);
        for it in named {
            if !refs.iter().any(|other| other.key == it.key) {
                refs.push(it);
            }
        }
        let question = Queued {
            id: Uuid::new_v4().to_string(),
            text,
            refs,
        };
        let id = self.open[&topic].clone();
        let talk = self.talk_mut(topic);
        if talk.loading {
            return;
        }
        if talk.is_busy() {
            talk.queue.push(question);
            cx.notify();
        } else {
            self.ask(topic, &id, question, cx);
        }
    }

    pub fn remove_queued(&mut self, topic: Topic, question: &str, cx: &mut Context<Self>) {
        self.talk_mut(topic).queue.retain(|it| it.id != question);
        cx.notify();
    }

    fn ask(&mut self, topic: Topic, id: &str, question: Queued, cx: &mut Context<Self>) {
        let mut metadata = json!({
            "chatScope": topic.name(),
            "createdAt": chrono::Utc::now().timestamp_millis(),
        });
        if !question.refs.is_empty() {
            metadata["contextRefs"] = json!(question.refs);
        }
        if topic != Topic::Help && !self.scope.is_empty() {
            metadata["questionScope"] = json!(self.scope);
        }
        let message = Message {
            id: question.id,
            role: Role::User,
            parts: vec![json!({"type": "text", "text": question.text})],
            metadata,
        };
        let Some(talk) = self.talks.get_mut(id) else {
            return;
        };
        let title = (!talk.kept).then(|| fallback_title(&question.text));
        if let Some(title) = &title {
            talk.title = title.clone().into();
        }
        talk.messages.push(message.clone());
        self.answer(topic, id.to_owned(), Some((message, title)), None, cx);
        cx.emit(AssistantEvent::Moved);
    }

    /// Writes the last answer again, or the one that failed.
    pub fn regenerate(&mut self, topic: Topic, cx: &mut Context<Self>) {
        let id = self.open[&topic].clone();
        let talk = self.talk_mut(topic);
        if talk.is_busy() {
            return;
        }
        let Some(asked) = talk.messages.iter().rposition(|it| it.role == Role::User) else {
            return;
        };
        let old = talk.messages.drain(asked + 1..).next_back();
        // One that failed before the question was kept starts with keeping it.
        let question = (!talk.kept).then(|| {
            let question = talk.messages[asked].clone();
            let title = fallback_title(&question.text());
            (question, Some(title))
        });
        self.answer(topic, id, question, old, cx);
    }

    fn answer(
        &mut self,
        topic: Topic,
        id: String,
        question: Option<(Message, Option<String>)>,
        instead_of: Option<Message>,
        cx: &mut Context<Self>,
    ) {
        let (news, mut heard) = mpsc::unbounded();
        let (desk, mut asked) = mpsc::unbounded();
        // Messages are listed by their time, so an answer is never as old as its question.
        let asked_at = self
            .talks
            .get(&id)
            .and_then(Talk::last_question)
            .map_or(0, |it| it.time().timestamp_millis());
        let now = chrono::Utc::now().timestamp_millis().max(asked_at + 1);
        let live = Live::new(
            Message {
                id: Uuid::new_v4().to_string(),
                role: Role::Assistant,
                parts: Vec::new(),
                metadata: json!({
                    "chatScope": topic.name(),
                    "createdAt": now,
                }),
            },
            news,
        );
        let store = cx.global::<Store>();
        let around = &self.around;
        let note = around.note.clone();
        let recording = recorder(cx).read(cx);
        let recording = recording
            .note()
            .filter(|note| recording.hears(note))
            .map(str::to_owned);
        let Some(talk) = self.talks.get_mut(&id) else {
            return;
        };
        let job = Job {
            db: store.db(),
            files: store.files(),
            keys: self.keys.clone(),
            here: models::here(cx),
            topic,
            messages: talk.messages.clone(),
            opened: cx.global::<Locks>().revealed().clone(),
            summary: note.zip(around.summary.clone()),
            recording,
            desk,
        };
        let shown_live = live.to_look_at();
        let work = {
            let chat = id.clone();
            let (db, keys, here) = (job.db.clone(), job.keys.clone(), job.here.clone());
            self.runtime.spawn(async move {
                if let Some((question, title)) = question {
                    keep(&db, &chat, &question, title.as_deref(), None)
                        .await
                        .map_err(Unanswered::NotKept)?;
                    if let Some(title) = title {
                        let text = question.text();
                        tokio::spawn(async move {
                            let named = generate_title(&db, &keys, &here, &chat, &title, &text);
                            if let Err(error) = named.await {
                                tracing::warn!(%error, "a conversation got no title");
                            }
                        });
                    }
                }
                job.answer(live).await.map_err(Unanswered::Failed)
            })
        };
        let stop = work.abort_handle();
        let of = id.clone();
        let shown = cx.spawn(async move |this, cx| {
            let asking = this.update(cx, |_, cx| {
                let of = of.clone();
                cx.spawn(async move |this, cx| {
                    while let Some((question, reply)) = asked.next().await {
                        let update = this.update(cx, |this: &mut Self, cx| {
                            this.asked(&of, question, reply, cx);
                        });
                        if update.is_err() {
                            return;
                        }
                    }
                })
            });
            while heard.next().await.is_some() {
                while heard.try_recv().is_ok() {}
                let update = this.update(cx, |this, cx| {
                    if let Some(talk) = this.talks.get_mut(&of) {
                        talk.follow();
                        cx.notify();
                    }
                });
                if update.is_err() {
                    return;
                }
                cx.background_executor().timer(PACE).await;
            }
            let outcome = work.await;
            drop(asking);
            let _ = this.update(cx, |this, cx| {
                let outcome = match outcome {
                    Ok(outcome) => outcome,
                    Err(error) if error.is_cancelled() => return,
                    Err(error) => Err(Unanswered::Failed(Failure::Other(error.into()))),
                };
                this.ended(topic, &of, outcome, cx);
            });
        });
        talk.status = Status::Submitted;
        talk.error = None;
        talk.too_long = false;
        talk.writing = Some(Writing {
            live: shown_live,
            work: stop,
            instead_of,
            _shown: shown,
        });
        cx.notify();
    }

    fn asked(
        &mut self,
        id: &str,
        question: Question,
        reply: oneshot::Sender<bool>,
        cx: &mut Context<Self>,
    ) {
        if let Question::IsBusy(note) = &question {
            let busy = recorder(cx).read(cx).holds(note)
                || transcriber(cx).read(cx).progress(note).is_some();
            let _ = reply.send(busy);
            return;
        }
        let Some(talk) = self.talks.get_mut(id) else {
            return;
        };
        talk.follow();
        if let Question::Edit(proposal) = &question {
            let note = proposal.note.clone();
            cx.emit(AssistantEvent::Proposed { note });
        }
        talk.approvals.push(Approval { question, reply });
        cx.notify();
    }

    /// Every edit that waits for the person, the oldest first.
    pub fn proposals(&self) -> impl Iterator<Item = &store::Proposal> {
        self.talks
            .values()
            .flat_map(|talk| &talk.approvals)
            .filter_map(|approval| match &approval.question {
                Question::Edit(proposal) => Some(proposal),
                _ => None,
            })
    }

    /// Says yes or no to what a use of a tool waits for.
    pub fn settle(&mut self, call: &str, agreed: bool, cx: &mut Context<Self>) {
        for talk in self.talks.values_mut() {
            if let Some(index) = talk.approvals.iter().position(|it| it.call() == call) {
                let _ = talk.approvals.remove(index).reply.send(agreed);
                cx.notify();
                return;
            }
        }
    }

    /// Stops the answer. What there is of it is not kept.
    pub fn stop(&mut self, topic: Topic, cx: &mut Context<Self>) {
        let talk = self.talk_mut(topic);
        let Some(mut writing) = talk.writing.take() else {
            return;
        };
        let answer = writing.live.message().id;
        talk.messages.retain(|message| message.id != answer);
        talk.messages.extend(writing.instead_of.take());
        talk.status = Status::Ready;
        let id = talk.id.clone();
        let waited: Vec<_> = talk
            .approvals
            .drain(..)
            .filter_map(|approval| match approval.question {
                Question::Edit(proposal) => Some(proposal.id),
                _ => None,
            })
            .collect();
        drop(writing);
        drop(cx.global::<Store>().spawn(move |db| async move {
            for edit in waited {
                if let Err(error) = store::decline_edit(&db, &edit).await {
                    tracing::error!(%error, "an edit still waits");
                }
            }
        }));
        cx.notify();
        self.go_on(topic, &id, cx);
    }

    fn ended(
        &mut self,
        topic: Topic,
        id: &str,
        outcome: Result<(), Unanswered>,
        cx: &mut Context<Self>,
    ) {
        let Some(talk) = self.talks.get_mut(id) else {
            return;
        };
        talk.follow();
        talk.approvals.clear();
        let Some(mut writing) = talk.writing.take() else {
            return;
        };
        let answer = writing.live.message();
        if !answer.says_something() {
            talk.messages.retain(|message| message.id != answer.id);
        }
        cx.notify();
        if !matches!(outcome, Err(Unanswered::NotKept(_))) {
            talk.kept = true;
        }
        match outcome {
            Ok(()) => {
                talk.status = Status::Ready;
                let old = writing.instead_of.take().map(|old| old.id);
                let chat = id.to_owned();
                let kept = cx.global::<Store>().spawn(move |db| async move {
                    keep(&db, &chat, &answer, None, old.as_deref()).await
                });
                cx.spawn(async move |this, cx| {
                    let outcome = kept.await;
                    let _ = this.update(cx, |this, cx| {
                        if !matches!(outcome, Ok(Ok(()))) {
                            tracing::error!(?outcome, "an answer was not kept");
                            let said = tr("Could not save this chat message.");
                            cx.emit(AssistantEvent::Said(said));
                        }
                        this.reload(topic, cx);
                    });
                })
                .detach();
                self.go_on(topic, id, cx);
            }
            Err(Unanswered::Failed(failure)) => {
                tracing::warn!(%failure, "a question was not answered");
                talk.status = Status::Failed;
                talk.error = Some(failure.text());
                talk.too_long = failure.is_too_long();
                // The one it was to replace is still in the database.
                if let Some(old) = writing.instead_of.take() {
                    talk.messages.retain(|message| message.id != answer.id);
                    talk.messages.push(old);
                }
                self.reload(topic, cx);
            }
            Err(Unanswered::NotKept(error)) => {
                tracing::error!(%error, "a question was not kept");
                let said = tr("Could not save this chat message.");
                talk.status = Status::Failed;
                talk.error = Some(said.clone());
                cx.emit(AssistantEvent::Said(said));
            }
        }
    }

    /// Asks what waited for the answer.
    fn go_on(&mut self, topic: Topic, id: &str, cx: &mut Context<Self>) {
        let Some(talk) = self.talks.get_mut(id) else {
            return;
        };
        if !talk.queue.is_empty() {
            let next = talk.queue.remove(0);
            self.ask(topic, id, next, cx);
        } else {
            self.tidy();
        }
    }
}

impl Talk {
    /// Takes over what was written of the answer.
    fn follow(&mut self) {
        let Some(writing) = &self.writing else { return };
        let answer = writing.live.message();
        if answer.parts.is_empty() {
            return;
        }
        if answer.says_something() {
            self.status = Status::Streaming;
        }
        match self.messages.last_mut().filter(|it| it.id == answer.id) {
            Some(shown) => *shown = answer,
            None => self.messages.push(answer),
        }
    }

    pub fn last_question(&self) -> Option<&Message> {
        last_question(&self.messages)
    }
}

#[derive(Debug)]
enum Unanswered {
    NotKept(anyhow::Error),
    Failed(Failure),
}

async fn keep(
    db: &anlg_db_core::Db,
    chat: &str,
    message: &Message,
    title: Option<&str>,
    instead_of: Option<&str>,
) -> anyhow::Result<()> {
    for wait in TRIES {
        match store::save_message(db, chat, message, title, instead_of).await {
            Ok(()) => return Ok(()),
            Err(error) => tracing::warn!(%error, "a message was not kept yet"),
        }
        tokio::time::sleep(wait).await;
    }
    store::save_message(db, chat, message, title, instead_of).await
}

/// The notes and people that an answer was made from, for the person to open.
pub fn found_in(message: &Message) -> Vec<(To, String)> {
    let mut found: Vec<(To, String)> = Vec::new();
    for tool in message.parts.iter().filter_map(ToolPart::read) {
        let Use::Done(output) = tool.state else {
            continue;
        };
        let contacts = match tool.name {
            "list_meetings"
            | "search_meetings"
            | "search_sessions"
            | "search_meeting_content"
            | "semantic_search"
            | "find_related_meetings" => false,
            "search_contacts" => true,
            _ => continue,
        };
        let list = [&output["results"], &output["meetings"]];
        for item in list.into_iter().filter_map(Value::as_array).flatten() {
            let id = item["meeting_id"].as_str().or(item["id"].as_str());
            let Some(id) = id.map(str::to_owned) else {
                continue;
            };
            let (to, name) = if contacts {
                (To::Human { human_id: id }, &item["name"])
            } else {
                (To::Session { session_id: id }, &item["title"])
            };
            if !found.iter().any(|(other, _)| *other == to) {
                found.push((to, name.as_str().unwrap_or_default().to_owned()));
            }
        }
    }
    found
}
