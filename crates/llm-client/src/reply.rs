use std::collections::VecDeque;

use serde_json::Value;

use crate::error::Failure;
use crate::sse::Events;
use crate::{Error, Protocol};

#[derive(Debug, PartialEq, Eq)]
pub enum Part {
    Thinking,
    Text(String),
    Done,
}

/// Reads the parts of an answer from the response, in the words of its protocol.
pub struct Reply {
    protocol: Protocol,
    response: reqwest::Response,
    events: Events,
    unread: VecDeque<String>,
    parts: VecDeque<Part>,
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
                self.parts.extend(read(self.protocol, &data, self.whole)?);
            } else if self.ended {
                return self.end();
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
    fn end(&self) -> Result<Option<Part>, Failure> {
        match self.protocol {
            Protocol::Anthropic | Protocol::OpenAiResponses => {
                Err(Error::Unreachable("the answer was cut off".into()).into())
            }
            Protocol::OpenAiChat | Protocol::Google => Ok(None),
        }
    }
}

fn read(protocol: Protocol, data: &str, whole: bool) -> Result<Vec<Part>, Failure> {
    if data == "[DONE]" {
        return Ok(vec![Part::Done]);
    }
    let event: Value =
        serde_json::from_str(data).map_err(|error| Error::Broken(error.to_string()))?;
    if !event["error"].is_null() {
        return Err(Failure::from_event(&event["error"]));
    }
    if whole && event["choices"][0]["finish_reason"] == "length" {
        return Err(Error::TooLong.into());
    }
    match protocol {
        Protocol::Anthropic => Ok(anthropic(&event)),
        Protocol::OpenAiChat => openai_chat(&event),
        Protocol::OpenAiResponses => openai_responses(&event),
        Protocol::Google => Ok(google(&event)),
    }
}

fn text(value: &Value) -> Option<Part> {
    value
        .as_str()
        .filter(|text| !text.is_empty())
        .map(|text| Part::Text(text.to_string()))
}

fn anthropic(event: &Value) -> Vec<Part> {
    let part = match event["type"].as_str() {
        Some("content_block_start") => match event["content_block"]["type"].as_str() {
            Some("text") => text(&event["content_block"]["text"]),
            _ => Some(Part::Thinking),
        },
        Some("content_block_delta") => match event["delta"]["type"].as_str() {
            Some("text_delta") => text(&event["delta"]["text"]),
            _ => Some(Part::Thinking),
        },
        Some("ping") => Some(Part::Thinking),
        Some("message_stop") => Some(Part::Done),
        _ => None,
    };
    part.into_iter().collect()
}

fn openai_chat(event: &Value) -> Result<Vec<Part>, Failure> {
    let choice = &event["choices"][0];
    if !choice["error"].is_null() {
        return Err(Failure::from_event(&choice["error"]));
    }
    let delta = &choice["delta"];
    let reasons = ["reasoning_content", "reasoning", "reasoning_details"]
        .iter()
        .any(|name| match &delta[name] {
            Value::String(text) => !text.is_empty(),
            Value::Array(details) => !details.is_empty(),
            _ => false,
        });
    let mut parts: Vec<Part> = reasons.then_some(Part::Thinking).into_iter().collect();
    match &delta["content"] {
        // Mistral's reasoning models send a list of thoughts and texts.
        Value::Array(items) => {
            parts.extend(items.iter().filter_map(|item| match item["type"].as_str() {
                Some("text") => text(&item["text"]),
                _ => Some(Part::Thinking),
            }))
        }
        content => parts.extend(text(content)),
    }
    Ok(parts)
}

fn openai_responses(event: &Value) -> Result<Vec<Part>, Failure> {
    let part = match event["type"].as_str().unwrap_or_default() {
        "error" => return Err(Failure::from_event(event)),
        "response.failed" => return Err(Failure::from_event(&event["response"]["error"])),
        "response.output_text.delta" => text(&event["delta"]),
        "response.output_item.added" if event["item"]["type"] == "reasoning" => {
            Some(Part::Thinking)
        }
        "response.completed" | "response.incomplete" => Some(Part::Done),
        kind if kind.starts_with("response.reasoning") => Some(Part::Thinking),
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
            if part["thought"] == true {
                Some(Part::Thinking)
            } else {
                text(&part["text"])
            }
        })
        .collect()
}
