use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Value, json};

use crate::error::Failure;
use crate::sse::Events;
use crate::{Error, Protocol, ToolCall};

#[derive(Debug, PartialEq)]
pub enum Part {
    Waiting,
    Thought(String),
    ThoughtOver(Value),
    Text(String),
    Call(ToolCall),
    Done,
}

/// Reads the parts of an answer from the response, in the words of its protocol.
pub struct Reply {
    protocol: Protocol,
    response: reqwest::Response,
    events: Events,
    unread: VecDeque<String>,
    parts: VecDeque<Part>,
    unfinished: Unfinished,
    ended: bool,
    /// An answer that stops for its length lacks the rest.
    whole: bool,
}

impl Reply {
    pub fn new(protocol: Protocol, response: reqwest::Response, whole: bool) -> Self {
        Self {
            protocol,
            response,
            events: Events::default(),
            unread: VecDeque::new(),
            parts: VecDeque::new(),
            unfinished: Unfinished::default(),
            ended: false,
            whole,
        }
    }

    pub async fn next(&mut self) -> Result<Option<Part>, Failure> {
        loop {
            if let Some(part) = self.parts.pop_front() {
                return Ok((part != Part::Done).then_some(part));
            }
            if let Some(data) = self.unread.pop_front() {
                let parts = self.read(&data)?;
                self.parts.extend(parts);
            } else if self.ended {
                self.end()?;
            } else {
                self.receive().await?;
            }
        }
    }

    async fn receive(&mut self) -> Result<(), Failure> {
        let events = match self.response.chunk().await? {
            Some(bytes) => self
                .events
                .push(&bytes)
                .map_err(|_| Error::Broken("an event of the answer is too large".into()))?,
            None => {
                self.ended = true;
                self.events.finish()
            }
        };
        self.unread.extend(events);
        Ok(())
    }

    /// These two always say when an answer is complete; other servers may just stop.
    fn end(&mut self) -> Result<(), Failure> {
        match self.protocol {
            Protocol::Anthropic | Protocol::OpenAiResponses => {
                Err(Error::Unreachable("the answer was cut off".into()).into())
            }
            Protocol::OpenAiChat | Protocol::Google => {
                self.parts.extend(self.unfinished.finish());
                self.parts.push_back(Part::Done);
                Ok(())
            }
        }
    }

    fn read(&mut self, data: &str) -> Result<Vec<Part>, Failure> {
        if data == "[DONE]" {
            let mut parts = self.unfinished.finish();
            parts.push(Part::Done);
            return Ok(parts);
        }
        let event: Value =
            serde_json::from_str(data).map_err(|error| Error::Broken(error.to_string()))?;
        if !event["error"].is_null() {
            return Err(Failure::from_event(&event["error"]));
        }
        if self.whole && event["choices"][0]["finish_reason"] == "length" {
            return Err(Error::TooLong.into());
        }
        match self.protocol {
            Protocol::Anthropic => Ok(anthropic(&event, &mut self.unfinished)),
            Protocol::OpenAiChat => openai_chat(&event, &mut self.unfinished),
            Protocol::OpenAiResponses => openai_responses(&event),
            Protocol::Google => Ok(google(&event)),
        }
    }
}

/// What came in pieces so far.
#[derive(Default)]
struct Unfinished {
    calls: Vec<Pieces>,
    /// What the provider wants back with the thought, by the provider's name.
    thought: Value,
}

struct Pieces {
    index: Option<u64>,
    id: String,
    name: String,
    input: String,
}

impl Unfinished {
    fn finish(&mut self) -> Vec<Part> {
        let mut parts = Vec::new();
        if !self.thought.is_null() {
            parts.push(Part::ThoughtOver(self.thought.take()));
        }
        parts.extend(
            std::mem::take(&mut self.calls)
                .into_iter()
                .map(|call| Part::Call(call.whole())),
        );
        parts
    }
}

/// A name for a call that came without one, unlike those of the turns before it.
fn new_id() -> String {
    static CALLS: AtomicU64 = AtomicU64::new(0);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |now| now.as_millis());
    format!("call_{now:x}_{:x}", CALLS.fetch_add(1, Ordering::Relaxed))
}

impl Pieces {
    fn whole(self) -> ToolCall {
        ToolCall {
            input: input(self.input),
            id: self.id,
            name: self.name,
            kept: Value::Null,
        }
    }
}

fn input(text: String) -> Value {
    if text.trim().is_empty() {
        return json!({});
    }
    serde_json::from_str(&text).unwrap_or(Value::String(text))
}

fn some(value: &Value) -> Option<&str> {
    value.as_str().filter(|text| !text.is_empty())
}

fn text(value: &Value) -> Option<Part> {
    some(value).map(|text| Part::Text(text.to_string()))
}

fn thought(value: &Value) -> Part {
    some(value).map_or(Part::Waiting, |text| Part::Thought(text.to_string()))
}

fn anthropic(event: &Value, unfinished: &mut Unfinished) -> Vec<Part> {
    let part = match event["type"].as_str() {
        Some("content_block_start") => {
            let block = &event["content_block"];
            match block["type"].as_str() {
                Some("text") => text(&block["text"]),
                Some("tool_use") => {
                    unfinished.calls.push(Pieces {
                        index: event["index"].as_u64(),
                        id: some(&block["id"]).unwrap_or_default().to_string(),
                        name: some(&block["name"]).unwrap_or_default().to_string(),
                        input: String::new(),
                    });
                    Some(Part::Waiting)
                }
                Some("redacted_thinking") => {
                    unfinished.thought = json!({"anthropic": {"redactedData": block["data"]}});
                    Some(Part::Waiting)
                }
                _ => Some(Part::Waiting),
            }
        }
        Some("content_block_delta") => {
            let delta = &event["delta"];
            match delta["type"].as_str() {
                Some("text_delta") => text(&delta["text"]),
                Some("thinking_delta") => Some(thought(&delta["thinking"])),
                Some("signature_delta") => {
                    unfinished.thought = json!({"anthropic": {"signature": delta["signature"]}});
                    Some(Part::Waiting)
                }
                Some("input_json_delta") => {
                    if let (Some(call), Some(more)) =
                        (unfinished.calls.last_mut(), some(&delta["partial_json"]))
                    {
                        call.input.push_str(more);
                    }
                    Some(Part::Waiting)
                }
                _ => Some(Part::Waiting),
            }
        }
        Some("content_block_stop") => return unfinished.finish(),
        Some("ping") => Some(Part::Waiting),
        Some("message_stop") => Some(Part::Done),
        _ => None,
    };
    part.into_iter().collect()
}

fn openai_chat(event: &Value, unfinished: &mut Unfinished) -> Result<Vec<Part>, Failure> {
    let choice = &event["choices"][0];
    if !choice["error"].is_null() {
        return Err(Failure::from_event(&choice["error"]));
    }
    let delta = &choice["delta"];
    let mut parts = Vec::new();
    let details = delta["reasoning_details"]
        .as_array()
        .filter(|details| !details.is_empty());
    if let Some(details) = details {
        match &mut unfinished.thought["openrouter"]["reasoning_details"] {
            Value::Array(kept) => kept.extend(details.iter().cloned()),
            kept => *kept = json!(details),
        }
    }
    let field = ["reasoning_content", "reasoning"]
        .into_iter()
        .find(|field| some(&delta[field]).is_some());
    if let Some(field) = field {
        parts.push(thought(&delta[field]));
        if unfinished.thought.is_null() {
            unfinished.thought = json!({"openaiCompatible": {"field": field}});
        }
    } else if details.is_some() {
        parts.push(Part::Waiting);
    }
    match &delta["content"] {
        // Mistral's reasoning models send a list of thoughts and texts.
        Value::Array(items) => {
            parts.extend(items.iter().filter_map(|item| match item["type"].as_str() {
                Some("text") => text(&item["text"]),
                _ => Some(thought(&item["thinking"][0]["text"])),
            }))
        }
        content => parts.extend(text(content)),
    }
    for piece in delta["tool_calls"].as_array().into_iter().flatten() {
        let index = piece["index"].as_u64();
        let id = some(&piece["id"]);
        let known = match index {
            Some(_) => unfinished.calls.iter().position(|call| call.index == index),
            // Without a number, only a name begins another call.
            None if piece["function"]["name"].is_string() => None,
            None => unfinished.calls.len().checked_sub(1),
        };
        let at = known.unwrap_or_else(|| {
            let id = id.map_or_else(new_id, str::to_string);
            unfinished.calls.push(Pieces {
                index,
                id,
                name: String::new(),
                input: String::new(),
            });
            unfinished.calls.len() - 1
        });
        let call = &mut unfinished.calls[at];
        if call.name.is_empty() {
            call.name = some(&piece["function"]["name"])
                .unwrap_or_default()
                .to_string();
        }
        match &piece["function"]["arguments"] {
            Value::String(more) => call.input.push_str(more),
            Value::Null => {}
            whole => call.input = whole.to_string(),
        }
        parts.push(Part::Waiting);
    }
    Ok(parts)
}

fn openai_responses(event: &Value) -> Result<Vec<Part>, Failure> {
    let item = &event["item"];
    let part = match event["type"].as_str().unwrap_or_default() {
        "error" => return Err(Failure::from_event(event)),
        "response.failed" => return Err(Failure::from_event(&event["response"]["error"])),
        "response.output_text.delta" => text(&event["delta"]),
        "response.reasoning_summary_text.delta" => Some(thought(&event["delta"])),
        "response.output_item.done" if item["type"] == "reasoning" => {
            Some(Part::ThoughtOver(json!({"openai": {
                "itemId": item["id"],
                "reasoningEncryptedContent": item["encrypted_content"],
            }})))
        }
        "response.output_item.done" if item["type"] == "function_call" => {
            let field = |name: &str| some(&item[name]).unwrap_or_default().to_string();
            Some(Part::Call(ToolCall {
                id: field("call_id"),
                name: field("name"),
                input: input(field("arguments")),
                kept: Value::Null,
            }))
        }
        "response.output_item.added" if item["type"] != "message" => Some(Part::Waiting),
        "response.completed" | "response.incomplete" => Some(Part::Done),
        "response.function_call_arguments.delta" => Some(Part::Waiting),
        kind if kind.starts_with("response.reasoning") => Some(Part::Waiting),
        _ => None,
    };
    Ok(part.into_iter().collect())
}

fn google(event: &Value) -> Vec<Part> {
    let parts = event["candidates"][0]["content"]["parts"].as_array();
    parts
        .into_iter()
        .flatten()
        .filter_map(|part| {
            let call = &part["functionCall"];
            if part["thought"] == true {
                Some(thought(&part["text"]))
            } else if call.is_object() {
                let kept = match &part["thoughtSignature"] {
                    Value::Null => Value::Null,
                    signature => json!({"google": {"thoughtSignature": signature}}),
                };
                Some(Part::Call(ToolCall {
                    id: some(&call["id"]).map_or_else(new_id, str::to_string),
                    name: some(&call["name"]).unwrap_or_default().to_string(),
                    input: match &call["args"] {
                        Value::Null => json!({}),
                        args => args.clone(),
                    },
                    kept,
                }))
            } else {
                text(&part["text"])
            }
        })
        .collect()
}
