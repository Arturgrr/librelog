use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use bytes::Bytes;
use reqwest::Url;
use reqwest::header::{CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue, ORIGIN};
use serde_json::{Map, Value, json};

use crate::error::Failure;
use crate::{Audio, Effort, Error, Image, Model, Protocol, Request};

// App attribution per https://openrouter.ai/docs/app-attribution
const APP_URL: &str = "https://github.com/Arturgrr/librelog";
const APP_NAME: &str = "Librelog";
const APP_CATEGORIES: &str = "writing-assistant,personal-agent";

/// A request ready to be sent, as often as needed.
pub struct Call {
    url: Url,
    headers: HeaderMap,
    body: Bytes,
}

impl Call {
    pub fn new(model: &Model, request: &Request) -> Result<Self, Error> {
        let url = url(model)?;
        let headers = headers(model, &url)?;
        let body = match model.protocol {
            Protocol::Anthropic => anthropic(model, request),
            Protocol::OpenAiChat => openai_chat(model, request),
            Protocol::OpenAiResponses => openai_responses(model, request),
            Protocol::Google => google(model, request),
        };
        Ok(Self {
            url,
            headers,
            body: body.to_string().into(),
        })
    }

    pub async fn send(&self, http: &reqwest::Client) -> Result<reqwest::Response, Failure> {
        let response = http
            .post(self.url.clone())
            .headers(self.headers.clone())
            .body(self.body.clone())
            .send()
            .await?;
        if response.status().is_success() {
            Ok(response)
        } else {
            Err(Failure::from_response(response).await)
        }
    }
}

fn url(model: &Model) -> Result<Url, Error> {
    let parse = |address: &str| {
        Url::parse(address)
            .map_err(|error| Error::Unreachable(format!("its address is not valid: {error}")))
    };
    let address = model.address.trim().trim_end_matches('/');
    let path = match model.protocol {
        Protocol::Anthropic => "/messages".to_string(),
        Protocol::OpenAiChat => "/chat/completions".to_string(),
        Protocol::OpenAiResponses => "/responses".to_string(),
        Protocol::Google => format!("/{}:streamGenerateContent?alt=sse", google_path(model)),
    };
    if model.provider != "azure_openai" {
        return parse(&format!("{address}{path}"));
    }
    // The settings ask for the resource alone, such as https://name.openai.azure.com.
    let address = address.strip_suffix("/v1").unwrap_or(address);
    let base = parse(address)?;
    let root = if base.path() == "/" { "/openai" } else { "" };
    parse(&format!("{address}{root}/v1{path}?api-version=v1"))
}

fn headers(model: &Model, url: &Url) -> Result<HeaderMap, Error> {
    let mut headers = HeaderMap::new();
    let mut set = |name: &'static str, value: &'static str| {
        headers.insert(
            HeaderName::from_static(name),
            HeaderValue::from_static(value),
        );
    };
    set(CONTENT_TYPE.as_str(), "application/json");
    if model.protocol == Protocol::Anthropic {
        set("anthropic-version", "2023-06-01");
        if model.effort.is_some() {
            set("anthropic-beta", "effort-2025-11-24");
        }
    }
    if model.provider == "openrouter" {
        set("http-referer", APP_URL);
        set("x-openrouter-title", APP_NAME);
        set("x-openrouter-categories", APP_CATEGORIES);
    }
    if model.provider == "ollama" {
        // Ollama refuses origins it doesn't know, and always knows its own.
        let origin = url.origin().ascii_serialization();
        if let Ok(origin) = HeaderValue::from_str(&origin) {
            headers.insert(ORIGIN, origin);
        }
    }
    key_headers(model, &mut headers)?;
    Ok(headers)
}

fn key_headers(model: &Model, headers: &mut HeaderMap) -> Result<(), Error> {
    let key = model.key.trim();
    if key.is_empty() {
        return Ok(());
    }
    let mut set = |name: &'static str, value: &str| {
        let mut value = HeaderValue::from_str(value).map_err(|_| Error::Key)?;
        value.set_sensitive(true);
        headers.insert(HeaderName::from_static(name), value);
        Ok(())
    };
    match model.protocol {
        Protocol::Anthropic => set("x-api-key", key),
        Protocol::Google => set("x-goog-api-key", key),
        _ if model.provider == "azure_openai" => set("api-key", key),
        _ => {
            if model.provider == "azure_ai" {
                set("api-key", key)?;
            }
            set("authorization", &format!("Bearer {key}"))
        }
    }
}

/// A JSON object without the settings that have no value.
fn object(fields: impl IntoIterator<Item = (&'static str, Option<Value>)>) -> Value {
    let fields = fields
        .into_iter()
        .filter_map(|(name, value)| Some((name.to_string(), value?)));
    Value::Object(Map::from_iter(fields))
}

fn number(value: Option<impl Into<Value>>) -> Option<Value> {
    value.map(Into::into)
}

fn media_type(image: &Image) -> &str {
    match image.media_type.as_str() {
        "image/*" | "" => "image/jpeg",
        media_type => media_type,
    }
}

fn data_url(image: &Image) -> String {
    let data = BASE64_STANDARD.encode(&image.bytes);
    format!("data:{};base64,{data}", media_type(image))
}

/// What OpenAI calls the kind of a recording.
fn audio_format(audio: &Audio) -> &str {
    match audio.media_type.as_str() {
        "audio/mpeg" => "mp3",
        media_type => media_type.strip_prefix("audio/").unwrap_or(media_type),
    }
}

/// The text of the prompt as `text` puts it, followed by its images as `image` does.
fn content(
    request: &Request,
    text: impl FnOnce(&str) -> Value,
    image: impl FnMut(&Image) -> Value,
) -> Vec<Value> {
    std::iter::once(text(&request.prompt))
        .chain(request.images.iter().map(image))
        .collect()
}

/// The most tokens a model writes, for those known to accept fewer than the default.
fn anthropic_limit(model: &str) -> Option<u32> {
    [
        ("claude-sonnet-4-6", 128_000),
        ("claude-opus-4-6", 128_000),
        ("claude-opus-4-5", 64_000),
        ("claude-haiku-4-5", 64_000),
        ("claude-sonnet-4-", 64_000),
        ("claude-opus-4-", 32_000),
        ("claude-3-haiku", 4_096),
    ]
    .iter()
    .find(|(name, _)| model.contains(name))
    .map(|(_, limit)| *limit)
}

fn anthropic(model: &Model, request: &Request) -> Value {
    const DEFAULT_MAX_TOKENS: u32 = 64_000;
    let limit = anthropic_limit(&model.model);
    let max_tokens = request
        .max_tokens
        .unwrap_or(DEFAULT_MAX_TOKENS)
        .min(limit.unwrap_or(u32::MAX));
    let thinks = model.effort.is_some();
    let temperature = request.temperature.filter(|_| !thinks);
    // Its own models take one of the two; others behind the same protocol may need both.
    let only_one = temperature.is_some() && (limit.is_some() || model.model.starts_with("claude-"));
    let top_p = request.top_p.filter(|_| !thinks && !only_one);
    let content = content(
        request,
        |text| json!({"type": "text", "text": text}),
        |image| {
            json!({"type": "image", "source": {
                "type": "base64",
                "media_type": media_type(image),
                "data": BASE64_STANDARD.encode(&image.bytes),
            }})
        },
    );
    object([
        ("model", Some(json!(model.model))),
        ("max_tokens", Some(json!(max_tokens))),
        (
            "temperature",
            number(temperature.map(|t| t.clamp(0.0, 1.0))),
        ),
        ("top_p", number(top_p)),
        ("thinking", thinks.then(|| json!({"type": "adaptive"}))),
        (
            "output_config",
            model.effort.map(|effort| json!({"effort": effort})),
        ),
        (
            "system",
            (!request.system.is_empty()).then(|| json!([{"type": "text", "text": request.system}])),
        ),
        (
            "messages",
            Some(json!([{"role": "user", "content": content}])),
        ),
        ("stream", Some(json!(true))),
    ])
}

/// OpenAI's models that refuse a temperature and take instructions as from the developer.
fn openai_reasons(model: &str) -> bool {
    ["o1", "o3", "o4-mini", "gpt-5"]
        .iter()
        .any(|name| model.starts_with(name))
        && !model.starts_with("gpt-5-chat")
}

fn openai_chat(model: &Model, request: &Request) -> Value {
    let from_openai = matches!(model.provider.as_str(), "openai" | "azure_openai");
    let reasons = from_openai && openai_reasons(&model.model);
    let audio = request.audio.as_ref().map(|audio| {
        json!({"type": "input_audio", "input_audio": {
            "data": BASE64_STANDARD.encode(&audio.bytes),
            "format": audio_format(audio),
        }})
    });
    let user = if request.images.is_empty() && audio.is_none() {
        json!(request.prompt)
    } else {
        let mut parts = content(
            request,
            |text| json!({"type": "text", "text": text}),
            |image| json!({"type": "image_url", "image_url": {"url": data_url(image)}}),
        );
        parts.extend(audio);
        Value::Array(parts)
    };
    let (reasoning, reasoning_effort) = match (model.provider.as_str(), model.effort) {
        // Built-in models run with thinking off.
        (_, None) | ("builtin", _) => (None, None),
        ("openrouter", Some(effort)) => (Some(json!({"effort": effort})), None),
        (_, Some(_)) if from_openai && !reasons => (None, None),
        (_, Some(effort)) => (None, Some(json!(effort))),
    };
    let limit = if reasons {
        "max_completion_tokens"
    } else {
        "max_tokens"
    };
    object([
        ("model", Some(json!(model.model))),
        ("messages", Some(messages(request, reasons, user))),
        (limit, number(request.max_tokens)),
        (
            "temperature",
            number(request.temperature.filter(|_| !reasons)),
        ),
        ("top_p", number(request.top_p.filter(|_| !reasons))),
        ("reasoning", reasoning),
        ("reasoning_effort", reasoning_effort),
        ("stream", Some(json!(true))),
    ])
}

fn openai_responses(model: &Model, request: &Request) -> Value {
    let reasons = openai_reasons(&model.model);
    let user = Value::Array(content(
        request,
        |text| json!({"type": "input_text", "text": text}),
        |image| json!({"type": "input_image", "image_url": data_url(image)}),
    ));
    object([
        ("model", Some(json!(model.model))),
        ("input", Some(messages(request, reasons, user))),
        ("max_output_tokens", number(request.max_tokens)),
        (
            "temperature",
            number(request.temperature.filter(|_| !reasons)),
        ),
        ("top_p", number(request.top_p.filter(|_| !reasons))),
        (
            "reasoning",
            model
                .effort
                .filter(|_| reasons)
                .map(|effort| json!({"effort": effort})),
        ),
        ("stream", Some(json!(true))),
    ])
}

fn messages(request: &Request, reasons: bool, user: Value) -> Value {
    let role = if reasons { "developer" } else { "system" };
    let system =
        (!request.system.is_empty()).then(|| json!({"role": role, "content": request.system}));
    let user = json!({"role": "user", "content": user});
    Value::Array(system.into_iter().chain([user]).collect())
}

fn google_path(model: &Model) -> String {
    if model.model.contains('/') {
        model.model.clone()
    } else {
        format!("models/{}", model.model)
    }
}

fn google(model: &Model, request: &Request) -> Value {
    let name = google_path(model).to_lowercase();
    // Gemma has no system instruction, so it reads it before the prompt.
    let gemma = name.starts_with("models/gemma-");
    let system = (!request.system.is_empty()).then_some(&request.system);
    let mut parts = content(
        request,
        |text| json!({"text": text}),
        |image| {
            json!({"inlineData": {
                "mimeType": media_type(image),
                "data": BASE64_STANDARD.encode(&image.bytes),
            }})
        },
    );
    parts.extend(request.audio.as_ref().map(|audio| {
        json!({"inlineData": {
            "mimeType": audio.media_type,
            "data": BASE64_STANDARD.encode(&audio.bytes),
        }})
    }));
    if let Some(system) = system.filter(|_| gemma) {
        parts.insert(0, json!({"text": format!("{system}\n\n")}));
    }
    let settings = object([
        ("maxOutputTokens", number(request.max_tokens)),
        ("temperature", number(request.temperature)),
        ("topP", number(request.top_p)),
        (
            "thinkingConfig",
            model
                .effort
                .and_then(|effort| google_thinking(&name, effort)),
        ),
    ]);
    object([
        ("generationConfig", Some(settings)),
        ("contents", Some(json!([{"role": "user", "parts": parts}]))),
        (
            "systemInstruction",
            system
                .filter(|_| !gemma)
                .map(|system| json!({"parts": [{"text": system}]})),
        ),
    ])
}

/// Gemini 2.5 only understands a token budget, a level came with 3, and older ones refuse both.
fn google_thinking(name: &str, effort: Effort) -> Option<Value> {
    let (_, version) = name.split_once("gemini-")?;
    let version = version
        .split(|c: char| !c.is_ascii_digit() && c != '.')
        .next()?;
    let (major, minor) = version.split_once('.').unwrap_or((version, "0"));
    match (major.parse::<u32>().ok()?, minor) {
        (3.., _) => Some(json!({"thinkingLevel": effort})),
        (2, "5") => {
            let budget = match effort {
                Effort::Low => 1024,
                Effort::Medium => 8192,
                Effort::High => 24576,
            };
            Some(json!({"thinkingBudget": budget}))
        }
        _ => None,
    }
}
