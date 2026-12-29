use std::{
    collections::HashSet,
    pin::pin,
    sync::{Arc, Mutex, PoisonError},
};

use anlg_db_core::Db;
use anlg_fs_sync_core::FsSyncCore;
use anlg_llm_client::{
    Conversation, Error, Message as Sent, Said, ToolCall, ToolResult, Turn, converse,
};
use anlg_local_llm::LlmError;
use anlg_summary::about_me;
use anlg_template_app::{ChatSystem, Template, render};
use futures::{StreamExt as _, channel::mpsc, future::BoxFuture};
use gpui::SharedString;
use serde_json::{Value, json};

use super::{
    Topic, help,
    message::{Message, READ_TEXT, Ref, Role, Source, To, ToolPart, Use},
    scope::Reach,
    servers::Servers,
    skills::{self, Skill},
    tools::{self, Asked, Toolbox, note_context, render_contexts, scope_of},
};
use crate::{
    i18n::{fill, tr},
    meaning::SemanticIndex,
    models::{Here, text_trouble},
    store::{
        self, Keys, ModelError, Settings, folder_instructions, folder_materials, load_contacts,
        notes_in_folder, sensitive_notes,
    },
};

const MOST_STEPS: usize = 5;
/// The conversation is cut to its end when it is longer than this.
const LONG: usize = 20;
const KEPT: usize = 10;
const LISTED_NOTES: usize = 50;
const LONGEST_REASON: usize = 240;

const GUIDANCE: &str = include_str!("guidance.md");
const LAST_STEP: &str = "This is the final step of this turn. Report verified results and failures. If work remains, explicitly say it is incomplete and offer to continue. Include the original selection/query or series ID, exact destination, completed counts, next unprocessed offset, and any listed but unprocessed IDs so the next turn can resume. Never claim all meetings were moved unless pagination and moves both completed.";

#[derive(Debug, thiserror::Error)]
pub enum Failure {
    #[error(transparent)]
    Setup(#[from] ModelError),
    /// The model of this computer doesn't start.
    #[error(transparent)]
    Here(#[from] LlmError),
    #[error(transparent)]
    Provider(#[from] Error),
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

impl Failure {
    /// The conversation does not fit in the model.
    pub fn is_too_long(&self) -> bool {
        matches!(self, Self::Provider(Error::TooLong))
    }

    pub fn text(&self) -> SharedString {
        let reason = |reason: &str| {
            let reason: String = reason.trim().chars().take(LONGEST_REASON).collect();
            SharedString::from(reason)
        };
        match self {
            Self::Here(error) => text_trouble(error),
            Self::Setup(ModelError::NotHere(model)) => fill(
                tr("{model} doesn't run in this app yet. Choose another AI model."),
                "model",
                model,
            ),
            Self::Setup(ModelError::Off | ModelError::NotSetUp) => {
                tr("Hi, I'm Librelog AI. Set up a language model and I'll be ready to help.")
            }
            Self::Provider(Error::Key) => {
                tr("The AI provider didn't accept the key. Check it in the settings.")
            }
            Self::Provider(Error::Limit) => {
                tr("The limit or the credit of your AI provider account was reached.")
            }
            Self::Provider(Error::Busy) => {
                tr("The AI model is overloaded right now. Wait a moment, then retry.")
            }
            Self::Provider(Error::TooLong) => {
                tr("This conversation is too long for this AI model. Choose one that reads more.")
            }
            Self::Provider(Error::Unreachable(why)) => {
                format!("{} {}", tr("Could not reach the AI model."), reason(why)).into()
            }
            Self::Provider(Error::Refused { message, .. }) if !message.trim().is_empty() => {
                reason(message)
            }
            Self::Provider(Error::SignIn(why) | Error::Program(why)) => why.clone().into(),
            Self::Provider(Error::Empty) => tr("AI generation did not return any text."),
            Self::Provider(_) | Self::Setup(_) | Self::Other(_) => {
                tr("The AI model could not answer.")
            }
        }
    }
}

/// An answer that is being written, as far as it is.
#[derive(Clone)]
pub(super) struct Live {
    message: Arc<Mutex<Message>>,
    /// None for who only looks: the news end with the answer.
    news: Option<mpsc::UnboundedSender<()>>,
}

impl Live {
    pub fn new(message: Message, news: mpsc::UnboundedSender<()>) -> Self {
        Self {
            message: Arc::new(Mutex::new(message)),
            news: Some(news),
        }
    }

    pub fn to_look_at(&self) -> Self {
        Self {
            message: self.message.clone(),
            news: None,
        }
    }

    pub fn message(&self) -> Message {
        self.message
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn change(&self, change: impl FnOnce(&mut Vec<Value>)) {
        change(
            &mut self
                .message
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .parts,
        );
        if let Some(news) = &self.news {
            let _ = news.unbounded_send(());
        }
    }

    /// Adds to the text or the thought that is being written, or begins one.
    fn write(&self, kind: &str, more: &str) {
        self.change(|parts| {
            let last = parts
                .last_mut()
                .filter(|part| part["type"] == kind && part["state"] == "streaming");
            match last {
                Some(part) => {
                    if let Value::String(text) = &mut part["text"] {
                        text.push_str(more);
                    }
                }
                None => {
                    end_writing(parts);
                    parts.push(json!({"type": kind, "text": more, "state": "streaming"}));
                }
            }
        });
    }
}

fn end_writing(parts: &mut [Value]) {
    if let Some(part) = parts.last_mut()
        && part["state"] == "streaming"
    {
        part["state"] = "done".into();
    }
}

/// A question with all that goes with it.
pub(super) struct Job {
    pub db: Arc<Db>,
    pub files: Arc<FsSyncCore>,
    pub keys: Keys,
    pub here: Here,
    pub topic: Topic,
    /// The conversation up to the question.
    pub messages: Vec<Message>,
    /// The locked notes that were opened.
    pub opened: HashSet<String>,
    /// The summary on screen, with its note.
    pub summary: Option<(String, String)>,
    /// The note that is being recorded now.
    pub recording: Option<String>,
    pub desk: mpsc::UnboundedSender<Asked>,
    pub meaning: Option<SemanticIndex>,
    pub servers: Servers,
}

impl Job {
    /// Answers the question into `live`.
    pub fn answer(self, live: Live) -> BoxFuture<'static, Result<(), Failure>> {
        Box::pin(async move { self.write(&live).await })
    }

    async fn write(&self, live: &Live) -> Result<(), Failure> {
        let writers = store::load_assistant(&self.db, &self.keys).await?;
        let model = self.here.reach(&writers.model).await?;
        let settings = Settings::load(&self.db).await?;
        let started_at = chrono::Utc::now().timestamp_millis();
        let question = last_question(&self.messages);
        let scope = question.and_then(|question| scope_of(&question.metadata));
        let reach = Reach::load(&self.db, scope.as_ref(), &self.opened).await?;
        let on_screen = question.and_then(|question| {
            question.refs().into_iter().find_map(|it| match it.to {
                To::Session { session_id } if it.source == Source::AutoCurrent => Some(session_id),
                _ => None,
            })
        });
        let asks_help = self.topic == Topic::Help;
        let offered = if asks_help || reach.is_limited() {
            Vec::new()
        } else {
            self.servers.offered(&settings).await
        };
        let toolbox = Toolbox {
            db: self.db.clone(),
            files: self.files.clone(),
            current: on_screen.filter(|note| reach.has(note)),
            reach,
            folders: question.map(folders_of).unwrap_or_default(),
            summary: self.summary.clone(),
            started_at,
            desk: self.desk.clone(),
            meaning: self.meaning.clone(),
            servers: self.servers.clone(),
            offered,
        };

        let language = Some(settings.text("ai_language"))
            .filter(|language| !language.is_empty())
            .unwrap_or_else(|| "en".to_owned());
        let mut context = Vec::new();
        if let (Some(scope), Some(allowed)) = (&scope, toolbox.reach.allowed()) {
            context.push(scope.describe(allowed.len()));
        }
        if !asks_help {
            context.extend(self.context(&toolbox).await?);
        }
        if asks_help && let Some(question) = question {
            context.extend(help::docs(&question.text(), writers.model.runs_here()));
        }
        let system = if asks_help {
            help::system(&settings, &language)
        } else {
            system(&settings, language)?
        };
        let tools = if asks_help {
            Vec::new()
        } else {
            toolbox.definitions()
        };
        let mut messages = self.history(&toolbox, &context.join("\n\n")).await?;

        for step in 1..=MOST_STEPS {
            let last = step == MOST_STEPS;
            let request = Conversation {
                system: if last && !tools.is_empty() {
                    format!("{system}\n\n{LAST_STEP}")
                } else {
                    system.clone()
                },
                messages: recent(&messages).to_vec(),
                tools: tools.clone(),
                only_text: last,
                max_tokens: model.answer_limit(),
                temperature: model.temperature,
                top_p: model.top_p,
            };
            live.change(|parts| parts.push(json!({"type": "step-start"})));
            let calls = self
                .step(&writers.http, &model.model, request, live)
                .await?;
            if calls.is_empty() {
                break;
            }
            let results = run(&toolbox, &calls, live).await;
            messages.push(Sent::Assistant(said_in_the_last_step(&live.message())));
            messages.push(Sent::Tools(results));
        }
        if live.message().says_something() {
            Ok(())
        } else {
            Err(Error::Empty.into())
        }
    }

    /// Reads one answer of the model to its end.
    async fn step(
        &self,
        http: &reqwest::Client,
        model: &anlg_llm_client::Model,
        request: Conversation,
        live: &Live,
    ) -> Result<Vec<ToolCall>, Failure> {
        let mut turns = pin!(converse(http, model, request));
        let mut calls = Vec::new();
        while let Some(turn) = turns.next().await {
            match turn? {
                Turn::Waiting => {}
                Turn::Thought(more) => live.write("reasoning", &more),
                Turn::ThoughtOver(kept) => live.change(|parts| {
                    // Some thoughts are secret: there is only what goes back.
                    let is_thought =
                        |part: &Value| part["type"] == "reasoning" && part["state"] == "streaming";
                    if !parts.last().is_some_and(is_thought) {
                        end_writing(parts);
                        if kept.is_null() {
                            return;
                        }
                        parts.push(json!({"type": "reasoning", "text": ""}));
                    }
                    if let Some(part) = parts.last_mut() {
                        part["state"] = "done".into();
                        if !kept.is_null() {
                            part["providerMetadata"] = kept;
                        }
                    }
                }),
                Turn::Text(more) => live.write("text", &more),
                Turn::Call(call) => {
                    live.change(|parts| {
                        end_writing(parts);
                        let mut part = json!({
                            "type": format!("tool-{}", call.name),
                            "toolCallId": call.id,
                            "state": "input-available",
                            "input": call.input,
                        });
                        if !call.kept.is_null() {
                            part["callProviderMetadata"] = call.kept.clone();
                        }
                        parts.push(part);
                    });
                    calls.push(call);
                }
            }
        }
        live.change(|parts| end_writing(parts));
        Ok(calls)
    }

    /// What the questions so far were about, the current note last.
    async fn context(&self, toolbox: &Toolbox) -> anyhow::Result<Option<String>> {
        let mut seen = HashSet::new();
        let refs = self
            .messages
            .iter()
            .filter(|message| message.role == Role::User)
            .flat_map(Message::refs)
            .filter(|it| seen.insert(it.to.clone()));
        let is_current = |to: &To| match to {
            To::Session { session_id } => Some(session_id) == toolbox.current.as_ref(),
            _ => false,
        };
        let (current, others): (Vec<Ref>, Vec<Ref>) = refs.partition(|it| is_current(&it.to));
        let mut notes = Vec::new();
        let mut texts = Vec::new();
        for it in others.into_iter().chain(current) {
            match it.to {
                To::Session { session_id } if toolbox.reach.has(&session_id) => {
                    let now = (self.recording.as_ref() == Some(&session_id))
                        .then(|| chrono::Utc::now().timestamp_millis());
                    notes.extend(note_context(&self.db, &session_id, now).await?);
                }
                To::Session { .. } => {}
                To::Folder { folder_id } => {
                    texts.push(folder_context(&self.db, toolbox, &folder_id).await?);
                }
                To::Human { human_id } => texts.extend(self.person(&human_id).await?),
                To::Organization { organization_id } => {
                    let contacts = load_contacts(&self.db).await?;
                    let name = contacts.organization(&organization_id);
                    let name = name.map(|it| it.name.trim()).filter(|it| !it.is_empty());
                    texts.extend(name.map(|name| format!("Referenced organization: {name}")));
                }
            }
        }
        let notes = render_contexts(notes, toolbox.current.as_deref())?;
        let blocks: Vec<_> = notes.into_iter().chain(texts).collect();
        Ok(Some(blocks.join("\n\n")).filter(|blocks| !blocks.is_empty()))
    }

    async fn person(&self, id: &str) -> anyhow::Result<Option<String>> {
        let contacts = load_contacts(&self.db).await?;
        let Some(person) = contacts.person(id).filter(|it| !it.label().is_empty()) else {
            return Ok(None);
        };
        let mut lines = vec![format!("Referenced contact: {}", person.label())];
        let organization = contacts.organization(&person.organization_id);
        let organization = organization.map_or("", |it| it.name.trim());
        for (label, text) in [
            ("", person.job_title.trim()),
            ("Organization: ", organization),
            ("Email: ", person.email.trim()),
            ("Notes: ", person.memo.trim()),
        ] {
            if !text.is_empty() {
                lines.push(format!("{label}{text}"));
            }
        }
        Ok(Some(lines.join("\n")))
    }

    /// The conversation as the model reads it, with the context before the last
    /// question.
    async fn history(&self, toolbox: &Toolbox, context: &str) -> anyhow::Result<Vec<Sent>> {
        let last = self.messages.iter().rposition(|it| it.role == Role::User);
        let mut sent = Vec::new();
        for (index, message) in self.messages.iter().enumerate() {
            if message.role == Role::User {
                let text = message.text();
                sent.push(Sent::User {
                    text: if Some(index) == last && !context.is_empty() {
                        format!("{context}\n\n{text}")
                    } else {
                        text
                    },
                    images: Vec::new(),
                    audio: None,
                });
                continue;
            }
            let steps = message.parts.split(|part| part["type"] == "step-start");
            for step in steps.collect::<Vec<_>>() {
                let mut said = Vec::new();
                let mut results = Vec::new();
                for part in step {
                    if part["type"] == "text" {
                        let text = part["text"].as_str().unwrap_or_default();
                        if !text.is_empty() {
                            said.push(Said::Text(text.to_owned()));
                        }
                    } else if let Some(tool) = ToolPart::read(part) {
                        let (output, failed) = match tool.state {
                            Use::Done(output) => {
                                let mut output = tools::for_the_model(tool.name, output);
                                if matches!(tool.name, "search_meetings" | "search_sessions") {
                                    // What may be read can have changed since.
                                    put_what_was_found(toolbox, &mut output).await?;
                                }
                                (output, false)
                            }
                            Use::Failed(reason) => (reason.into(), true),
                            Use::Running => continue,
                        };
                        said.push(Said::Call(call_of(part, &tool)));
                        results.push(ToolResult {
                            id: tool.id.to_owned(),
                            name: tool.name.to_owned(),
                            output,
                            failed,
                        });
                    }
                }
                if !said.is_empty() {
                    sent.push(Sent::Assistant(said));
                }
                if !results.is_empty() {
                    sent.push(Sent::Tools(results));
                }
            }
        }
        Ok(sent)
    }
}

pub(super) fn last_question(messages: &[Message]) -> Option<&Message> {
    messages.iter().rfind(|it| it.role == Role::User)
}

/// The folders that searches stay in: the ones the person named, or else the
/// one that is open.
fn folders_of(question: &Message) -> Vec<String> {
    let refs = question.refs();
    let folders = |source: Source| {
        let mut folders: Vec<String> = Vec::new();
        for it in &refs {
            if let To::Folder { folder_id } = &it.to
                && it.source == source
                && !folders.contains(folder_id)
            {
                folders.push(folder_id.clone());
            }
        }
        folders
    };
    let named = folders(Source::Manual);
    if named.is_empty() {
        let mut open = folders(Source::AutoCurrent);
        open.retain(|folder| !folder.is_empty());
        open
    } else {
        named
    }
}

fn system(settings: &Settings, language: String) -> anyhow::Result<String> {
    let system = render(Template::ChatSystem(ChatSystem {
        language: Some(language),
    }))?;
    let sections = [
        system,
        GUIDANCE.to_owned(),
        skills::describe(&Skill::all(settings)),
        about_me(
            &settings.text("profile_role"),
            &settings.text("profile_about_me"),
        ),
    ];
    let sections = sections.iter().map(|section| section.trim());
    let sections: Vec<_> = sections.filter(|section| !section.is_empty()).collect();
    Ok(sections.join("\n\n"))
}

async fn folder_context(db: &Db, toolbox: &Toolbox, folder: &str) -> anyhow::Result<String> {
    let mut notes = notes_in_folder(db, folder).await?;
    let hidden = sensitive_notes(db).await?;
    notes.retain(|(note, ..)| toolbox.reach.has(note) && !hidden.contains(note));
    let label = if folder.is_empty() {
        "No folder"
    } else {
        folder
    };
    let count = notes.len();
    let mut lines = vec![
        format!(
            "Folder context: {label} ({count} {})",
            if count == 1 { "note" } else { "notes" }
        ),
        if folder.is_empty() {
            "Answer from these unfiled notes. Use get_meeting or search_meetings with the listed IDs when you need full notes or transcripts.".to_owned()
        } else {
            "Answer from notes in this folder. Use get_meeting or search_meetings with the listed IDs when you need full notes or transcripts. Use list_meetings with this folder_path to enumerate every note. Use read_folder_material with a listed material ID to read a syllabus or other folder file.".to_owned()
        },
    ];
    if !folder.is_empty() {
        let instructions = folder_instructions(db, folder).await?;
        if !instructions.trim().is_empty() {
            lines.push(format!("\nFolder instructions:\n{}", instructions.trim()));
        }
        let materials = folder_materials(db, folder).await?;
        if !materials.is_empty() {
            lines.push("\nFolder materials:".to_owned());
            let materials = materials.iter();
            lines.extend(materials.map(|it| format!("- {} [{}]", it.filename, it.id)));
        }
    }
    if notes.is_empty() {
        lines.push("\nThis folder has no notes yet.".to_owned());
        return Ok(lines.join("\n"));
    }
    lines.push(String::new());
    for (id, title, created_at) in notes.iter().take(LISTED_NOTES) {
        let title = match title.trim() {
            "" => "Untitled",
            title => title,
        };
        lines.push(format!("- {title} ({created_at}) [{id}]"));
    }
    if let Some(more) = count.checked_sub(LISTED_NOTES).filter(|more| *more > 0) {
        lines.push(if folder.is_empty() {
            format!("- and {more} more")
        } else {
            format!(
                "- and {more} more (use list_meetings with folder_path \"{folder}\" to enumerate every note)"
            )
        });
    }
    Ok(lines.join("\n"))
}

/// Adds to what a search found the meetings themselves, for the model alone.
async fn put_what_was_found(toolbox: &Toolbox, output: &mut Value) -> anyhow::Result<()> {
    let found = toolbox.read_found(output).await?;
    if let Some(output) = output.as_object_mut() {
        output.remove(READ_TEXT);
        if let Some(found) = found {
            output.insert(READ_TEXT.to_owned(), found.into());
        }
    }
    Ok(())
}

/// Runs the tools one after the other, as one can depend on what another did.
async fn run(toolbox: &Toolbox, calls: &[ToolCall], live: &Live) -> Vec<ToolResult> {
    let mut results = Vec::new();
    for call in calls {
        let mut outcome = toolbox.run(call).await;
        if call.name == "search_meetings"
            && let Ok(output) = &mut outcome
            && let Err(error) = put_what_was_found(toolbox, output).await
        {
            outcome = Err(error.to_string());
        }
        live.change(|parts| {
            let part = parts
                .iter_mut()
                .rfind(|part| part["toolCallId"] == call.id && part["state"] == "input-available");
            let Some(part) = part else { return };
            match &outcome {
                Ok(output) => {
                    part["state"] = "output-available".into();
                    part["output"] = output.clone();
                }
                Err(reason) => {
                    part["state"] = "output-error".into();
                    part["errorText"] = json!(reason);
                }
            }
        });
        let failed = outcome.is_err();
        results.push(ToolResult {
            id: call.id.clone(),
            name: call.name.clone(),
            output: match outcome {
                Ok(output) => tools::for_the_model(&call.name, &output),
                Err(reason) => reason.into(),
            },
            failed,
        });
    }
    results
}

fn call_of(part: &Value, tool: &ToolPart) -> ToolCall {
    ToolCall {
        id: tool.id.to_owned(),
        name: tool.name.to_owned(),
        input: tool.input.clone(),
        kept: part["callProviderMetadata"].clone(),
    }
}

/// What the model said since it was last asked, with its thoughts, which it
/// wants back until its answer is complete.
fn said_in_the_last_step(message: &Message) -> Vec<Said> {
    let steps = message.parts.rsplit(|part| part["type"] == "step-start");
    let parts = steps.into_iter().next().unwrap_or_default();
    let text = |part: &Value| part["text"].as_str().unwrap_or_default().to_owned();
    parts
        .iter()
        .filter_map(|part| match part["type"].as_str()? {
            "reasoning" => Some(Said::Thought {
                text: text(part),
                kept: part["providerMetadata"].clone(),
            }),
            "text" => Some(Said::Text(text(part))),
            _ => ToolPart::read(part).map(|tool| Said::Call(call_of(part, &tool))),
        })
        .collect()
}

/// The end of a long conversation, from a question on.
fn recent(messages: &[Sent]) -> &[Sent] {
    if messages.len() <= LONG {
        return messages;
    }
    let is_question = |message: &Sent| matches!(message, Sent::User { .. });
    let Some(last) = messages.iter().rposition(is_question) else {
        return messages;
    };
    let start = last.min(messages.len() - KEPT);
    let start = (start..=last).find(|index| is_question(&messages[*index]));
    &messages[start.unwrap_or(last)..]
}
