//! Autocomplete: while it is on, the focused field is read a few times a second, and once
//! typing pauses a model on this computer continues the text. The suggestion shows at the caret
//! until it is typed along, taken with its key, or anything else changes. The field is read only
//! where a dictation may read it (never a password field, a password manager or an excluded
//! app), the model must be on this computer, and nothing read is kept or logged.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use anlg_dictation_core::autocomplete::{Autocomplete, TypedField, Typing, autocomplete_prompt};
use anlg_dictation_core::context::{
    ContextAccess, ContextExclusions, decide_context, may_read_for_fitting,
};
use anlg_dictation_core::corrections::FieldText;
use tauri::{AppHandle, Manager, Runtime, async_runtime::JoinHandle};

use crate::insertion::field::FieldSource;
use crate::recorder::Recorder;

/// How often the field is read while someone types, and while nobody has for a while.
const POLL: Duration = Duration::from_millis(250);
const IDLE_POLL: Duration = Duration::from_secs(1);
const IDLE_AFTER: Duration = Duration::from_secs(20);
/// An app slow to answer is asked less, so reading it never takes more than a tenth of the time.
const REST_PER_READ: u32 = 9;
const ANSWER_TIMEOUT: Duration = Duration::from_secs(8);
const MAX_TOKENS: u32 = 20;
const WINDOW_CHARS: usize = 1_000;

/// A model server on this computer.
#[derive(Debug, Clone, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AutocompleteModel {
    /// An OpenAI-compatible API's base, such as `http://127.0.0.1:11434/v1`.
    pub base_url: String,
    pub model: String,
    pub api_key: Option<String>,
    /// Ollama puts a prompt into the model's chat template unless its own API is asked not to.
    pub ollama: bool,
}

#[derive(Debug, Clone, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AutocompleteOptions {
    pub model: AutocompleteModel,
    pub exclusions: ContextExclusions,
    /// Also give the model the text of the window the field is in.
    pub window_text: bool,
    /// What the suggestion says takes it, such as "Tab".
    pub key_label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum AutocompleteUpdate {
    /// Whether a suggestion shows, for its key to be taken only then.
    Showing { showing: bool },
    /// The model didn't answer; nothing is suggested until this starts again.
    Failed { message: String },
}

#[derive(Default)]
pub struct Completer {
    task: Mutex<Option<Task>>,
    typing: Mutex<Typing>,
}

struct Task(JoinHandle<()>);

impl Drop for Task {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

impl Completer {
    pub fn start<R: Runtime>(
        &self,
        app: AppHandle<R>,
        options: AutocompleteOptions,
        emit: impl Fn(AutocompleteUpdate) -> bool + Send + Sync + 'static,
    ) -> Result<(), String> {
        let client = Client::new(options.model.clone())?;
        self.stop(&app);
        let task = tauri::async_runtime::spawn(async move {
            follow(&app, &client, &options, &emit).await;
        });
        *lock(&self.task) = Some(Task(task));
        Ok(())
    }

    pub fn stop<R: Runtime>(&self, app: &AppHandle<R>) {
        lock(&self.task).take();
        *lock(&self.typing) = Typing::default();
        crate::suggestion::show(app, "", "");
    }

    /// Inserts the suggestion shown, unless the field has changed since; false when nothing was.
    pub async fn accept<R: Runtime>(
        &self,
        app: &AppHandle<R>,
        exclusions: &ContextExclusions,
    ) -> Result<bool, String> {
        let Some((field, suggestion)) = lock(&self.typing).accept() else {
            return Ok(false);
        };
        crate::suggestion::show(app, "", "");
        let source = crate::insertion::typed_source(exclusions).await;
        if read(&source, exclusions).await.as_ref() != Some(&field) {
            return Ok(false);
        }
        crate::insertion::insert(suggestion).await?;
        Ok(true)
    }
}

/// The focused field where it may be read.
async fn read(source: &impl FieldSource, exclusions: &ContextExclusions) -> Option<TypedField> {
    let facts = source.facts().await?;
    if !may_read_for_fitting(&facts, Some(exclusions)) {
        return None;
    }
    let read = source.read(true).await?;
    Some(TypedField {
        caret: read.start,
        text: FieldText {
            before: read.before,
            selected: read.selected,
            after: read.after,
        },
    })
}

/// The window's name and text, where context may be read.
async fn surroundings(source: &impl FieldSource, exclusions: &ContextExclusions) -> Option<String> {
    let facts = source.facts().await?;
    if decide_context(true, &facts, Some(exclusions)) != ContextAccess::Allowed {
        return None;
    }
    let text = source.window_text(WINDOW_CHARS).await;
    let parts: Vec<String> = [facts.title, text]
        .into_iter()
        .flatten()
        .map(|part| part.trim().to_owned())
        .filter(|part| !part.is_empty())
        .collect();
    Some(parts.join("\n"))
}

async fn follow<R: Runtime>(
    app: &AppHandle<R>,
    client: &Client,
    options: &AutocompleteOptions,
    emit: &(impl Fn(AutocompleteUpdate) -> bool + Send + Sync),
) {
    let completer = app.state::<Completer>();
    let started = Instant::now();
    let mut changed = Instant::now();
    let mut rest = POLL;
    let mut showing = false;
    let mut question: Option<(TypedField, JoinHandle<Result<Answer, String>>)> = None;
    loop {
        // An answer shows as it arrives, between two reads.
        let answer = match &mut question {
            Some((_, answer)) => tokio::time::timeout(rest, answer).await.ok(),
            None => {
                tokio::time::sleep(rest).await;
                None
            }
        };
        let mut show = None;
        if let Some(answer) = answer
            && let Some((asked, _)) = question.take()
        {
            match answer {
                Ok(Ok(answer)) => {
                    show = lock(&completer.typing).suggest(&asked, &answer.text, answer.cut_off);
                }
                Ok(Err(message)) => {
                    crate::suggestion::show(app, "", "");
                    emit(AutocompleteUpdate::Failed { message });
                    return;
                }
                Err(error) => tracing::debug!(%error, "an autocomplete question was dropped"),
            }
        }

        let reading = Instant::now();
        let dictating = app.state::<Recorder>().is_recording();
        let source = crate::insertion::typed_source(&options.exclusions).await;
        let field = if dictating {
            None
        } else {
            read(&source, &options.exclusions).await
        };
        rest = POLL.max(reading.elapsed() * REST_PER_READ);

        let now = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let step = lock(&completer.typing).observe(now, field);
        match &step {
            Autocomplete::Keep => {
                if changed.elapsed() > IDLE_AFTER {
                    rest = rest.max(IDLE_POLL);
                }
            }
            _ => changed = Instant::now(),
        }
        let hide = matches!(step, Autocomplete::Clear | Autocomplete::Ask);
        let ask = matches!(step, Autocomplete::Ask);
        match step {
            Autocomplete::Keep => {}
            Autocomplete::Show(left) => show = Some(left),
            Autocomplete::Clear | Autocomplete::Ask => {
                show = None;
                if let Some((_, answer)) = question.take() {
                    answer.abort();
                }
            }
        }
        if ask {
            let asked = lock(&completer.typing).field().cloned();
            if let Some(asked) = asked {
                let around = if options.window_text {
                    surroundings(&source, &options.exclusions).await
                } else {
                    None
                };
                let prompt = autocomplete_prompt(&asked, around.as_deref());
                let client = client.clone();
                let answer =
                    tauri::async_runtime::spawn(async move { client.complete(&prompt).await });
                question = Some((asked, answer));
            }
        }
        if let Some(text) = &show {
            crate::suggestion::show(app, text, &options.key_label);
        } else if hide && showing {
            crate::suggestion::show(app, "", "");
        }
        let next = show.is_some() || (showing && !hide);
        if next != showing {
            showing = next;
            if !emit(AutocompleteUpdate::Showing { showing }) {
                return;
            }
        }
    }
}

#[derive(Debug, PartialEq)]
struct Answer {
    text: String,
    /// It stopped at the token limit.
    cut_off: bool,
}

#[derive(Clone)]
struct Client {
    http: reqwest::Client,
    url: url::Url,
    model: AutocompleteModel,
}

impl Client {
    fn new(model: AutocompleteModel) -> Result<Self, String> {
        let mut url = url::Url::parse(model.base_url.trim_end_matches('/'))
            .map_err(|error| error.to_string())?;
        if !on_this_computer(&url) {
            return Err("Autocomplete only uses a model that runs on this computer.".into());
        }
        if model.ollama {
            url.set_path("/api/generate");
        } else {
            let path = format!("{}/completions", url.path().trim_end_matches('/'));
            url.set_path(&path);
        }
        // A redirect or a proxy could take the text elsewhere.
        let http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(ANSWER_TIMEOUT)
            .build()
            .map_err(|error| error.to_string())?;
        Ok(Self { http, url, model })
    }

    async fn complete(&self, prompt: &str) -> Result<Answer, String> {
        let body = if self.model.ollama {
            serde_json::json!({
                "model": self.model.model,
                "prompt": prompt,
                "raw": true,
                "stream": false,
                "options": { "num_predict": MAX_TOKENS, "temperature": 0.0 },
            })
        } else {
            serde_json::json!({
                "model": self.model.model,
                "prompt": prompt,
                "max_tokens": MAX_TOKENS,
                "temperature": 0.0,
                "stream": false,
            })
        };
        let mut request = self
            .http
            .post(self.url.clone())
            .header("content-type", "application/json")
            .body(body.to_string());
        if let Some(key) = self.model.api_key.as_deref().filter(|key| !key.is_empty()) {
            request = request.bearer_auth(key);
        }
        let response = request
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            // Without the address, which says nothing to a person.
            .map_err(|error| error.without_url().to_string())?;
        let answer = response
            .text()
            .await
            .map_err(|error| error.without_url().to_string())?;
        parse_answer(&answer).ok_or_else(|| "The model's answer couldn't be read.".into())
    }
}

/// Reads an answer of `/v1/completions` or of Ollama's `/api/generate`.
fn parse_answer(body: &str) -> Option<Answer> {
    let body: serde_json::Value = serde_json::from_str(body).ok()?;
    let (text, reason) = match body.get("choices") {
        Some(choices) => {
            let choice = choices.get(0)?;
            (choice.get("text")?, choice.get("finish_reason"))
        }
        None => (body.get("response")?, body.get("done_reason")),
    };
    Some(Answer {
        text: text.as_str()?.to_owned(),
        cut_off: reason.and_then(serde_json::Value::as_str) == Some("length"),
    })
}

fn on_this_computer(url: &url::Url) -> bool {
    matches!(url.scheme(), "http" | "https")
        && match url.host() {
            Some(url::Host::Domain(name)) => name.eq_ignore_ascii_case("localhost"),
            Some(url::Host::Ipv4(address)) => address.is_loopback(),
            Some(url::Host::Ipv6(address)) => address.is_loopback(),
            None => false,
        }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(base_url: &str, ollama: bool) -> AutocompleteModel {
        AutocompleteModel {
            base_url: base_url.into(),
            model: "m".into(),
            api_key: None,
            ollama,
        }
    }

    #[test]
    fn text_goes_only_to_a_model_on_this_computer() {
        for url in [
            "https://api.openai.com/v1",
            "http://192.168.0.10:11434/v1",
            "http://127.0.0.1.example.com/v1",
            "http://localhost.example.com/v1",
            "file:///v1",
        ] {
            assert!(Client::new(model(url, false)).is_err(), "{url}");
        }
        let url = |base, ollama| Client::new(model(base, ollama)).unwrap().url.to_string();
        assert_eq!(
            url("http://127.0.0.1:8080/v1/", false),
            "http://127.0.0.1:8080/v1/completions"
        );
        assert_eq!(
            url("http://localhost:11434/v1", true),
            "http://localhost:11434/api/generate"
        );
    }

    #[test]
    fn both_kinds_of_answer_say_whether_they_were_cut_off() {
        assert_eq!(
            parse_answer(r#"{"choices":[{"text":" soon","finish_reason":"length"}]}"#),
            Some(Answer {
                text: " soon".into(),
                cut_off: true
            })
        );
        assert_eq!(
            parse_answer(r#"{"response":" soon","done_reason":"stop"}"#),
            Some(Answer {
                text: " soon".into(),
                cut_off: false
            })
        );
        assert_eq!(parse_answer("{}"), None);
    }
}
