use std::sync::LazyLock;

use anlg_pii::{Kind, Redactor};
use regex::Regex;
use serde_json::Value;

use crate::{Error, Request};

const LABELS_NOTE: &str = "Private values in this conversation were replaced by labels in square brackets, such as [CARD 1] or [EMAIL 2]. Where a value belongs in your answer or in a tool call, write its label exactly as given, brackets included; the user sees the real value. Never guess a value, renumber a label, or mention that values were replaced.";

/// The start of a label that the next piece of the answer may finish.
static UNFINISHED_LABEL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:\\|\\?\[(?:[a-z]{0,8}|[a-z]{1,8}[ _][a-z]{0,8})(?:[ _-]?[0-9]{0,5})\\?)\z")
        .unwrap()
});

/// The request with its private values replaced by labels, and what puts them back when there were
/// any. It runs on a thread of its own because a long transcript takes a while.
pub async fn hide(request: Request, kinds: &[Kind]) -> Result<(Request, Option<Restorer>), Error> {
    if kinds.is_empty() {
        return Ok((request, None));
    }
    let redactor = Redactor::new(kinds.iter().copied());
    tokio::task::spawn_blocking(move || replace(request, redactor))
        .await
        .ok()
        .flatten()
        .ok_or_else(|| {
            Error::Broken("the private data could not be hidden, so nothing was sent".into())
        })
}

fn replace(mut request: Request, mut redactor: Redactor) -> Option<(Request, Option<Restorer>)> {
    redactor.reserve(&request.system);
    redactor.reserve(&request.prompt);
    for text in [&mut request.system, &mut request.prompt] {
        let mut value = Value::String(std::mem::take(text));
        redactor.redact_json(&mut value);
        let Value::String(redacted) = value else {
            return None;
        };
        *text = redacted;
    }
    if redactor.replacements().is_empty() {
        return Some((request, None));
    }
    if !request.system.is_empty() {
        request.system.push_str("\n\n");
    }
    request.system.push_str(LABELS_NOTE);
    let restorer = Restorer {
        redactor,
        held: String::new(),
    };
    Some((request, Some(restorer)))
}

/// Puts the values back in streamed text, holding back a label until all of it arrived.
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
}
