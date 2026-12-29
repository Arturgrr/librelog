mod library;
mod material;
mod meetings;
mod others;
mod search;
mod writing;

use std::{
    collections::HashSet,
    sync::{Arc, LazyLock},
};

use anlg_db_core::Db;
use anlg_fs_sync_core::FsSyncCore;
use anlg_llm_client::{Tool, ToolCall};
use futures::channel::{mpsc, oneshot};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};

use super::{
    scope::{QuestionScope, Reach},
    servers::{Offered, Servers},
};
use crate::{
    meaning::SemanticIndex,
    store::{Proposal, notes_in_folder, sensitive_notes},
};

pub use others::{Editable, editable};
pub use search::{note_context, render_contexts};

#[derive(Deserialize)]
struct Definition {
    name: String,
    description: String,
    input: Value,
}

/// The tools with their schemas, as the current app describes them.
static DEFINITIONS: LazyLock<Vec<Definition>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("definitions.json")).expect("the tools of the assistant")
});

/// The ones that only read, and read only the meetings of the question.
const WITHIN_A_SCOPE: &[&str] = &[
    "list_meetings",
    "get_meeting",
    "get_meeting_transcript",
    "get_recurring_meeting_history",
    "review_meetings",
    "search_meeting_content",
    "find_related_meetings",
    "search_meetings",
    "semantic_search",
    "draft_email",
    "draft_calendar_event",
];

fn definitions(limited: bool) -> Vec<Tool> {
    DEFINITIONS
        .iter()
        .filter(|tool| !limited || WITHIN_A_SCOPE.contains(&&*tool.name))
        .map(|tool| Tool {
            name: tool.name.clone(),
            description: tool.description.clone(),
            input: tool.input.clone(),
        })
        .collect()
}

/// What a tool needs from the app and the person.
#[derive(Debug)]
pub enum Question {
    /// May this text take the place of the other one?
    Edit(Proposal),
    Setting {
        call: String,
        key: String,
        value: Value,
    },
    /// May this tool of an MCP server run?
    Server {
        call: String,
        server: String,
        tool: String,
    },
    /// Is this note being recorded or transcribed?
    IsBusy(String),
}

pub type Asked = (Question, oneshot::Sender<bool>);

/// The tools, for one question.
pub struct Toolbox {
    pub db: Arc<Db>,
    pub files: Arc<FsSyncCore>,
    pub reach: Reach,
    /// The note that goes with the question as the current one.
    pub current: Option<String>,
    /// The folders that searches stay in.
    pub folders: Vec<String>,
    /// The summary on screen, with its note.
    pub summary: Option<(String, String)>,
    /// When the model was given the note, in milliseconds.
    pub started_at: i64,
    pub desk: mpsc::UnboundedSender<Asked>,
    /// Where it was installed.
    pub meaning: Option<SemanticIndex>,
    pub servers: Servers,
    /// The tools of the MCP servers.
    pub offered: Vec<Offered>,
}

type Outcome = Result<Value, String>;

/// What went wrong, in a word that the model can use.
fn failed(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn input<T: DeserializeOwned>(call: &ToolCall) -> Result<T, String> {
    let input = if call.input.is_null() {
        json!({})
    } else {
        call.input.clone()
    };
    serde_json::from_value(input)
        .map_err(|error| format!("Invalid input for tool {}: {error}", call.name))
}

fn error(message: &str) -> Value {
    json!({"status": "error", "message": message})
}

impl Toolbox {
    pub fn definitions(&self) -> Vec<Tool> {
        let mut tools = definitions(self.reach.is_limited());
        tools.extend(self.offered.iter().map(Offered::definition));
        tools
    }

    async fn run_of_a_server(&self, call: &ToolCall, tool: &Offered) -> Outcome {
        let question = || Question::Server {
            call: call.id.clone(),
            server: tool.server_name().to_owned(),
            tool: tool.title().to_owned(),
        };
        if tool.asks() && !self.ask(question()).await {
            return Ok(json!({
                "status": "declined",
                "message": "The user declined this call. Don't retry it unless they ask.",
            }));
        }
        self.servers.call(&self.db, tool, &call.input).await
    }

    /// Runs a tool that the model asked for.
    pub async fn run(&self, call: &ToolCall) -> Outcome {
        if self.reach.is_limited() && !WITHIN_A_SCOPE.contains(&&*call.name) {
            return Err(format!("There is no tool {} in this question.", call.name));
        }
        match &*call.name {
            "list_folders" => self.list_folders(input(call)?).await,
            "create_folder" => self.create_folder(input(call)?).await,
            "move_meetings_to_folder" => self.move_to_folder(input(call)?).await,
            "list_meetings" => self.list_meetings(input(call)?).await,
            "get_meeting" => self.get_meeting(input(call)?).await,
            "get_meeting_transcript" => self.get_transcript(input(call)?).await,
            "get_recurring_meeting_history" => self.get_history(input(call)?).await,
            "review_meetings" => self.review(input(call)?).await,
            "search_meeting_content" => self.search_content(input(call)?).await,
            "find_related_meetings" => self.find_related(input(call)?).await,
            "search_meetings" => self.search_meetings(input(call)?).await,
            "semantic_search" => self.search_by_meaning(input(call)?).await,
            "read_folder_material" => self.read_material(input(call)?).await,
            "search_contacts" => self.search_contacts(input(call)?).await,
            "search_knowledge_base" => self.search_knowledge(input(call)?).await,
            "search_dictations" => self.search_dictations(input(call)?).await,
            "edit_memo" => self.edit_memo(&call.id, input(call)?).await,
            "edit_summary" => self.edit_summary(&call.id, input(call)?).await,
            "apply_session_correction" => self.correct(input(call)?).await,
            "move_meeting_contents" => self.move_contents(input(call)?).await,
            "rename_meeting" => self.rename_meeting(input(call)?).await,
            "add_dictionary_terms" => self.add_terms(input(call)?).await,
            "add_replacement" => self.add_replacement(input(call)?).await,
            "get_settings" => self.get_settings().await,
            "change_setting" => self.change_setting(&call.id, input(call)?).await,
            "load_skill" => self.load_skill(input(call)?).await,
            "draft_email" => Ok(others::check_email(input(call)?)),
            "draft_calendar_event" => Ok(others::check_event(&call.input)),
            name => match self.offered.iter().find(|tool| tool.name() == name) {
                Some(tool) => self.run_of_a_server(call, tool).await,
                None => Err(format!("There is no tool {name}.")),
            },
        }
    }

    /// Waits for the app or the person to say yes. No when nobody is there.
    async fn ask(&self, question: Question) -> bool {
        let (reply, answer) = oneshot::channel();
        self.desk.unbounded_send((question, reply)).is_ok() && answer.await.unwrap_or(false)
    }

    /// The note a tool is for, when it may be read.
    fn note(&self, named: Option<String>) -> Result<Option<String>, &'static str> {
        let note = named
            .filter(|note| !note.trim().is_empty())
            .or_else(|| self.current.clone());
        match note.as_deref().and_then(|note| self.reach.refusal(note)) {
            Some(refusal) => Err(refusal),
            None => Ok(note),
        }
    }

    /// The notes of the folders that searches stay in, when they do.
    async fn notes_of_folders(&self) -> Result<Option<Vec<String>>, String> {
        if self.folders.is_empty() {
            return Ok(None);
        }
        let mut notes: Vec<String> = Vec::new();
        for folder in &self.folders {
            for (id, ..) in notes_in_folder(&self.db, folder).await.map_err(failed)? {
                if !notes.contains(&id) {
                    notes.push(id);
                }
            }
        }
        Ok(Some(notes))
    }

    /// Every note a search may open, the newest first.
    async fn searchable(&self) -> Result<Vec<String>, String> {
        let hidden: HashSet<String> = sensitive_notes(&self.db).await.map_err(failed)?;
        let notes: Vec<String> = sqlx::query_scalar(
            "SELECT id FROM sessions WHERE deleted_at IS NULL
             ORDER BY COALESCE(NULLIF(started_at, ''), created_at) DESC, id",
        )
        .fetch_all(self.db.pool())
        .await
        .map_err(failed)?;
        Ok(notes
            .into_iter()
            .filter(|note| !hidden.contains(note) && self.reach.has(note))
            .collect())
    }

    fn filtered(&self, output: impl serde::Serialize) -> Outcome {
        let mut output = serde_json::to_value(output).map_err(failed)?;
        if let Some(output) = output.as_object_mut() {
            self.reach.filter(output, None);
        }
        Ok(output)
    }
}

/// What the model is sent of an output, which the person can see whole.
pub fn for_the_model(name: &str, output: &Value) -> Value {
    let mut output = output.clone();
    if name == "move_meetings_to_folder"
        && let Some(results) = output.get_mut("results").and_then(Value::as_array_mut)
    {
        results.retain(|result| result["status"] == "error");
    }
    output
}

/// Reads the scope from the metadata of a question.
pub fn scope_of(metadata: &Value) -> Option<QuestionScope> {
    let scope = Deserialize::deserialize(&metadata["questionScope"]).ok()?;
    Some(scope).filter(|scope: &QuestionScope| !scope.is_empty())
}

fn object(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(object) => object,
        _ => Map::new(),
    }
}

#[cfg(test)]
mod tests;
