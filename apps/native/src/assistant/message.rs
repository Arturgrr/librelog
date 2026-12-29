use std::borrow::Cow;

use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
}

impl Role {
    pub fn name(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Assistant => "assistant",
        }
    }

    pub fn read(name: &str) -> Option<Self> {
        match name {
            "user" => Some(Self::User),
            "assistant" => Some(Self::Assistant),
            _ => None,
        }
    }
}

/// What a tool read for the model alone: too long to keep, and read again when
/// the conversation goes on.
pub const READ_TEXT: &str = "contextText";

/// A message of a conversation, with its parts in the words of the AI SDK that
/// the current app keeps them in.
#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub id: String,
    pub role: Role,
    pub parts: Vec<Value>,
    pub metadata: Value,
}

/// How one use of a tool went.
#[derive(Clone, Debug, PartialEq)]
pub enum Use<'a> {
    Running,
    Done(&'a Value),
    Failed(&'a str),
}

/// One use of a tool, in a part of a message.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolPart<'a> {
    pub name: &'a str,
    pub id: &'a str,
    pub input: &'a Value,
    pub state: Use<'a>,
}

impl<'a> ToolPart<'a> {
    pub fn read(part: &'a Value) -> Option<Self> {
        let kind = part["type"].as_str()?;
        let name = match kind.strip_prefix("tool-") {
            Some(name) => name,
            None if kind == "dynamic-tool" => part["toolName"].as_str()?,
            None => return None,
        };
        Some(Self {
            name,
            id: part["toolCallId"].as_str().unwrap_or_default(),
            input: &part["input"],
            state: match part["state"].as_str() {
                Some("output-available") => Use::Done(&part["output"]),
                Some("output-error") => Use::Failed(part["errorText"].as_str().unwrap_or_default()),
                _ => Use::Running,
            },
        })
    }
}

impl Message {
    pub fn text(&self) -> String {
        texts(&self.parts).collect()
    }

    pub fn created_at(&self) -> String {
        self.time().to_rfc3339_opts(SecondsFormat::Millis, true)
    }

    pub fn time(&self) -> DateTime<Utc> {
        self.metadata["createdAt"]
            .as_i64()
            .and_then(DateTime::from_timestamp_millis)
            .unwrap_or_else(Utc::now)
    }

    /// Whether there is anything to show in it.
    pub fn says_something(&self) -> bool {
        self.parts.iter().any(|part| match part["type"].as_str() {
            None | Some("step-start") => false,
            Some("text" | "reasoning") => part["text"]
                .as_str()
                .is_some_and(|text| !text.trim().is_empty()),
            Some(_) => true,
        })
    }

    pub fn without_what_tools_read(mut self) -> Self {
        for part in &mut self.parts {
            if let Some(output) = part.get_mut("output").and_then(Value::as_object_mut) {
                output.remove(READ_TEXT);
            }
        }
        self
    }

    pub fn refs(&self) -> Vec<Ref> {
        let refs = self.metadata["contextRefs"].as_array();
        refs.into_iter()
            .flatten()
            .filter_map(|it| Ref::deserialize(it).ok())
            .collect()
    }
}

pub fn texts(parts: &[Value]) -> impl Iterator<Item = Cow<'_, str>> {
    parts
        .iter()
        .filter(|part| part["type"] == "text")
        .filter_map(|part| part["text"].as_str().map(Cow::Borrowed))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Source {
    Tool,
    #[default]
    Manual,
    /// It was on screen when the question was asked.
    AutoCurrent,
}

/// Something of the library that goes with a question.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ref {
    pub key: String,
    #[serde(default)]
    pub source: Source,
    #[serde(flatten)]
    pub to: To,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
pub enum To {
    Session { session_id: String },
    Human { human_id: String },
    Organization { organization_id: String },
    Folder { folder_id: String },
}

impl To {
    fn parts(&self) -> (&'static str, &str) {
        match self {
            Self::Session { session_id } => ("session", session_id),
            Self::Human { human_id } => ("human", human_id),
            Self::Organization { organization_id } => ("organization", organization_id),
            Self::Folder { folder_id } => ("folder", folder_id),
        }
    }

    /// As a mention in the question.
    pub fn mentioned(self) -> Ref {
        let (kind, id) = self.parts();
        Ref {
            key: format!("{kind}:manual:{id}"),
            source: Source::Manual,
            to: self,
        }
    }

    pub fn on_screen(self) -> Ref {
        let (kind, id) = self.parts();
        Ref {
            key: format!("{kind}:auto:{id}"),
            source: Source::AutoCurrent,
            to: self,
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_refs_of_the_current_app_are_read_and_written() {
        let stored = json!([
            {"kind": "session", "key": "session:auto:n1", "source": "auto-current", "sessionId": "n1"},
            {"kind": "folder", "key": "folder:manual:a/b", "source": "manual", "folderId": "a/b"},
            {"kind": "device", "key": "device"},
        ]);
        let message = Message {
            id: "m".into(),
            role: Role::User,
            parts: Vec::new(),
            metadata: json!({"contextRefs": stored}),
        };
        let refs = message.refs();
        let session_id = "n1".into();
        let folder_id = "a/b".into();
        assert_eq!(
            refs,
            [
                To::Session { session_id }.on_screen(),
                To::Folder { folder_id }.mentioned(),
            ]
        );
        assert_eq!(json!(refs)[0], stored[0]);
        assert_eq!(json!(refs)[1], stored[1]);
    }
}
