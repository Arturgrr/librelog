use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use bytes::Bytes;
use reqwest::Url;
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue, ORIGIN};
use serde_json::{Map, Value, json};

use crate::error::Failure;
use crate::{
    Access, Audio, Conversation, Effort, Error, Image, Message, Model, Protocol, Said, Tool,
    ToolCall,
};

// App attribution per https://openrouter.ai/docs/app-attribution
const APP_URL: &str = "https://github.com/Arturgrr/librelog";
const APP_NAME: &str = "Librelog";
const APP_CATEGORIES: &str = "writing-assistant,personal-agent";

// Anthropic serves Sonnet and Opus to a subscription only when the system prompt opens with this
// line, as the current app does.
const CLAUDE_CODE_IDENTITY: &str = "You are Claude Code, Anthropic's official CLI for Claude.";

/// A request ready to be sent, as often as needed.
pub struct Call {
    url: Url,
    headers: HeaderMap,
    body: Bytes,
}

impl Call {
    pub fn new(
        model: &Model,
        request: &Conversation,
        access: Option<&Access>,
    ) -> Result<Self, Error> {
        let url = url(model)?;
        let headers = headers(model, &url, access)?;
        let mut body = match model.protocol {
            Protocol::Anthropic => anthropic(model, request),
            Protocol::OpenAiChat => openai_chat(model, request),
            Protocol::OpenAiResponses => openai_responses(model, request),
            Protocol::Google => google(model, request),
        };
        if access.is_some() {
            for_subscription(&model.provider, &mut body);
        }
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

fn headers(model: &Model, url: &Url, access: Option<&Access>) -> Result<HeaderMap, Error> {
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
    match access {
        Some(access) => access_headers(access, &mut headers)?,
        None => key_headers(model, &mut headers)?,
    }
    Ok(headers)
}

fn access_headers(access: &Access, headers: &mut HeaderMap) -> Result<(), Error> {
    let token = format!("Bearer {}", access.token);
    let mut token = HeaderValue::from_str(&token).map_err(|_| Error::Key)?;
    token.set_sensitive(true);
    headers.insert(AUTHORIZATION, token);
    for (name, value) in &access.headers {
        let value = HeaderValue::from_str(value).map_err(|_| Error::Key)?;
        headers.insert(HeaderName::from_static(name), value);
    }
    Ok(())
}

/// What the servers of a subscription want changed in what the ones that take a key are sent.
fn for_subscription(provider: &str, body: &mut Value) {
    match provider {
        "claude" => {
            let mut system = vec![json!({"type": "text", "text": CLAUDE_CODE_IDENTITY})];
            if let Value::Array(blocks) = body["system"].take() {
                system.extend(blocks);
            }
            body["system"] = Value::Array(system);
        }
        "chatgpt" => {
            body["store"] = json!(false);
            if let Some(body) = body.as_object_mut() {
                body.remove("max_output_tokens");
            }
        }
        _ => {}
    }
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

/// A text as `put` puts it, followed by its images as `image` does.
fn content(
    text: &str,
    images: &[Image],
    put: impl FnOnce(&str) -> Value,
    image: impl FnMut(&Image) -> Value,
) -> Vec<Value> {
    std::iter::once(put(text))
        .chain(images.iter().map(image))
        .collect()
}

/// The output of a tool as the text that most providers want.
fn output(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        value => value.to_string(),
    }
}

/// What the model wrote may not be JSON, and the providers refuse anything but an object.
fn arguments(call: &ToolCall) -> Value {
    if call.input.is_object() {
        call.input.clone()
    } else {
        json!({})
    }
}

fn tools(request: &Conversation, put: impl Fn(&Tool) -> Value) -> Option<Value> {
    (!request.tools.is_empty()).then(|| request.tools.iter().map(put).collect())
}

fn no_tools(request: &Conversation, value: Value) -> Option<Value> {
    (request.only_text && !request.tools.is_empty()).then_some(value)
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

fn anthropic(model: &Model, request: &Conversation) -> Value {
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
        ("messages", Some(anthropic_messages(request))),
        (
            "tools",
            tools(request, |tool| {
                json!({
                    "name": tool.name,
                    "description": tool.description,
                    "input_schema": tool.input,
                })
            }),
        ),
        ("tool_choice", no_tools(request, json!({"type": "none"}))),
        ("stream", Some(json!(true))),
    ])
}

fn anthropic_messages(request: &Conversation) -> Value {
    let message = |message: &Message| match message {
        Message::User { text, images, .. } => json!({"role": "user", "content": content(
            text,
            images,
            |text| json!({"type": "text", "text": text}),
            |image| {
                json!({"type": "image", "source": {
                    "type": "base64",
                    "media_type": media_type(image),
                    "data": BASE64_STANDARD.encode(&image.bytes),
                }})
            },
        )}),
        Message::Assistant(said) => {
            let content: Vec<_> = said
                .iter()
                .filter_map(|said| match said {
                    Said::Thought { text, kept } => {
                        let kept = &kept["anthropic"];
                        if let Some(signature) = kept["signature"].as_str() {
                            Some(json!({
                                "type": "thinking",
                                "thinking": text,
                                "signature": signature,
                            }))
                        } else {
                            kept["redactedData"]
                                .as_str()
                                .map(|data| json!({"type": "redacted_thinking", "data": data}))
                        }
                    }
                    Said::Text(text) => (!text.trim().is_empty())
                        .then(|| json!({"type": "text", "text": text.trim_end()})),
                    Said::Call(call) => Some(json!({
                        "type": "tool_use",
                        "id": call.id,
                        "name": call.name,
                        "input": arguments(call),
                    })),
                })
                .collect();
            json!({"role": "assistant", "content": content})
        }
        Message::Tools(results) => {
            let content: Vec<_> = results
                .iter()
                .map(|result| {
                    json!({
                        "type": "tool_result",
                        "tool_use_id": result.id,
                        "content": output(&result.output),
                        "is_error": result.failed,
                    })
                })
                .collect();
            json!({"role": "user", "content": content})
        }
    };
    request.messages.iter().map(message).collect()
}

/// OpenAI's models that refuse a temperature and take instructions as from the developer.
fn openai_reasons(model: &str) -> bool {
    ["o1", "o3", "o4-mini", "gpt-5"]
        .iter()
        .any(|name| model.starts_with(name))
        && !model.starts_with("gpt-5-chat")
}

fn openai_chat(model: &Model, request: &Conversation) -> Value {
    let from_openai = matches!(model.provider.as_str(), "openai" | "azure_openai");
    let reasons = from_openai && openai_reasons(&model.model);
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
        ("messages", Some(chat_messages(model, request, reasons))),
        (limit, number(request.max_tokens)),
        (
            "temperature",
            number(request.temperature.filter(|_| !reasons)),
        ),
        ("top_p", number(request.top_p.filter(|_| !reasons))),
        ("reasoning", reasoning),
        ("reasoning_effort", reasoning_effort),
        (
            "tools",
            tools(request, |tool| {
                json!({"type": "function", "function": {
                    "name": tool.name,
                    "description": tool.description,
                    "parameters": tool.input,
                }})
            }),
        ),
        ("tool_choice", no_tools(request, json!("none"))),
        ("stream", Some(json!(true))),
    ])
}

fn chat_messages(model: &Model, request: &Conversation, reasons: bool) -> Value {
    let mut messages = system(request, reasons);
    for message in &request.messages {
        match message {
            Message::User {
                text,
                images,
                audio,
            } => {
                let content = if images.is_empty() && audio.is_none() {
                    json!(text)
                } else {
                    let mut parts = content(
                        text,
                        images,
                        |text| json!({"type": "text", "text": text}),
                        |image| json!({"type": "image_url", "image_url": {"url": data_url(image)}}),
                    );
                    parts.extend(audio.as_ref().map(|audio| {
                        json!({"type": "input_audio", "input_audio": {
                            "data": BASE64_STANDARD.encode(&audio.bytes),
                            "format": audio_format(audio),
                        }})
                    }));
                    Value::Array(parts)
                };
                messages.push(json!({"role": "user", "content": content}));
            }
            Message::Assistant(said) => messages.push(chat_answer(model, said)),
            Message::Tools(results) => messages.extend(results.iter().map(|result| {
                json!({
                    "role": "tool",
                    "tool_call_id": result.id,
                    "content": output(&result.output),
                })
            })),
        }
    }
    Value::Array(messages)
}

/// Thoughts go back in the field they came in, and only to who sent them so.
fn chat_answer(model: &Model, said: &[Said]) -> Value {
    let mut text = String::new();
    let mut calls = Vec::new();
    let mut thoughts = Map::new();
    for said in said {
        match said {
            Said::Text(more) => text.push_str(more),
            Said::Call(call) => calls.push(json!({
                "id": call.id,
                "type": "function",
                "function": {"name": call.name, "arguments": arguments(call).to_string()},
            })),
            Said::Thought { text, kept } => {
                if model.provider == "openrouter" {
                    let details = &kept["openrouter"]["reasoning_details"];
                    if details.is_array() {
                        thoughts.insert("reasoning_details".into(), details.clone());
                    }
                } else if let Some(field) = kept["openaiCompatible"]["field"].as_str() {
                    thoughts.insert(field.into(), json!(text));
                }
            }
        }
    }
    let mut message = Map::from_iter([("role".to_string(), json!("assistant"))]);
    let content = if text.is_empty() && !calls.is_empty() {
        Value::Null
    } else {
        json!(text)
    };
    message.insert("content".into(), content);
    if !calls.is_empty() {
        message.insert("tool_calls".into(), json!(calls));
    }
    message.extend(thoughts);
    Value::Object(message)
}

fn openai_responses(model: &Model, request: &Conversation) -> Value {
    let reasons = openai_reasons(&model.model);
    object([
        ("model", Some(json!(model.model))),
        ("input", Some(responses_input(request, reasons))),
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
        (
            "tools",
            tools(request, |tool| {
                json!({
                    "type": "function",
                    "name": tool.name,
                    "description": tool.description,
                    "parameters": tool.input,
                    "strict": false,
                })
            }),
        ),
        ("tool_choice", no_tools(request, json!("none"))),
        (
            "include",
            (reasons && !request.tools.is_empty()).then(|| json!(["reasoning.encrypted_content"])),
        ),
        ("stream", Some(json!(true))),
    ])
}

fn responses_input(request: &Conversation, reasons: bool) -> Value {
    let mut input = system(request, reasons);
    for message in &request.messages {
        match message {
            Message::User { text, images, .. } => {
                let content = content(
                    text,
                    images,
                    |text| json!({"type": "input_text", "text": text}),
                    |image| json!({"type": "input_image", "image_url": data_url(image)}),
                );
                input.push(json!({"role": "user", "content": content}));
            }
            Message::Assistant(said) => input.extend(said.iter().filter_map(|said| match said {
                Said::Thought { kept, .. } => {
                    let kept = &kept["openai"];
                    let encrypted = kept["reasoningEncryptedContent"].as_str()?;
                    Some(json!({
                        "type": "reasoning",
                        "id": kept["itemId"],
                        "summary": [],
                        "encrypted_content": encrypted,
                    }))
                }
                Said::Text(text) => Some(json!({
                    "role": "assistant",
                    "content": [{"type": "output_text", "text": text}],
                })),
                Said::Call(call) => Some(json!({
                    "type": "function_call",
                    "call_id": call.id,
                    "name": call.name,
                    "arguments": arguments(call).to_string(),
                })),
            })),
            Message::Tools(results) => input.extend(results.iter().map(|result| {
                json!({
                    "type": "function_call_output",
                    "call_id": result.id,
                    "output": output(&result.output),
                })
            })),
        }
    }
    Value::Array(input)
}

fn system(request: &Conversation, reasons: bool) -> Vec<Value> {
    let role = if reasons { "developer" } else { "system" };
    (!request.system.is_empty())
        .then(|| json!({"role": role, "content": request.system}))
        .into_iter()
        .collect()
}

fn google_path(model: &Model) -> String {
    if model.model.contains('/') {
        model.model.clone()
    } else {
        format!("models/{}", model.model)
    }
}

fn google(model: &Model, request: &Conversation) -> Value {
    let name = google_path(model).to_lowercase();
    // Gemma has no system instruction, so it reads it before the prompt.
    let gemma = name.starts_with("models/gemma-");
    let system = (!request.system.is_empty()).then_some(&request.system);
    let mut contents = google_contents(request, &name);
    if let Some(system) = system.filter(|_| gemma)
        && let Some(parts) = contents
            .first_mut()
            .and_then(|it| it["parts"].as_array_mut())
    {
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
        ("contents", Some(json!(contents))),
        (
            "systemInstruction",
            system
                .filter(|_| !gemma)
                .map(|system| json!({"parts": [{"text": system}]})),
        ),
        (
            "tools",
            tools(request, |tool| {
                object([
                    ("name", Some(json!(tool.name))),
                    ("description", Some(json!(tool.description))),
                    ("parameters", google_schema(&tool.input)),
                ])
            })
            .map(|tools| json!([{"functionDeclarations": tools}])),
        ),
        (
            "toolConfig",
            no_tools(request, json!({"functionCallingConfig": {"mode": "NONE"}})),
        ),
    ])
}

fn google_contents(request: &Conversation, name: &str) -> Vec<Value> {
    let signed = name.contains("gemini-3");
    let message = |message: &Message| match message {
        Message::User {
            text,
            images,
            audio,
        } => {
            let mut parts = content(
                text,
                images,
                |text| json!({"text": text}),
                |image| {
                    json!({"inlineData": {
                        "mimeType": media_type(image),
                        "data": BASE64_STANDARD.encode(&image.bytes),
                    }})
                },
            );
            parts.extend(audio.as_ref().map(|audio| {
                json!({"inlineData": {
                    "mimeType": audio.media_type,
                    "data": BASE64_STANDARD.encode(&audio.bytes),
                }})
            }));
            json!({"role": "user", "parts": parts})
        }
        Message::Assistant(said) => {
            let mut first_call = true;
            let parts: Vec<_> = said
                .iter()
                .filter_map(|said| match said {
                    Said::Thought { .. } => None,
                    Said::Text(text) => Some(json!({"text": text})),
                    Said::Call(call) => {
                        let first = std::mem::take(&mut first_call);
                        let signature = match &call.kept["google"]["thoughtSignature"] {
                            // Gemini 3 refuses the calls of other models without this.
                            Value::Null if signed && first => {
                                Some(json!("skip_thought_signature_validator"))
                            }
                            Value::Null => None,
                            signature => Some(signature.clone()),
                        };
                        Some(object([
                            (
                                "functionCall",
                                Some(json!({"name": call.name, "args": arguments(call)})),
                            ),
                            ("thoughtSignature", signature),
                        ]))
                    }
                })
                .collect();
            json!({"role": "model", "parts": parts})
        }
        Message::Tools(results) => {
            let parts: Vec<_> = results
                .iter()
                .map(|result| {
                    let field = if result.failed { "error" } else { "output" };
                    json!({"functionResponse": {
                        "name": result.name,
                        "response": {field: result.output},
                    }})
                })
                .collect();
            json!({"role": "user", "parts": parts})
        }
    };
    request.messages.iter().map(message).collect()
}

/// The part of JSON schema that Google knows; it refuses the rest, and an object with no fields.
fn google_schema(schema: &Value) -> Option<Value> {
    let mut known = Map::new();
    for (name, value) in schema.as_object()? {
        let value = match (name.as_str(), value) {
            ("type", Value::Array(types)) => {
                if types.iter().any(|it| it == "null") {
                    known.insert("nullable".into(), json!(true));
                }
                types.iter().find(|it| *it != "null").cloned()
            }
            ("properties", Value::Object(fields)) => {
                let fields: Map<_, _> = fields
                    .iter()
                    .map(|(name, field)| {
                        let field = google_schema(field).unwrap_or(json!({"type": "object"}));
                        (name.clone(), field)
                    })
                    .collect();
                if fields.is_empty() {
                    return None;
                }
                Some(Value::Object(fields))
            }
            ("items", value) => google_schema(value),
            ("anyOf" | "oneOf", Value::Array(any)) => {
                known.insert(
                    "anyOf".into(),
                    any.iter().filter_map(google_schema).collect(),
                );
                None
            }
            ("const", Value::String(value)) => {
                known.insert("enum".into(), json!([value]));
                None
            }
            // Only the choices of a text may be named.
            ("enum", Value::Array(choices)) => {
                choices.iter().all(Value::is_string).then(|| value.clone())
            }
            (
                "type" | "format" | "description" | "nullable" | "required" | "minItems"
                | "maxItems" | "minimum" | "maximum",
                value,
            ) => Some(value.clone()),
            _ => None,
        };
        if let Some(value) = value {
            known.insert(name.clone(), value);
        }
    }
    Some(Value::Object(known))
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
