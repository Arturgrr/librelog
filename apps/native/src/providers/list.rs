//! The models that a provider says it has, and which of them can write, as the
//! `list-*.ts` of the current app read them.

use std::{collections::HashSet, sync::LazyLock, time::Duration};

use gpui::SharedString;
use regex::{Regex, RegexSet};
use reqwest::Url;
use serde_json::Value;

use super::{check::body, names::plain_name};
use crate::{
    i18n::tr,
    subscriptions::{Account, CHATGPT_HEADERS, Plan},
};
use anlg_llm_client::SignIn as _;

const PATIENCE: Duration = Duration::from_secs(5);
const LONGEST_REASON: usize = 200;
/// Less than this and a meeting doesn't fit.
const SMALLEST_CONTEXT: u64 = 15_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Reason {
    Keyword,
    NotChat,
    Old,
    Snapshot,
    NoTools,
    NoText,
    NoCompletion,
    NotText,
    SmallContext,
}

impl Reason {
    pub fn text(self) -> SharedString {
        match self {
            Self::Keyword => tr("Contains common ignore keyword"),
            Self::NotChat => tr("Not a chat model"),
            Self::Old => tr("Old or deprecated model"),
            Self::Snapshot => tr("Date-specific snapshot"),
            Self::NoTools => tr("No tool support"),
            Self::NoText => tr("No text input support"),
            Self::NoCompletion => tr("No completion support"),
            Self::NotText => tr("Not an LLM type"),
            Self::SmallContext => tr("Context length too small"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    pub id: String,
    pub reads_images: bool,
    /// Why it is not among the ones to choose from.
    pub reasons: Vec<Reason>,
}

/// The models of a provider: the ones to choose from first, the best ones ahead.
pub type Listing = Vec<Listed>;

const KEYWORDS: &[&str] = &[
    "embed",
    "sora",
    "tts",
    "whisper",
    "dall-e",
    "audio",
    "image",
    "imagine",
    "veo",
    "lyria",
    "computer",
    "robotics",
    "realtime",
    "-live",
    "voice",
    "moderation",
    "codex",
    "transcribe",
    "translate",
    "search-api",
    "search-preview",
    "deep-research",
    "antigravity",
    "cyber",
    "daybreak",
];

/// The ones that come first in a list.
const BEST: &[&str] = &[
    r"^gpt-5\.6(?:-sol)?$",
    r"^gpt-5\.6-terra$",
    r"^gpt-5\.6-luna$",
    r"^gpt-5\.5$",
    r"^chat-latest$",
    r"^claude-fable-5[-.]1$",
    r"^claude-opus-5$",
    r"^claude-sonnet-(?:5|latest)$",
    r"^claude-fable-5$",
    r"^gpt-5\.4$",
    r"^gpt-5\.4-mini$",
    r"^gpt-5\.4-nano$",
    r"^claude-opus-4[-.]8$",
    r"^claude-haiku-4[-.]5(?:-\d{8})?$",
    r"^gemini-3\.8-flash$",
    r"^gemini-3\.7-flash$",
    r"^gemini-3\.6-flash$",
    r"^gemini-3\.5-flash-lite$",
    r"^gemini-3\.1-pro-preview$",
    r"^gemini-3\.5-flash$",
    r"^gemini-3\.1-flash-lite$",
    r"^grok-4\.6$",
    r"^grok-4\.5$",
    r"^grok-4\.3$",
    r"^mistral-medium-(?:3[-.]5|2604)",
    r"^(?:mistral-small-4|mistral-small-latest|mistral-small-2603)",
    r"^(?:mistral-large-3|mistral-large-2512)",
    r"^ministral-(?:3|14b-2512|8b-2512|3b-2512)",
    r"^kimi-k3$",
    r"^deepseek-v4-(?:pro|flash)$",
    r"^glm-5\.3$",
    r"^muse-spark-1\.3$",
];

const NOT_CHAT: &[&str] = &[
    r"^o\d",
    r"^gpt-4o-",
    r"^gpt-4\.1",
    r"^ft:",
    r"^nano-banana",
    r"^grok-(?:build|code-fast)",
    r"multi-agent",
];

const OLD: &[&str] = &[
    r"^gpt-3\.5",
    r"^gpt-4",
    r"^gpt-5($|-)",
    r"^gpt-5\.[1-3]($|-)",
    r"^(davinci|babbage|curie|ada)(-|$)",
    r"^claude-(2|3|instant)",
    r"^claude-opus-4($|[-.][^8]|[-.]8[^-.])",
    r"^claude-sonnet-4($|[-.])",
    r"^claude-haiku-4($|[-.][^5]|[-.]5[^-.])",
    r"^gemini-(1|2)(\.|-)",
    r"^gemini-3-",
    r"^(open-)?mistral-(7b|nemo)(-|$)",
    r"^open-mixtral",
    r"^mistral-large-(24|240|241|2502|2508)",
    r"^mistral-medium-(2505|2508|3[.-]1)($|-)",
    r"^mistral-small-(3|2503|2506)($|-)",
    r"^magistral-(small|medium)-\d{4}($|-)",
    r"^devstral-",
    r"^(pixtral|voxtral-mini-2507|mistral-saba|codestral-2501)",
    r"^ministral-(3b|8b)-24",
    r"^grok-[23]($|-)",
    r"^grok-4($|-)",
    r"^deepseek-(chat|reasoner)$",
    r"^deepseek-(v3|r1)",
    r"^(kimi-latest|kimi-thinking-preview|moonshot-v1)",
    r"^kimi-k2($|-|[.p]5($|-))",
    r"^glm-4",
    r"^glm-5($|-|[.p]1($|-))",
    r"^command-r(-plus)?(-|$)",
    r"^command(-light)?$",
    r"^c4ai-aya",
    r"^llama-?3[.-]",
    r"^llama-?4-",
    r"^llama-guard",
    r"^qwen-(3|max|plus|flash|turbo)",
    r"^qwen(2|3-)",
    r"^(qwq|qvq)-",
];

macro_rules! patterns {
    ($name:ident, $patterns:expr) => {
        static $name: LazyLock<RegexSet> =
            LazyLock::new(|| RegexSet::new($patterns).expect("valid patterns"));
    };
}
macro_rules! pattern {
    ($name:ident, $pattern:literal) => {
        static $name: LazyLock<Regex> =
            LazyLock::new(|| Regex::new($pattern).expect("a valid pattern"));
    };
}
patterns!(IS_BEST, BEST);
patterns!(IS_NOT_CHAT, NOT_CHAT);
patterns!(IS_OLD, OLD);
patterns!(
    IS_SNAPSHOT,
    [r"-\d{4}-\d{2}-\d{2}", r"-\d{8}$", r"-20\d{2}$"]
);
// The app reads answers as they are written, which these can't do.
pattern!(WRITES_AT_ONCE, r"^gpt-\d+(?:\.\d+)*-pro(?:$|-)");
pattern!(
    TEXT_ONLY,
    r"(?i)(?:^|[/:\-.])(?:gpt-3\.5|claude-2|claude-instant|davinci|babbage|curie|ada|dall-e|sora|gpt-image|image-generation|embed|embedding|whisper|tts|transcribe|moderation|realtime|computer)(?:$|[/:\-.])"
);
pattern!(
    SEES,
    r"(?i)(?:gpt-4o|gpt-4\.1|gpt-5|chat-latest|claude-3|claude-sonnet|claude-opus|claude-haiku|claude-fable|claude-mythos|gemini|grok-4|kimi-k3|glm-5\.3-flash|pixtral|vision|vl|llava|llama-3\.2-vision|llama3\.2-vision|moondream|minicpm-v|internvl|qwen(?:2|2\.5|3)?-vl|gemma-3|gemma3)"
);
pattern!(
    TRANSCRIBES,
    r"(?i)whisper|transcri|(?:^|[^a-z])(?:asr|stt)(?:[^a-z]|$)|nova-[23]|scribe"
);

const CLOUDFLARE: &[(&str, bool)] = &[
    ("@cf/moonshotai/kimi-k2.7-code", true),
    ("@cf/zai-org/glm-5.2", false),
    ("@cf/moonshotai/kimi-k2.6", true),
    ("@cf/zai-org/glm-4.7-flash", false),
    ("@cf/openai/gpt-oss-120b", false),
    ("@cf/meta/llama-4-scout-17b-16e-instruct", true),
    ("@cf/google/gemma-4-26b-a4b-it", true),
    ("@cf/nvidia/nemotron-3-120b-a12b", false),
    ("@cf/openai/gpt-oss-20b", false),
    ("@cf/qwen/qwen3-30b-a3b-fp8", false),
    ("@cf/mistralai/mistral-small-3.1-24b-instruct", false),
    ("@cf/meta/llama-3.3-70b-instruct-fp8-fast", false),
];

const VERTEX: &[(&str, bool)] = &[
    ("google/gemini-3.8-flash", true),
    ("google/gemini-3.7-flash", true),
    ("google/gemini-3.6-flash", true),
    ("google/gemini-3.5-flash-lite", true),
    ("google/gemini-3.1-pro-preview", true),
    ("google/gemini-3.5-flash", true),
    ("google/gemini-3.1-flash-lite", true),
];

/// Whether a model whose provider doesn't say it reads pictures too.
pub fn sees_by_name(id: &str) -> bool {
    !TEXT_ONLY.is_match(id) && SEES.is_match(id)
}

fn reasons_of(id: &str, of: &[Reason]) -> Vec<Reason> {
    let name = plain_name(id);
    let has = |reason: &Reason| match reason {
        Reason::Keyword => {
            let id = id.to_lowercase();
            KEYWORDS.iter().any(|word| id.contains(word))
        }
        Reason::NotChat => IS_NOT_CHAT.is_match(&name) || id.to_lowercase().starts_with("ft:"),
        Reason::Old => IS_OLD.is_match(&name),
        Reason::Snapshot => IS_SNAPSHOT.is_match(id),
        _ => false,
    };
    of.iter().copied().filter(has).collect()
}

fn listed(id: &str, reads_images: Option<bool>, reasons: Vec<Reason>) -> Listed {
    Listed {
        id: id.to_owned(),
        reads_images: reads_images.unwrap_or_else(|| sees_by_name(id)),
        reasons,
    }
}

fn by_name(id: &str) -> Listed {
    let of = [
        Reason::Keyword,
        Reason::NotChat,
        Reason::Old,
        Reason::Snapshot,
    ];
    listed(id, None, reasons_of(id, &of))
}

/// The best ones first, then by name.
fn sort(models: &mut Listing) {
    models.sort_by_cached_key(|model| {
        let best = IS_BEST.matches(&plain_name(&model.id)).iter().next();
        (
            !model.reasons.is_empty(),
            best.unwrap_or(BEST.len()),
            model.id.to_lowercase(),
        )
    });
}

fn has(list: &Value, name: &str) -> bool {
    list.as_array()
        .is_some_and(|list| list.iter().any(|it| it == name))
}

fn items<'a>(answer: &'a Value, name: &str) -> anyhow::Result<&'a Vec<Value>> {
    answer[name].as_array().ok_or_else(unreadable)
}

fn unreadable() -> anyhow::Error {
    anyhow::anyhow!(tr(
        "The provider returned a model list Librelog can’t read."
    ))
}

/// Reads each of the `items`, whose name is in the field `id`.
fn read(items: &[Value], id: &str, read: impl Fn(&str, &Value) -> Listed) -> Listing {
    let items = items.iter();
    items
        .filter_map(|item| Some(read(item[id].as_str()?, item)))
        .collect()
}

struct Asker<'a> {
    http: &'a reqwest::Client,
    base: &'a str,
    key: &'a str,
}

impl Asker<'_> {
    async fn get(&self, url: String, headers: &[(&'static str, &str)]) -> anyhow::Result<Value> {
        let mut request = self.http.get(url);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        answer_of(request).await
    }

    /// With the key, when there is one, as most take it.
    async fn list(&self, url: String) -> anyhow::Result<Value> {
        let mut request = self.http.get(url);
        if !self.key.is_empty() {
            request = request.bearer_auth(self.key);
        }
        answer_of(request).await
    }

    async fn models(&self) -> anyhow::Result<Value> {
        self.list(format!("{}/models", self.base)).await
    }

    async fn ollama(&self) -> anyhow::Result<Listing> {
        let host = self.base.strip_suffix("/v1").unwrap_or(self.base);
        let (all, running) = futures::join!(
            self.get(format!("{host}/api/tags"), &[]),
            self.get(format!("{host}/api/ps"), &[]),
        );
        let running = running.unwrap_or_default();
        let running: HashSet<_> = running["models"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|model| model["name"].as_str())
            .collect();
        let all = all?;
        let names = items(&all, "models")?.iter();
        let mut models = Listing::new();
        for name in names.filter_map(|model| model["name"].as_str()) {
            let request = self.http.post(format!("{host}/api/show"));
            let body = serde_json::json!({ "model": name }).to_string();
            let about = answer_of(request.body(body)).await.unwrap_or_default();
            let can = |what| has(&about["capabilities"], what);
            let mut reasons = Vec::new();
            if !can("completion") {
                reasons.push(Reason::NoCompletion);
            }
            if !can("tools") {
                reasons.push(Reason::NoTools);
            }
            models.push(listed(name, Some(can("vision")), reasons));
        }
        models.sort_by_cached_key(|model| {
            let waits = !running.contains(&*model.id);
            (!model.reasons.is_empty(), waits, model.id.to_lowercase())
        });
        Ok(models)
    }

    async fn lmstudio(&self) -> anyhow::Result<Listing> {
        let answer = match self.list(lmstudio_models(self.base)).await {
            Ok(answer) if answer["models"].is_array() => answer,
            _ => {
                let mut models = read(items(&self.models().await?, "data")?, "id", |id, _| {
                    by_name(id)
                });
                sort(&mut models);
                return Ok(models);
            }
        };
        let mut all: Vec<_> = items(&answer, "models")?.iter().collect();
        let waits = |model: &&Value| {
            model["loaded_instances"]
                .as_array()
                .is_none_or(Vec::is_empty)
        };
        all.sort_by_key(waits);
        let mut models: Listing = all
            .into_iter()
            .filter_map(|model| {
                let mut reasons = Vec::new();
                if model["type"] != "llm" {
                    reasons.push(Reason::NotText);
                } else {
                    if model["capabilities"]["trained_for_tool_use"] == false {
                        reasons.push(Reason::NoTools);
                    }
                    if model["max_context_length"].as_u64() <= Some(SMALLEST_CONTEXT) {
                        reasons.push(Reason::SmallContext);
                    }
                }
                let sees = model["capabilities"]["vision"] == true;
                Some(listed(model["key"].as_str()?, Some(sees), reasons))
            })
            .collect();
        models.sort_by_key(|model| !model.reasons.is_empty());
        Ok(models)
    }

    /// The name of each model, what it is for and whether it reads pictures, as
    /// far as the proxy says.
    async fn litellm(&self) -> anyhow::Result<Vec<(String, Option<String>, Option<bool>)>> {
        let base = self.base.trim_end_matches('/');
        let Ok(answer) = self.list(format!("{base}/model/info")).await else {
            return self.litellm_names().await;
        };
        let Some(all) = answer["data"].as_array() else {
            return self.litellm_names().await;
        };
        let mut models: Vec<(String, Option<String>, Option<bool>)> = Vec::new();
        for model in all {
            let Some(name) = model["model_name"].as_str() else {
                continue;
            };
            let mode = model["model_info"]["mode"].as_str().map(str::to_owned);
            let sees = model["model_info"]["supports_vision"].as_bool();
            match models.iter_mut().find(|(known, _, _)| known == name) {
                Some(known) => {
                    known.1 = known.1.take().or(mode);
                    known.2 = known.2.or(sees);
                }
                None => models.push((name.to_owned(), mode, sees)),
            }
        }
        Ok(models)
    }

    async fn litellm_names(&self) -> anyhow::Result<Vec<(String, Option<String>, Option<bool>)>> {
        let answer = self.models().await?;
        let names = items(&answer, "data")?.iter();
        Ok(names
            .filter_map(|model| Some((model["id"].as_str()?.to_owned(), None, None)))
            .collect())
    }

    async fn text(&self, provider: &str) -> anyhow::Result<Listing> {
        let fixed = |models: &[(&str, bool)]| {
            let models = models.iter();
            Ok(models
                .map(|(id, sees)| listed(id, Some(*sees), Vec::new()))
                .collect())
        };
        let common = [Reason::Keyword, Reason::Old];
        let mut models = match provider {
            "cloudflare_workers_ai" => return fixed(CLOUDFLARE),
            "google_vertex_ai" => return fixed(VERTEX),
            "kimi_code" => return fixed(&[("kimi-for-coding", false)]),
            "ollama" => return self.ollama().await,
            "lmstudio" => return self.lmstudio().await,
            "anthropic" => {
                let key = [("anthropic-version", "2023-06-01"), ("x-api-key", self.key)];
                let answer = self.get(format!("{}/models", self.base), &key).await?;
                read(items(&answer, "data")?, "id", |id, _| {
                    listed(id, None, reasons_of(id, &common))
                })
            }
            "azure_ai" => {
                let url = format!("{}/models", self.base.trim_end_matches('/'));
                let answer = self.get(url, &[("api-key", self.key)]).await?;
                read(items(&answer, "data")?, "id", |id, _| {
                    listed(id, None, reasons_of(id, &common))
                })
            }
            "azure_openai" => {
                let url = format!(
                    "{}/openai/models?api-version=2024-10-21",
                    self.base.trim_end_matches('/')
                );
                let answer = self.get(url, &[("api-key", self.key)]).await?;
                read(items(&answer, "data")?, "id", |id, model| {
                    let mut model_of = by_name(id);
                    let can = &model["capabilities"];
                    if can["chat_completion"] == false && can["completion"] == false {
                        model_of.reasons.push(Reason::NotChat);
                    }
                    model_of
                })
            }
            "google_generative_ai" => {
                let url = format!("{}/models", self.base);
                let answer = self.get(url, &[("x-goog-api-key", self.key)]).await?;
                read(items(&answer, "models")?, "name", |name, model| {
                    let mut listed = by_name(name.strip_prefix("models/").unwrap_or(name));
                    let methods = &model["supportedGenerationMethods"];
                    if methods.is_array() && !has(methods, "generateContent") {
                        listed.reasons.push(Reason::NoCompletion);
                    }
                    listed
                })
            }
            "mistral" => {
                let answer = self.models().await?;
                read(items(&answer, "data")?, "id", |id, model| {
                    let mut reasons = reasons_of(id, &common);
                    if model["capabilities"]["completion_chat"] != true {
                        reasons.push(Reason::NoCompletion);
                    }
                    let sees = model["capabilities"]["vision"] == true;
                    listed(id, Some(sees), reasons)
                })
            }
            "openrouter" => {
                let answer = self.models().await?;
                read(items(&answer, "data")?, "id", |id, model| {
                    let mut reasons =
                        reasons_of(id, &[Reason::Keyword, Reason::NotChat, Reason::Old]);
                    let reads = &model["architecture"]["input_modalities"];
                    if reads.is_array() && !has(reads, "text") {
                        reasons.push(Reason::NoText);
                    }
                    let takes = &model["supported_parameters"];
                    if takes.is_array() && !(has(takes, "tools") && has(takes, "tool_choice")) {
                        reasons.push(Reason::NoTools);
                    }
                    let sees = reads.is_array().then(|| has(reads, "image"));
                    listed(id, sees, reasons)
                })
            }
            "venice" => {
                let base = self.base.trim_end_matches('/');
                let answer = self.list(format!("{base}/models?type=text")).await?;
                let there: Vec<_> = items(&answer, "data")?
                    .iter()
                    .filter(|model| model["model_spec"]["offline"] != true)
                    .cloned()
                    .collect();
                read(&there, "id", |id, model| {
                    let other = model["type"] != "text";
                    let sees = &model["model_spec"]["capabilities"]["supportsVision"];
                    let reasons = other.then_some(Reason::NotText).into_iter().collect();
                    listed(id, Some(*sees == true), reasons)
                })
            }
            "litellm" => self
                .litellm()
                .await?
                .into_iter()
                .map(|(id, mode, sees)| match mode.as_deref() {
                    None => Listed {
                        reads_images: sees.unwrap_or_else(|| sees_by_name(&id)),
                        ..by_name(&id)
                    },
                    Some("chat" | "completion" | "responses") => listed(&id, sees, Vec::new()),
                    Some(_) => listed(&id, sees, vec![Reason::NotText]),
                })
                .collect(),
            // The person loaded these, old or not.
            "unsloth" => {
                let answer = self.models().await?;
                let mut models = read(items(&answer, "data")?, "id", |id, _| {
                    listed(id, None, reasons_of(id, &[Reason::Keyword]))
                });
                models.sort_by_key(|model| (!model.reasons.is_empty(), model.id.to_lowercase()));
                return Ok(models);
            }
            "cohere" => {
                let answer = self.models().await?;
                read(items(&answer, "data")?, "id", |id, _| {
                    let of = [Reason::Keyword, Reason::NotChat, Reason::Old];
                    listed(id, None, reasons_of(id, &of))
                })
            }
            _ => {
                let answer = self.models().await?;
                read(items(&answer, "data")?, "id", |id, _| by_name(id))
            }
        };
        sort(&mut models);
        Ok(models)
    }
}

async fn answer_of(request: reqwest::RequestBuilder) -> anyhow::Result<Value> {
    let answer = request.send().await.map_err(|error| {
        tracing::info!(%error, "a list of models was not read");
        anyhow::anyhow!(tr("Unknown error"))
    })?;
    let status = answer.status();
    let body = body(answer).await?;
    if status.is_success() {
        return serde_json::from_slice(&body).map_err(|_| unreadable());
    }
    let reason = reason_in(&String::from_utf8_lossy(&body));
    let code = status.as_u16();
    if reason.is_empty() {
        anyhow::bail!("HTTP {code}");
    }
    anyhow::bail!("HTTP {code} · {reason}")
}

/// What a provider says went wrong, in one line.
pub(super) fn reason_in(body: &str) -> String {
    let answer: Option<Value> = serde_json::from_str(body).ok();
    let said = answer.as_ref().map(|answer| {
        [
            &answer["error"]["message"],
            &answer["error"],
            &answer["message"],
            &answer["detail"],
        ]
        .into_iter()
        .filter_map(Value::as_str)
        .find(|text| !text.trim().is_empty())
        .unwrap_or_default()
    });
    let mut lines = said.unwrap_or(body).lines().map(str::trim);
    let line = lines.find(|line| !line.is_empty()).unwrap_or_default();
    line.chars().take(LONGEST_REASON).collect()
}

/// Where LM Studio tells everything about its models.
fn lmstudio_models(base: &str) -> String {
    let base = base.trim_end_matches('/');
    let root = base
        .strip_suffix("/api/v1")
        .or_else(|| base.strip_suffix("/v1"))
        .unwrap_or(base);
    format!("{root}/api/v1/models")
}

async fn patiently<T>(work: impl Future<Output = anyhow::Result<T>>) -> Result<T, SharedString> {
    match tokio::time::timeout(PATIENCE, work).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(error.to_string().into()),
        Err(_) => Err(tr("The provider didn’t answer within 5 seconds.")),
    }
}

/// The models that write.
pub async fn text_models(
    http: &reqwest::Client,
    provider: &str,
    base: &str,
    key: &str,
) -> Result<Listing, SharedString> {
    let asker = Asker { http, base, key };
    let mut models = patiently(asker.text(provider)).await?;
    models.retain(|model| !WRITES_AT_ONCE.is_match(&plain_name(&model.id)));
    Ok(models)
}

/// The models of a program that reads no pictures.
pub fn text_only(models: Vec<String>) -> Listing {
    let models = models.iter();
    models
        .map(|id| listed(id, Some(false), Vec::new()))
        .collect()
}

const CLAUDE_BETA: &str = "oauth-2025-04-20";
const CODEX_VERSION: &str = "0.145.0";

/// The ones to choose from when a subscription doesn't say its own.
fn usual_of(plan: Plan) -> &'static [&'static str] {
    match plan {
        Plan::Claude => &["claude-sonnet-5", "claude-opus-5", "claude-haiku-4-5"],
        Plan::ChatGpt => &[],
        Plan::Grok => &["grok-4.6", "grok-4.5", "grok-4.3"],
        Plan::Copilot => &["gpt-5.5", "claude-sonnet-5", "gemini-3.6-flash"],
    }
}

/// The models of a subscription, and what went wrong if the ones it has are not
/// known.
pub async fn plan_models(
    http: &reqwest::Client,
    plan: Plan,
    base: &str,
    account: &Account,
) -> (Listing, Option<SharedString>) {
    let asked = async {
        let access = account.access().await.map_err(anyhow::Error::msg)?;
        let base = base.trim_end_matches('/');
        let asker = Asker {
            http,
            base,
            key: &access.token,
        };
        let request = |path: &str| {
            let request = http.get(format!("{base}/{path}"));
            request.bearer_auth(&access.token)
        };
        match plan {
            Plan::Claude => {
                let request = request("models")
                    .header("anthropic-version", "2023-06-01")
                    .header("anthropic-beta", CLAUDE_BETA);
                let answer = answer_of(request).await?;
                let of = [Reason::Keyword, Reason::Old];
                let mut models = read(items(&answer, "data")?, "id", |id, _| {
                    listed(id, None, reasons_of(id, &of))
                });
                sort(&mut models);
                Ok(models)
            }
            Plan::ChatGpt => {
                let mut request = request(&format!("models?client_version={CODEX_VERSION}"));
                for (name, value) in &access.headers {
                    if CHATGPT_HEADERS.iter().any(|(known, _)| known == name)
                        || *name == "chatgpt-account-id"
                    {
                        request = request.header(*name, value);
                    }
                }
                let answer = answer_of(request).await?;
                let all = items(&answer, "models")?.iter();
                let shown: Vec<_> = all
                    .filter(|model| model["visibility"] != "hide")
                    .cloned()
                    .collect();
                Ok(read(&shown, "slug", |id, _| listed(id, None, Vec::new())))
            }
            Plan::Copilot => {
                let mut request = request("models");
                for (name, value) in &access.headers {
                    request = request.header(*name, value);
                }
                let answer = answer_of(request).await?;
                let all = items(&answer, "data")?.iter();
                let shown: Vec<_> = all
                    .filter(|model| model["model_picker_enabled"] != false)
                    .cloned()
                    .collect();
                Ok(read(&shown, "id", |id, _| listed(id, None, Vec::new())))
            }
            Plan::Grok => asker.text(plan.id()).await,
        }
    };
    let (mut models, problem) = match patiently(asked).await {
        Ok(models) => (models, None),
        Err(why) => (Listing::new(), Some(why)),
    };
    models.retain(|model| !WRITES_AT_ONCE.is_match(&plain_name(&model.id)));
    if models.iter().all(|model| !model.reasons.is_empty()) {
        let usual = usual_of(plan).iter();
        models.splice(0..0, usual.map(|id| listed(id, None, Vec::new())));
    }
    (models, problem)
}

/// The models of a LiteLLM proxy that transcribe.
pub async fn speech_models(
    http: &reqwest::Client,
    base: &str,
    key: &str,
) -> Result<Vec<String>, SharedString> {
    let models = patiently(Asker { http, base, key }.litellm()).await?;
    let transcribes = |(id, mode, _): &(String, Option<String>, Option<bool>)| match mode {
        Some(mode) => mode == "audio_transcription",
        None => TRANSCRIBES.is_match(id),
    };
    let models = models.into_iter().filter(transcribes);
    Ok(models.map(|(id, _, _)| id).collect())
}

/// Whether a server of this computer answers.
pub async fn is_running(http: &reqwest::Client, provider: &str, base: &str, key: &str) -> bool {
    let base = base.trim_end_matches('/');
    let addresses = match provider {
        "ollama" => vec![Url::parse(base).map_or_else(
            |_| base.to_owned(),
            |_| format!("{}/api/version", base.strip_suffix("/v1").unwrap_or(base)),
        )],
        "lmstudio" => vec![lmstudio_models(base), format!("{base}/models")],
        _ => vec![format!("{base}/models")],
    };
    let look = async {
        for address in addresses {
            let mut request = http.get(address);
            if !key.is_empty() && provider != "ollama" {
                request = request.bearer_auth(key);
            }
            if request
                .send()
                .await
                .is_ok_and(|it| it.status().is_success())
            {
                return true;
            }
        }
        false
    };
    tokio::time::timeout(PATIENCE, look).await.unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rules_are_the_ones_of_the_current_app() {
        let source = include_str!("../../../desktop/src/settings/ai/shared/list-common.ts");
        let words = source.split_once("commonIgnoreKeywords = [").unwrap().1;
        let words = words.split_once("] as const").unwrap().0;
        let words: Vec<_> = words
            .lines()
            .filter_map(|line| line.trim().strip_prefix('"')?.split('"').next())
            .collect();
        assert_eq!(words, KEYWORDS);
        let best = source.split_once("modelPriorityPatterns = [").unwrap().1;
        let best = best.split_once("] as const").unwrap().0;
        let best: Vec<_> = best
            .lines()
            .filter_map(|line| line.trim().strip_prefix(r"/(?:^|\/)")?.strip_suffix("/,"))
            .map(|pattern| format!("^{pattern}"))
            .collect();
        assert_eq!(best, BEST);
        let sees = include_str!("../../../desktop/src/settings/ai/shared/model-capabilities.ts");
        for pattern in [&TEXT_ONLY, &SEES] {
            assert!(sees.contains(&pattern.as_str()[4..]), "{pattern:?}");
        }
        let cloudflare =
            include_str!("../../../desktop/src/settings/ai/shared/list-cloudflare-workers-ai.ts");
        for (model, sees) in CLOUDFLARE {
            let times = cloudflare.matches(&format!("\"{model}\"")).count();
            assert_eq!(times, 1 + usize::from(*sees), "{model}");
        }
    }

    #[test]
    fn what_does_not_write_is_set_apart() {
        for (id, reasons) in [
            ("gpt-5.6", vec![]),
            ("claude-opus-4-8", vec![]),
            ("claude-opus-4.8", vec![]),
            ("anthropic/claude-opus-4.1", vec![Reason::Old]),
            ("claude-opus-4", vec![Reason::Old]),
            ("claude-haiku-4-5", vec![]),
            ("claude-haiku-4-5-20251001", vec![Reason::Snapshot]),
            ("gpt-5-mini", vec![Reason::Old]),
            ("text-embedding-4", vec![Reason::Keyword]),
            ("o3", vec![Reason::NotChat]),
        ] {
            assert_eq!(by_name(id).reasons, reasons, "{id}");
        }
        let mut models: Listing = ["zeta", "gpt-4", "claude-opus-5", "alpha", "gpt-5.6"]
            .iter()
            .map(|id| by_name(id))
            .collect();
        sort(&mut models);
        let ids: Vec<_> = models.iter().map(|model| &*model.id).collect();
        assert_eq!(ids, ["gpt-5.6", "claude-opus-5", "alpha", "zeta", "gpt-4"]);
        assert!(sees_by_name("gemini-3.8-flash") && !sees_by_name("whisper-1"));
    }
}
