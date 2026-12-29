use serde_json::Value;

use crate::{Audio, Image, Request};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Conversation {
    pub system: String,
    pub messages: Vec<Message>,
    pub tools: Vec<Tool>,
    /// The tools of the conversation stay known but none may be called.
    pub only_text: bool,
    pub max_tokens: Option<u32>,
    pub temperature: Option<f64>,
    pub top_p: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    User {
        text: String,
        images: Vec<Image>,
        audio: Option<Audio>,
    },
    Assistant(Vec<Said>),
    Tools(Vec<ToolResult>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Said {
    /// Sent only to the provider that `kept` is from: the others refuse it.
    Thought {
        text: String,
        kept: Value,
    },
    Text(String),
    Call(ToolCall),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    /// A text when what the model wrote is not JSON.
    pub input: Value,
    /// What the provider wants back with it, by the provider's name, or null.
    pub kept: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolResult {
    pub id: String,
    pub name: String,
    pub output: Value,
    pub failed: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tool {
    pub name: String,
    pub description: String,
    /// The JSON schema of its input, an object.
    pub input: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Turn {
    /// It is alive but has nothing to show.
    Waiting,
    Thought(String),
    /// Ends a thought, with what the provider wants back with it, by the provider's name.
    ThoughtOver(Value),
    Text(String),
    Call(ToolCall),
}

impl From<Request> for Conversation {
    fn from(request: Request) -> Self {
        Self {
            system: request.system,
            messages: vec![Message::User {
                text: request.prompt,
                images: request.images,
                audio: request.audio,
            }],
            max_tokens: request.max_tokens,
            temperature: request.temperature,
            top_p: request.top_p,
            ..Self::default()
        }
    }
}
