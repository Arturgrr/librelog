//! What lets a model be asked, or answers in its place, when it is not a key: a subscription's
//! sign-in, which expires, and the programs that answer a whole prompt at once.

use std::collections::HashSet;
use std::fmt;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Value, json};

use crate::reply::Part;
use crate::{Conversation, Error, Message, Model, Said, Tool, ToolCall};

pub type Work<T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send>>;

#[derive(Clone)]
pub enum Through {
    SignIn(Arc<dyn SignIn>),
    Program(Arc<dyn Program>),
}

impl fmt::Debug for Through {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::SignIn(_) => "SignIn",
            Self::Program(_) => "Program",
        })
    }
}

/// The account of a subscription.
pub trait SignIn: Send + Sync {
    /// What lets the next request in, renewed if it is about to expire.
    fn access(&self) -> Work<Access>;
}

#[derive(Clone, Default, PartialEq)]
pub struct Access {
    pub token: String,
    pub headers: Vec<(&'static str, String)>,
}

/// Something on this computer that takes a text and gives its whole answer.
pub trait Program: Send + Sync {
    /// Whether it follows instructions well enough to be told how to call tools.
    fn calls_tools(&self) -> bool;
    /// What is said of a picture or a recording, which none of them take.
    fn text_only(&self) -> String;
    /// Dropping it stops the program.
    fn answer(&self, question: Question) -> Work<String>;
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Question {
    pub model: String,
    pub system: String,
    pub prompt: String,
    pub max_tokens: Option<u32>,
    pub temperature: Option<f64>,
}

/// The parts of the answer of a program to a conversation.
pub(crate) async fn ask(
    program: &dyn Program,
    model: &Model,
    conversation: &Conversation,
) -> Result<Vec<Part>, Error> {
    let tools: &[Tool] = if program.calls_tools() && !conversation.only_text {
        &conversation.tools
    } else {
        &[]
    };
    let question = question(program, model, conversation, tools).map_err(Error::Program)?;
    let answer = program.answer(question).await.map_err(Error::Program)?;
    Ok(calls(&answer, tools).unwrap_or_else(|| vec![Part::Text(answer)]))
}

fn question(
    program: &dyn Program,
    model: &Model,
    conversation: &Conversation,
    tools: &[Tool],
) -> Result<Question, String> {
    let asks = |name: &str, input: &Value| {
        if program.calls_tools() {
            json!({"tool_calls": [{"name": name, "input": input}]}).to_string()
        } else {
            format!("Tool call {name}: {input}")
        }
    };
    let result = if program.calls_tools() {
        "Result of"
    } else {
        "Tool result"
    };
    let mut turns = Vec::new();
    for message in &conversation.messages {
        let (role, text) = match message {
            Message::User {
                text,
                images,
                audio,
            } => {
                if !images.is_empty() || audio.is_some() {
                    return Err(program.text_only());
                }
                ("USER", text.clone())
            }
            Message::Assistant(said) => {
                let said = said.iter().filter_map(|said| match said {
                    Said::Text(text) => Some(text.clone()),
                    Said::Call(call) => Some(asks(&call.name, &call.input)),
                    Said::Thought { .. } => None,
                });
                ("ASSISTANT", said.collect::<Vec<_>>().join("\n"))
            }
            Message::Tools(results) => {
                let results = results
                    .iter()
                    .map(|it| format!("{result} {}: {}", it.name, it.output));
                ("TOOL", results.collect::<Vec<_>>().join("\n"))
            }
        };
        if !text.is_empty() {
            turns.push((role, text));
        }
    }
    let prompt = match &mut *turns {
        [("USER", text)] => std::mem::take(text),
        turns => {
            let turns = turns.iter().map(|(role, text)| format!("{role}:\n{text}"));
            turns.collect::<Vec<_>>().join("\n\n")
        }
    };
    let mut system = conversation.system.clone();
    if !tools.is_empty() {
        if !system.is_empty() {
            system.push_str("\n\n");
        }
        system.push_str("You can call these tools, and no others:\n");
        for tool in tools {
            let tool = json!({
                "name": tool.name,
                "description": tool.description,
                "input_schema": tool.input,
            });
            system.push_str(&format!("{tool}\n"));
        }
        system.push_str(r#"To call tools, reply with only this JSON and nothing else: {"tool_calls":[{"name":"<tool>","input":{}}]}. The results arrive in the next message. Otherwise reply normally."#);
    }
    Ok(Question {
        model: model.model.clone(),
        system,
        prompt,
        max_tokens: conversation.max_tokens,
        temperature: conversation.temperature,
    })
}

/// The calls that an answer is, when it is nothing else.
fn calls(answer: &str, tools: &[Tool]) -> Option<Vec<Part>> {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let names: HashSet<_> = tools.iter().map(|tool| &*tool.name).collect();
    let text = without_fence(answer);
    if names.is_empty() || !text.starts_with('{') {
        return None;
    }
    let answer: Value = serde_json::from_str(text).ok()?;
    let calls = answer["tool_calls"].as_array()?;
    let calls = calls.iter().map(|call| {
        let name = call["name"].as_str().filter(|name| names.contains(name))?;
        Some(Part::Call(ToolCall {
            id: format!("call-{}", LAST.fetch_add(1, Ordering::Relaxed)),
            name: name.to_owned(),
            input: call.get("input").cloned().unwrap_or_else(|| json!({})),
            kept: Value::Null,
        }))
    });
    calls
        .collect::<Option<Vec<_>>>()
        .filter(|calls| !calls.is_empty())
}

fn without_fence(text: &str) -> &str {
    let text = text.trim();
    let inside = text
        .strip_prefix("```")
        .and_then(|rest| rest.strip_suffix("```"));
    match inside.and_then(|inside| inside.split_once('\n')) {
        Some((kind, inside)) if matches!(kind.trim(), "" | "json") => inside.trim(),
        _ => text,
    }
}
