use std::sync::LazyLock;

use anlg_pii::{Kind, Redactor};
use regex::Regex;
use serde_json::Value;

use crate::{Conversation, Error, Message, Said};

const LABELS_NOTE: &str = "Private values in this conversation were replaced by labels in square brackets, such as [CARD 1] or [EMAIL 2]. Where a value belongs in your answer or in a tool call, write its label exactly as given, brackets included; the user sees the real value. Never guess a value, renumber a label, or mention that values were replaced.";

/// The start of a label that the next piece of the answer may finish.
static UNFINISHED_LABEL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:\\|\\?\[(?:[a-z]{0,8}|[a-z]{1,8}[ _][a-z]{0,8})(?:[ _-]?[0-9]{0,5})\\?)\z")
        .unwrap()
});

/// The conversation with its private values replaced by labels, and what puts them back when there were
/// any. It runs on a thread of its own because a long transcript takes a while.
pub async fn hide(
    conversation: Conversation,
    kinds: &[Kind],
) -> Result<(Conversation, Option<Restorer>), Error> {
    if kinds.is_empty() {
        return Ok((conversation, None));
    }
    let redactor = Redactor::new(kinds.iter().copied());
    tokio::task::spawn_blocking(move || replace(conversation, redactor))
        .await
        .ok()
        .flatten()
        .ok_or_else(|| {
            Error::Broken("the private data could not be hidden, so nothing was sent".into())
        })
}

fn replace(
    mut conversation: Conversation,
    mut redactor: Redactor,
) -> Option<(Conversation, Option<Restorer>)> {
    each_text(&mut conversation, &mut |text| {
        match text {
            Sent::Text(text) => redactor.reserve(text),
            Sent::Json(value) => redactor.reserve(&value.to_string()),
        }
        Some(())
    })?;
    each_text(&mut conversation, &mut |text| {
        match text {
            Sent::Text(text) => {
                let mut value = Value::String(std::mem::take(text));
                redactor.redact_json(&mut value);
                let Value::String(redacted) = value else {
                    return None;
                };
                *text = redacted;
            }
            Sent::Json(value) => redactor.redact_json(value),
        }
        Some(())
    })?;
    if redactor.replacements().is_empty() {
        return Some((conversation, None));
    }
    if !conversation.system.is_empty() {
        conversation.system.push_str("\n\n");
    }
    conversation.system.push_str(LABELS_NOTE);
    let restorer = Restorer {
        redactor,
        held: String::new(),
    };
    Some((conversation, Some(restorer)))
}

enum Sent<'a> {
    Text(&'a mut String),
    Json(&'a mut Value),
}

/// Everything the user or a tool wrote, in the order it is sent. A value keeps its label for as
/// long as the conversation only grows.
fn each_text(
    conversation: &mut Conversation,
    visit: &mut impl FnMut(Sent) -> Option<()>,
) -> Option<()> {
    visit(Sent::Text(&mut conversation.system))?;
    for message in &mut conversation.messages {
        match message {
            Message::User { text, .. } => visit(Sent::Text(text))?,
            Message::Assistant(said) => {
                for said in said {
                    match said {
                        Said::Thought { text, .. } | Said::Text(text) => visit(Sent::Text(text))?,
                        Said::Call(call) => visit(Sent::Json(&mut call.input))?,
                    }
                }
            }
            Message::Tools(results) => {
                for result in results {
                    visit(Sent::Json(&mut result.output))?;
                }
            }
        }
    }
    Some(())
}

/// Puts the values back in streamed text, holding back a label until all of it arrived.
#[derive(Clone)]
pub struct Restorer {
    redactor: Redactor,
    held: String,
}

impl Restorer {
    pub fn push(&mut self, text: &str) -> String {
        self.held.push_str(text);
        let cut = UNFINISHED_LABEL
            .find(&self.held)
            .map_or(self.held.len(), |label| label.start());
        let rest = self.held.split_off(cut);
        let whole = std::mem::replace(&mut self.held, rest);
        self.redactor.restore(&whole)
    }

    pub fn finish(&mut self) -> String {
        self.redactor.restore(&std::mem::take(&mut self.held))
    }

    pub fn restore_json(&self, value: &mut Value) {
        self.redactor.restore_json(value);
    }
}
