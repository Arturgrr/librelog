use std::time::Duration;

use reqwest::header::HeaderMap;
use serde_json::Value;

const MAX_ERROR_BODY_BYTES: usize = 64 * 1024;
const MAX_MESSAGE_CHARS: usize = 500;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("the API key was not accepted")]
    Key,
    #[error("the limit or the credit of this account was reached")]
    Limit,
    #[error("the model is overloaded")]
    Busy,
    #[error("the text is too long for this model")]
    TooLong,
    #[error("could not reach the model: {0}")]
    Unreachable(String),
    #[error("the model refused the request ({status}): {message}")]
    Refused { status: u16, message: String },
    #[error("the model answered nothing")]
    Empty,
    #[error("the model's answer could not be used: {0}")]
    Broken(String),
    /// The subscription's sign-in could not be renewed.
    #[error("{0}")]
    SignIn(String),
    /// What the program that answers for the model said went wrong.
    #[error("{0}")]
    Program(String),
}

impl Error {
    /// Whether the same request may work later.
    pub fn is_retryable(&self) -> bool {
        match self {
            Self::Limit | Self::Busy | Self::Unreachable(_) => true,
            Self::Refused { status, .. } => matches!(status, 408 | 409 | 500..),
            Self::Key
            | Self::TooLong
            | Self::Empty
            | Self::Broken(_)
            | Self::SignIn(_)
            | Self::Program(_) => false,
        }
    }
}

/// An error with what decides whether to ask again right away.
#[derive(Debug)]
pub(crate) struct Failure {
    pub error: Error,
    pub again: bool,
    pub wait: Option<Duration>,
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self {
            again: error.is_retryable(),
            error,
            wait: None,
        }
    }
}

impl From<reqwest::Error> for Failure {
    fn from(error: reqwest::Error) -> Self {
        let sendable = !error.is_builder();
        let error = error.without_url();
        let mut message = error.to_string();
        let mut source = std::error::Error::source(&error);
        while let Some(cause) = source {
            message = format!("{message}: {cause}");
            source = cause.source();
        }
        Self {
            error: Error::Unreachable(message),
            again: sendable,
            wait: None,
        }
    }
}

impl Failure {
    pub async fn from_response(mut response: reqwest::Response) -> Self {
        let status = response.status().as_u16();
        let wait = asked_wait(response.headers());
        let mut body = Vec::new();
        while body.len() < MAX_ERROR_BODY_BYTES
            && let Ok(Some(chunk)) = response.chunk().await
        {
            let room = MAX_ERROR_BODY_BYTES - body.len();
            body.extend_from_slice(&chunk[..room.min(chunk.len())]);
        }
        let body = String::from_utf8_lossy(&body);
        Self {
            wait,
            ..Self::from_status(status, &body)
        }
    }

    /// From an error object that came inside the stream, after a 200.
    pub fn from_event(error: &Value) -> Self {
        let body = error.to_string();
        match event_status(error) {
            Some(status) => Self::from_status(status, &body),
            None if says_too_long(&body.to_lowercase()) => Error::TooLong.into(),
            None => Error::Broken(message(&body)).into(),
        }
    }

    fn from_status(status: u16, body: &str) -> Self {
        let words = body.to_lowercase();
        let error = match status {
            413 => Error::TooLong,
            400 | 422 | 500 if says_too_long(&words) => Error::TooLong,
            401 => Error::Key,
            400 | 403 if says_wrong_key(&words) => Error::Key,
            402 | 429 => Error::Limit,
            502..=504 | 529 => Error::Busy,
            _ => Error::Refused {
                status,
                message: message(body),
            },
        };
        // Out of credit is told as a rate limit too, but waiting doesn't bring more.
        let out_of_credit = status == 402 || words.contains("insufficient_quota");
        Self {
            again: error.is_retryable() && !out_of_credit,
            error,
            wait: None,
        }
    }
}

fn asked_wait(headers: &HeaderMap) -> Option<Duration> {
    let number = |name: &str| headers.get(name)?.to_str().ok()?.trim().parse::<f64>().ok();
    let seconds = number("retry-after-ms")
        .map(|ms| ms / 1000.0)
        .or_else(|| number("retry-after"))?;
    Duration::try_from_secs_f64(seconds).ok()
}

fn says_too_long(words: &str) -> bool {
    [
        "context_length_exceeded",
        "exceed_context_size",
        "maximum context length",
        "context window",
        "context size",
        "context length",
        "prompt is too long",
        "input is too long",
        "input token count",
        "maximum prompt length",
        "request_too_large",
    ]
    .iter()
    .any(|phrase| words.contains(phrase))
}

fn says_wrong_key(words: &str) -> bool {
    [
        "api key",
        "api_key",
        "apikey",
        "authentication",
        "unregistered callers",
    ]
    .iter()
    .any(|phrase| words.contains(phrase))
}

fn event_status(error: &Value) -> Option<u16> {
    ["code", "status", "type"].iter().find_map(|name| {
        let value = &error[name];
        if let Some(status) = value.as_u64() {
            return u16::try_from(status)
                .ok()
                .filter(|status| (400..600).contains(status));
        }
        Some(match value.as_str()? {
            "invalid_request_error" | "invalid_prompt" | "context_length_exceeded" => 400,
            "authentication_error" | "invalid_api_key" => 401,
            "billing_error" => 402,
            "permission_error" => 403,
            "not_found_error" => 404,
            "request_too_large" => 413,
            "rate_limit_error" | "rate_limit_exceeded" | "insufficient_quota" => 429,
            "api_error" | "server_error" | "internal_error" => 500,
            "timeout_error" => 504,
            "overloaded_error" | "server_is_overloaded" | "slow_down" => 529,
            code => code
                .parse()
                .ok()
                .filter(|status| (400..600).contains(status))?,
        })
    })
}

/// What an error's body says, without the JSON around it.
fn message(body: &str) -> String {
    let json: Value = serde_json::from_str(body).unwrap_or_default();
    // Google answers with a list when the request isn't read as a stream.
    let json = json.get(0).unwrap_or(&json);
    let text = [
        &json["error"]["message"],
        &json["message"],
        &json["error"],
        &json["detail"],
        json,
    ]
    .into_iter()
    .find_map(Value::as_str)
    .unwrap_or(body);
    text.trim().chars().take(MAX_MESSAGE_CHARS).collect()
}
