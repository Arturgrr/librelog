//! Asks a text model for an answer and streams it, over the protocols the providers speak. What
//! the settings call private is hidden before anything is sent and put back in the answer.

mod answer;
mod conversation;
#[cfg(test)]
mod conversation_tests;
mod error;
mod private;
mod reply;
mod request;
mod sse;
#[cfg(test)]
mod tests;
mod through;

use std::fmt;
use std::time::Duration;

use futures_util::{Stream, StreamExt};
use serde::{Deserialize, Serialize};

pub use conversation::{Conversation, Message, Said, Tool, ToolCall, ToolResult, Turn};
pub use error::Error;
pub use through::{Access, Program, Question, SignIn, Through, Work};

use answer::Answer;
use error::Failure;
use reply::Reply;
use request::Call;

const RETRIES: u32 = 4;
#[cfg(not(test))]
const FIRST_DELAY: Duration = Duration::from_secs(2);
#[cfg(test)]
const FIRST_DELAY: Duration = Duration::from_millis(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    Anthropic,
    OpenAiChat,
    OpenAiResponses,
    Google,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    Low,
    Medium,
    High,
}

#[derive(Clone)]
pub struct Model {
    pub protocol: Protocol,
    /// As the settings call it, e.g. "openrouter", "azure_openai", "ollama".
    pub provider: String,
    pub model: String,
    /// Base URL such as `https://api.anthropic.com/v1`.
    pub address: String,
    /// Empty when there is none.
    pub key: String,
    pub effort: Option<Effort>,
    /// Kinds of private data hidden from it. Empty for a model on this computer.
    pub hidden: Vec<anlg_pii::Kind>,
    /// What lets it be asked, or answers for it, when that is not the key.
    pub through: Option<Through>,
}

impl fmt::Debug for Model {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Model")
            .field("protocol", &self.protocol)
            .field("provider", &self.provider)
            .field("model", &self.model)
            .field("address", &self.address)
            .field("effort", &self.effort)
            .field("hidden", &self.hidden)
            .field("through", &self.through)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub media_type: String,
    pub bytes: Vec<u8>,
}

/// A recording that the model hears. Only [`Protocol::Google`] and [`Protocol::OpenAiChat`] take
/// one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Audio {
    pub media_type: String,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Request {
    pub system: String,
    pub prompt: String,
    pub images: Vec<Image>,
    pub audio: Option<Audio>,
    pub max_tokens: Option<u32>,
    pub temperature: Option<f64>,
    pub top_p: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// It is alive but has no text to show.
    Thinking,
    Text(String),
}

/// Streams the answer; dropping the stream cancels the request. It never gives up on a model that
/// stays silent: the caller watches for that, and sets the connect timeout on `http`.
pub fn ask(
    http: &reqwest::Client,
    model: &Model,
    request: Request,
) -> impl Stream<Item = Result<Event, Error>> + Send + 'static + use<> {
    let turns = converse(http, model, request.into());
    async_stream::stream! {
        let mut turns = std::pin::pin!(turns);
        let mut blank = true;
        while let Some(turn) = turns.next().await {
            match turn {
                Ok(Turn::Text(text)) => {
                    blank &= text.trim().is_empty();
                    yield Ok(Event::Text(text));
                }
                Ok(Turn::ThoughtOver(_)) => {}
                Ok(_) => yield Ok(Event::Thinking),
                Err(error) => {
                    yield Err(error);
                    return;
                }
            }
        }
        if blank {
            yield Err(Error::Empty);
        }
    }
}

/// Streams the next turn of the model in a conversation, in which it may call tools. As [`ask`],
/// but an empty turn is no error.
pub fn converse(
    http: &reqwest::Client,
    model: &Model,
    conversation: Conversation,
) -> impl Stream<Item = Result<Turn, Error>> + Send + 'static + use<> {
    let http = http.clone();
    let model = model.clone();
    async_stream::stream! {
        let (conversation, hidden) = match private::hide(conversation, &model.hidden).await {
            Ok(hidden) => hidden,
            Err(error) => {
                yield Err(error);
                return;
            }
        };
        if let Some(Through::Program(program)) = &model.through {
            match through::ask(&**program, &model, &conversation).await {
                Ok(parts) => {
                    let mut answer = Answer::new(hidden);
                    for part in parts {
                        for turn in answer.push(part) {
                            yield Ok(turn);
                        }
                    }
                    for turn in answer.finish() {
                        yield Ok(turn);
                    }
                }
                Err(error) => yield Err(error),
            }
            return;
        }
        let access = match &model.through {
            Some(Through::SignIn(account)) => match account.access().await {
                Ok(access) => Some(access),
                Err(why) => {
                    yield Err(Error::SignIn(why));
                    return;
                }
            },
            _ => None,
        };
        let call = match Call::new(&model, &conversation, access.as_ref()) {
            Ok(call) => call,
            Err(error) => {
                yield Err(error);
                return;
            }
        };
        // Nothing but the memory of this computer cuts such an answer.
        let whole = model.provider == "builtin" && conversation.max_tokens.is_none();
        drop(conversation);

        let mut answer = Answer::new(hidden);
        let mut begun = false;
        let mut retries = 0;
        loop {
            let failure = 'attempt: {
                let mut reply = match call.send(&http).await {
                    Ok(response) => Reply::new(model.protocol, response, whole),
                    Err(failure) => break 'attempt failure,
                };
                loop {
                    match reply.next().await {
                        Ok(Some(part)) => {
                            begun = true;
                            for turn in answer.push(part) {
                                yield Ok(turn);
                            }
                        }
                        Ok(None) => {
                            for turn in answer.finish() {
                                yield Ok(turn);
                            }
                            return;
                        }
                        Err(failure) => break 'attempt failure,
                    }
                }
            };
            if begun || !failure.again || retries == RETRIES {
                yield Err(failure.error);
                return;
            }
            tokio::time::sleep(delay(&failure, retries)).await;
            retries += 1;
        }
    }
}

/// The whole answer of [`ask`].
pub async fn answer(
    http: &reqwest::Client,
    model: &Model,
    request: Request,
) -> Result<String, Error> {
    let mut events = std::pin::pin!(ask(http, model, request));
    let mut text = String::new();
    while let Some(event) = events.next().await {
        if let Event::Text(more) = event? {
            text.push_str(&more);
        }
    }
    Ok(text)
}

fn delay(failure: &Failure, retries: u32) -> Duration {
    const LONGEST_ASKED: Duration = Duration::from_secs(60);
    failure
        .wait
        .filter(|wait| *wait < LONGEST_ASKED)
        .unwrap_or(FIRST_DELAY * 2u32.pow(retries))
}
