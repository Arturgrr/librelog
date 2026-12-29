use std::sync::{Arc, LazyLock};

use anlg_db_core::Db;
use anlg_llm_client::{Effort, Model, Program, Protocol, Through};
use anlg_local_llm::LlmModel;
use anyhow::Context as _;
use regex::Regex;
use serde::Deserialize;
use serde_json::Value;

use super::{
    settings::Settings,
    speech::{Keys, chosen, read_key},
};
use crate::subscriptions::{
    ANTIGRAVITY, APPLE, Account, Apple, Cli, Credential, LOCAL_CLI, Plan, Web,
};

/// Where each provider answers unless the person chose another address. The
/// ones left out have no address of their own.
const ADDRESSES: &[(&str, &str)] = &[
    (
        "alibaba_cloud",
        "https://dashscope-intl.aliyuncs.com/compatible-mode/v1",
    ),
    ("anthropic", "https://api.anthropic.com/v1"),
    ("cerebras", "https://api.cerebras.ai/v1"),
    ("chatgpt", "https://chatgpt.com/backend-api/codex"),
    ("claude", "https://api.anthropic.com/v1"),
    ("cohere", "https://api.cohere.ai/compatibility/v1"),
    ("deepseek", "https://api.deepseek.com"),
    ("fireworks", "https://api.fireworks.ai/inference/v1"),
    ("github_copilot", "https://api.githubcopilot.com"),
    (
        "google_generative_ai",
        "https://generativelanguage.googleapis.com/v1beta",
    ),
    ("grok", "https://api.x.ai/v1"),
    ("groq", "https://api.groq.com/openai/v1"),
    ("kimi_code", "https://api.kimi.com/coding/v1"),
    ("lmstudio", "http://127.0.0.1:1234/v1"),
    ("meta", "https://api.meta.ai/v1"),
    ("mistral", "https://api.mistral.ai/v1"),
    ("moonshot", "https://api.moonshot.ai/v1"),
    ("ollama", "http://127.0.0.1:11434/v1"),
    ("openai", "https://api.openai.com/v1"),
    ("openrouter", "https://openrouter.ai/api/v1"),
    ("scaleway", "https://api.scaleway.ai/v1"),
    ("siliconflow", "https://api.siliconflow.com/v1"),
    ("tinfoil", "https://inference.tinfoil.sh/v1"),
    ("together", "https://api.together.xyz/v1"),
    ("unsloth", "http://127.0.0.1:8888/v1"),
    ("venice", "https://api.venice.ai/api/v1"),
    ("xai", "https://api.x.ai/v1"),
    ("zai", "https://api.z.ai/api/paas/v4"),
];

/// The ones whose address is always the person's own.
const ADDRESSED: &[&str] = &[
    "amazon_bedrock",
    "azure_ai",
    "azure_openai",
    "cloudflare_workers_ai",
    "custom",
    "google_vertex_ai",
    "litellm",
];

const KEYLESS: &[&str] = &["litellm", "lmstudio", "ollama"];

/// The ones that run where their address says, which can be this computer.
const LOCAL: &[&str] = &["lmstudio", "ollama", "unsloth"];

/// The programs of the computer that answer, with no address or key.
const PROGRAMS: &[&str] = &[ANTIGRAVITY, APPLE];

/// The models that this app runs itself. Stands in for their address, which is
/// another one each time they start.
const BUILT_IN: &str = "builtin";
const BUILT_IN_ADDRESS: &str = "http://127.0.0.1/v1";

/// The models that only clean up dictations, and only when asked in their way.
pub fn is_cleanup_only(model: &str) -> bool {
    model.starts_with("openwhispr-text-edit-")
}

const LOCAL_CONTEXT: usize = 4_096;
const CUSTOM_CONTEXT: usize = 8_192;
const HOSTED_CONTEXT: usize = 128_000;
const ANTHROPIC_MAX_TOKENS: u32 = 64_000;

/// A text model, how to reach it and what was chosen for it.
#[derive(Clone, Debug)]
pub struct TextModel {
    pub model: Model,
    /// This app runs it, and knows how to reach it when it is used.
    pub local: Option<LlmModel>,
    pub temperature: Option<f64>,
    pub top_p: Option<f64>,
    pub max_tokens: Option<u32>,
    /// How many tokens of question and answer fit in it.
    pub context: usize,
    /// It runs on the person's own machine, which can take minutes to start.
    pub slow_to_start: bool,
}

impl TextModel {
    pub fn runs_here(&self) -> bool {
        self.local.is_some()
            || runs_here(&self.model.provider, &self.model.model, &self.model.address)
    }

    /// It takes pictures, as far as its name tells.
    pub fn sees(&self) -> bool {
        static BLIND: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?i)(?:^|[/:\-.])(?:gpt-3\.5|claude-2|claude-instant|davinci|babbage|curie|ada|dall-e|sora|gpt-image|image-generation|embed|embedding|whisper|tts|transcribe|moderation|realtime|computer)(?:$|[/:\-.])").unwrap()
        });
        static SEES: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?i)(?:gpt-4o|gpt-4\.1|gpt-5|chat-latest|claude-3|claude-sonnet|claude-opus|claude-haiku|claude-fable|claude-mythos|gemini|grok-4|kimi-k3|glm-5\.3-flash|pixtral|vision|vl|llava|moondream|minicpm-v|internvl|gemma-3|gemma3)").unwrap()
        });
        let name = &self.model.model;
        !BLIND.is_match(name) && SEES.is_match(name)
    }

    /// It only cleans up dictations.
    pub fn is_cleanup_only(&self) -> bool {
        self.local.is_some() && is_cleanup_only(&self.model.model)
    }

    /// The size of a long answer. Only Anthropic has to be told one.
    pub fn answer_limit(&self) -> Option<u32> {
        let needed = self.model.protocol == Protocol::Anthropic;
        self.max_tokens.or(needed.then_some(ANTHROPIC_MAX_TOKENS))
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ModelError {
    #[error("AI is off")]
    Off,
    #[error("no AI provider is set up")]
    NotSetUp,
    #[error("{0} does not run in this app")]
    NotHere(String),
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

/// The models that write summaries: the chosen one and the one that takes over
/// when it fails.
pub struct Writers {
    pub model: TextModel,
    pub fallback: Option<TextModel>,
    pub http: reqwest::Client,
}

/// `this_time` is the provider and the model to use instead of the chosen one.
pub async fn load_writers(
    db: &Db,
    keys: &Keys,
    this_time: Option<(String, String)>,
) -> Result<Writers, ModelError> {
    let settings = Arc::new(Settings::load(db).await?);
    let keys = keys.clone();
    tokio::task::spawn_blocking(move || {
        if settings.is_on("intelligence_disabled") {
            return Err(ModelError::Off);
        }
        let choice = |provider: &str, model: &str| (settings.text(provider), settings.text(model));
        let chosen_one = choice("current_llm_provider", "current_llm_model");
        let main = this_time.unwrap_or_else(|| chosen_one.clone());
        let spare = choice("summary_fallback_provider", "summary_fallback_model");
        let effort = (main == chosen_one)
            .then(|| chosen::<Option<Effort>>(&settings.text("current_llm_reasoning_effort")))
            .flatten();
        let writes = |model: TextModel| {
            if model.is_cleanup_only() {
                Err(ModelError::NotSetUp)
            } else {
                Ok(model)
            }
        };
        let model = reach(&settings, &keys, &main, effort).and_then(writes)?;
        let fallback = (spare != main)
            .then(|| reach(&settings, &keys, &spare, None).and_then(writes).ok())
            .flatten();
        Ok(Writers {
            http: client(
                &settings,
                [Some(&model), fallback.as_ref()].into_iter().flatten(),
            )?,
            model,
            fallback,
        })
    })
    .await
    .context("look for the model")?
}

/// The model of the assistant: its own, or else the one chosen for everything.
pub struct AssistantModel {
    pub model: TextModel,
    pub http: reqwest::Client,
}

fn assistant_choice(settings: &Settings) -> (String, String) {
    let choice = |of: &str| {
        let text = |what: &str| settings.text(&format!("{of}_{what}"));
        Some((text("provider"), text("model")))
            .filter(|(one, other)| !one.is_empty() && !other.is_empty() && !is_cleanup_only(other))
    };
    choice("assistant_llm")
        .or_else(|| choice("current_llm"))
        .unwrap_or_default()
}

pub async fn load_assistant(db: &Db, keys: &Keys) -> Result<AssistantModel, ModelError> {
    let settings = Settings::load(db).await?;
    let keys = keys.clone();
    tokio::task::spawn_blocking(move || {
        if settings.is_on("intelligence_disabled") {
            return Err(ModelError::Off);
        }
        let choice = assistant_choice(&settings);
        let main = (
            settings.text("current_llm_provider"),
            settings.text("current_llm_model"),
        );
        // The effort was chosen for the main model.
        let effort = (choice == main)
            .then(|| chosen(&settings.text("current_llm_reasoning_effort")))
            .flatten();
        let model = reach(&settings, &keys, &choice, effort)?;
        let http = client(&settings, std::iter::once(&model))?;
        Ok(AssistantModel { model, http })
    })
    .await
    .context("look for the model")?
}

/// The model of the recaps of the screen. What is on it goes only where the
/// person chose, so no other model takes its place.
pub async fn load_recap_writer(db: &Db, keys: &Keys) -> Result<AssistantModel, ModelError> {
    let settings = Settings::load(db).await?;
    let keys = keys.clone();
    tokio::task::spawn_blocking(move || {
        let choice = recap_choice(&settings).ok_or(ModelError::NotSetUp)?;
        let main = (
            settings.text("current_llm_provider"),
            settings.text("current_llm_model"),
        );
        let effort = (choice == main)
            .then(|| chosen(&settings.text("current_llm_reasoning_effort")))
            .flatten();
        let model = reach(&settings, &keys, &choice, effort)?;
        let http = client(&settings, std::iter::once(&model))?;
        Ok(AssistantModel { model, http })
    })
    .await
    .context("look for the model")?
}

fn recap_choice(settings: &Settings) -> Option<(String, String)> {
    let text = |what: &str| settings.text(&format!("screen_memory_recap_{what}"));
    Some((text("provider"), text("model"))).filter(|(provider, model)| {
        !settings.is_on("intelligence_disabled")
            && !provider.is_empty()
            && !model.is_empty()
            && !is_cleanup_only(model)
    })
}

/// Whether the recaps have a model that keeps what it is told on this computer.
/// None without a model.
pub fn recaps_stay_here(settings: &Settings) -> Option<bool> {
    let (provider, model) = recap_choice(settings)?;
    let saved = settings.provider("llm", &provider);
    let address = saved
        .and_then(|saved| saved.get("base_url")?.as_str())
        .map(str::trim)
        .filter(|address| !address.is_empty())
        .or(text_address(&provider));
    Some(provider == BUILT_IN || runs_here(&provider, &model, address.unwrap_or_default()))
}

/// Whether the assistant has a model, without asking for its key.
pub fn has_assistant_model(settings: &Settings) -> bool {
    !settings.is_on("intelligence_disabled") && !assistant_choice(settings).1.is_empty()
}

/// The models that work on dictations: the one that cleans them up, which can be
/// their own, and the chosen one, which does what the person asks for.
#[derive(Clone, Default)]
pub struct DictationWriters {
    pub cleanup: Option<TextModel>,
    pub main: Option<TextModel>,
    pub audio: Option<AudioWriter>,
    pub http: reqwest::Client,
}

/// A model that hears a dictation and writes its text in one step.
#[derive(Clone)]
pub struct AudioWriter {
    pub model: TextModel,
    pub http: reqwest::Client,
}

impl AudioWriter {
    fn find(settings: &Settings, keys: &Keys) -> Option<Self> {
        let choice = (
            settings.text("dictation_audio_model_provider"),
            settings.text("dictation_audio_model"),
        );
        if !matches!(&*choice.0, "google_generative_ai" | "openai") || choice.1.is_empty() {
            return None;
        }
        let model = reach(settings, keys, &choice, None)
            .inspect_err(|error| tracing::debug!(%error, "no audio model for dictations"))
            .ok()?;
        let http = client(settings, std::iter::once(&model)).ok()?;
        Some(Self { model, http })
    }
}

/// Whether a model can be told a recording, by its name.
pub fn hears_audio(provider: &str, model: &str) -> bool {
    let name = model.rsplit('/').next().unwrap_or_default().to_lowercase();
    match provider {
        "google_generative_ai" => {
            const OTHERS: [&str; 5] = ["embedding", "image", "tts", "live", "transcribe"];
            name.starts_with("gemini") && !OTHERS.iter().any(|other| name.contains(other))
        }
        "openai" => name.split('-').any(|part| part == "audio"),
        _ => false,
    }
}

impl DictationWriters {
    pub async fn load(db: &Db, keys: &Keys) -> anyhow::Result<Self> {
        let settings = Settings::load(db).await?;
        let keys = keys.clone();
        tokio::task::spawn_blocking(move || Self::find(&settings, &keys)).await?
    }

    pub(super) fn find(settings: &Settings, keys: &Keys) -> anyhow::Result<Self> {
        if settings.is_on("intelligence_disabled") {
            return Ok(Self::default());
        }
        let find = |name: &str, effort| {
            let choice = (
                settings.text(&format!("{name}_provider")),
                settings.text(&format!("{name}_model")),
            );
            reach(settings, keys, &choice, effort)
                .inspect_err(|error| tracing::debug!(%error, name, "no model for dictations"))
                .ok()
        };
        let main = find(
            "current_llm",
            chosen(&settings.text("current_llm_reasoning_effort")),
        )
        .filter(|model| !model.is_cleanup_only());
        // A short rewrite, which the chosen effort would only make slower.
        let cleanup = find("dictation_cleanup", None).or_else(|| main.clone());
        Ok(Self {
            audio: AudioWriter::find(settings, keys),
            http: client(settings, [&main, &cleanup].into_iter().flatten())?,
            cleanup,
            main,
        })
    }
}

/// Whether there is a model to write with, without asking for its key.
pub async fn has_text_model(db: &Db) -> anyhow::Result<bool> {
    let settings = Settings::load(db).await?;
    let chosen = |key| !settings.text(key).is_empty();
    Ok(!settings.is_on("intelligence_disabled")
        && chosen("current_llm_provider")
        && chosen("current_llm_model"))
}

/// Where the provider answers, unless it is at an address of the person's.
pub fn text_address(provider: &str) -> Option<&'static str> {
    let own = ADDRESSES.iter().find(|(name, _)| *name == provider);
    own.map(|(_, address)| *address)
}

pub fn text_takes_no_key(provider: &str) -> bool {
    KEYLESS.contains(&provider)
}

/// Whether the provider is a program of the person's own computer.
pub fn is_local_server(provider: &str) -> bool {
    LOCAL.contains(&provider)
}

/// Says hi to a model, to know that it answers. Slow: it reads its key.
pub fn greeting(
    settings: &Settings,
    keys: &Keys,
    choice: &(String, String),
) -> Result<impl Future<Output = Result<String, anlg_llm_client::Error>> + use<>, ModelError> {
    let model = reach(settings, keys, choice, None)?;
    let http = client(settings, std::iter::once(&model))?;
    let request = anlg_llm_client::Request {
        system: "If user says hi, respond with hello, without any other text.".into(),
        prompt: "Hi".into(),
        max_tokens: model.answer_limit(),
        ..Default::default()
    };
    Ok(async move { anlg_llm_client::answer(&http, &model.model, request).await })
}

fn reach(
    settings: &Settings,
    keys: &Keys,
    (provider, model): &(String, String),
    effort: Option<Effort>,
) -> Result<TextModel, ModelError> {
    if provider.is_empty() || model.is_empty() {
        return Err(ModelError::NotSetUp);
    }
    if provider == BUILT_IN {
        return built_in(settings, model, effort);
    }
    if runs_a_program(provider) || provider == LOCAL_CLI {
        return a_program(settings, provider, model);
    }
    let own = text_address(provider);
    if own.is_none() && !ADDRESSED.contains(&&**provider) {
        return Err(ModelError::NotHere(model.clone()));
    }
    let saved = settings.provider("llm", provider);
    let field = |name: &str| {
        let value = saved.and_then(|saved| saved.get(name)?.as_str());
        value.map(str::trim).filter(|value| !value.is_empty())
    };
    let address = field("base_url")
        .or(own)
        .ok_or(ModelError::NotSetUp)?
        .to_owned();
    let keyless = KEYLESS.contains(&&**provider);
    let key = match read_key(keys, &format!("llm:{provider}"), keyless)? {
        Some(key) => key.trim().to_owned(),
        // Older versions kept it beside the address.
        None => field("api_key").unwrap_or_default().to_owned(),
    };
    if key.is_empty() && !keyless {
        return Err(ModelError::NotSetUp);
    }
    let through = match (Plan::of(provider), Credential::read(&key)) {
        (Some(plan), Some(signed_in)) => {
            let web = Web::new(settings)?;
            let account = Account::new(plan, signed_in, keys.clone(), web);
            Some(Through::SignIn(Arc::new(account)))
        }
        (Some(Plan::Copilot), None) => return Err(ModelError::NotSetUp),
        _ if key.starts_with('{') => return Err(ModelError::NotSetUp),
        _ => None,
    };
    let key = if through.is_some() {
        String::new()
    } else {
        key
    };
    // Nothing tells its subscription how much to think.
    let effort = effort.filter(|_| provider != Plan::Claude.id());
    let on_this_computer = runs_here(provider, model, &address);
    let hidden = if on_this_computer {
        Vec::new()
    } else {
        anlg_pii::kinds_from_setting(Some(&settings.text("privacy_redact_kinds")))
            .map_err(anyhow::Error::msg)?
    };
    let limits = Limits::of(settings, provider, model);
    let local = LOCAL.contains(&&**provider);
    Ok(TextModel {
        temperature: limits.number("temperature", 0., 2.),
        top_p: limits.number("topP", 0., 1.),
        max_tokens: limits.whole("maxTokens", 1., 1_000_000.),
        context: limits
            .whole("contextWindow", 1_024., 10_000_000.)
            .map(|tokens| tokens as usize)
            .unwrap_or(match &**provider {
                _ if local => LOCAL_CONTEXT,
                "custom" => CUSTOM_CONTEXT,
                _ => HOSTED_CONTEXT,
            }),
        slow_to_start: local,
        local: None,
        model: Model {
            protocol: protocol_of(provider),
            provider: provider.clone(),
            model: model.clone(),
            address,
            key,
            effort,
            hidden,
            through,
        },
    })
}

/// Whether the provider is a program of the computer that answers what it is
/// asked, with no address or key.
pub fn runs_a_program(provider: &str) -> bool {
    PROGRAMS.contains(&provider)
}

fn a_program(settings: &Settings, provider: &str, model: &str) -> Result<TextModel, ModelError> {
    let apple = provider == APPLE;
    let program: Arc<dyn Program> = if apple {
        Arc::new(Apple)
    } else {
        Arc::new(Cli::of(provider, model))
    };
    let hidden = if apple {
        Vec::new()
    } else {
        anlg_pii::kinds_from_setting(Some(&settings.text("privacy_redact_kinds")))
            .map_err(anyhow::Error::msg)?
    };
    let limits = Limits::of(settings, provider, model);
    Ok(TextModel {
        temperature: limits.number("temperature", 0., 2.),
        top_p: limits.number("topP", 0., 1.),
        max_tokens: limits.whole("maxTokens", 1., 1_000_000.),
        context: limits
            .whole("contextWindow", 1_024., 10_000_000.)
            .map_or(if apple { LOCAL_CONTEXT } else { HOSTED_CONTEXT }, |it| {
                it as usize
            }),
        // Antigravity answers all at once, however long it takes.
        slow_to_start: true,
        local: None,
        model: Model {
            protocol: Protocol::OpenAiChat,
            provider: provider.to_owned(),
            model: model.to_owned(),
            address: String::new(),
            key: String::new(),
            effort: None,
            hidden,
            through: Some(Through::Program(program)),
        },
    })
}

fn built_in(
    settings: &Settings,
    model: &str,
    effort: Option<Effort>,
) -> Result<TextModel, ModelError> {
    let local: LlmModel =
        serde_json::from_value(model.into()).map_err(|_| ModelError::NotHere(model.to_owned()))?;
    let limits = Limits::of(settings, BUILT_IN, model);
    Ok(TextModel {
        temperature: limits.number("temperature", 0., 2.),
        top_p: limits.number("topP", 0., 1.),
        max_tokens: limits.whole("maxTokens", 1., 1_000_000.),
        // Its server says how much this computer has the memory for.
        context: limits
            .whole("contextWindow", 1_024., 10_000_000.)
            .map_or(usize::MAX, |tokens| tokens as usize),
        slow_to_start: true,
        local: Some(local),
        model: Model {
            protocol: Protocol::OpenAiChat,
            provider: BUILT_IN.into(),
            model: model.to_owned(),
            address: BUILT_IN_ADDRESS.into(),
            key: String::new(),
            effort,
            hidden: Vec::new(),
            through: None,
        },
    })
}

fn protocol_of(provider: &str) -> Protocol {
    match provider {
        "anthropic" | "claude" => Protocol::Anthropic,
        "google_generative_ai" => Protocol::Google,
        "openai" | "azure_openai" | "chatgpt" => Protocol::OpenAiResponses,
        _ => Protocol::OpenAiChat,
    }
}

/// Whether nothing that the model is told leaves this computer. Servers here can
/// be pointed elsewhere, and Ollama also has models that it runs in its cloud.
fn runs_here(provider: &str, model: &str, address: &str) -> bool {
    let model = model.to_lowercase();
    provider == APPLE
        || LOCAL.contains(&provider)
            && is_loopback(address)
            && !model.ends_with("-cloud")
            && !model.ends_with(":cloud")
}

fn is_loopback(address: &str) -> bool {
    match url::Url::parse(address)
        .ok()
        .as_ref()
        .and_then(url::Url::host)
    {
        Some(url::Host::Domain(name)) => name == "localhost" || name.ends_with(".localhost"),
        Some(url::Host::Ipv4(address)) => address.is_loopback(),
        Some(url::Host::Ipv6(address)) => address.is_loopback(),
        None => false,
    }
}

/// What the person set for one model.
struct Limits(Value);

impl Limits {
    fn of(settings: &Settings, provider: &str, model: &str) -> Self {
        let all: Value =
            serde_json::from_str(&settings.text("llm_model_parameters")).unwrap_or_default();
        Self(all[format!("{provider}:{model}")].clone())
    }

    /// Nothing when it is not between the two.
    fn number(&self, name: &str, least: f64, most: f64) -> Option<f64> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Written {
            Number(f64),
            Text(String),
        }
        let number = match Written::deserialize(&self.0[name]).ok()? {
            Written::Number(number) => number,
            Written::Text(text) => text.trim().parse().ok()?,
        };
        (least..=most).contains(&number).then_some(number)
    }

    fn whole(&self, name: &str, least: f64, most: f64) -> Option<u32> {
        self.number(name, least, most)
            .filter(|number| number.fract() == 0.)
            .map(|number| number as u32)
    }
}

fn client<'a>(
    settings: &Settings,
    models: impl Iterator<Item = &'a TextModel>,
) -> anyhow::Result<reqwest::Client> {
    http_client(settings, models.map(|it| &*it.model.address))
}

/// Reaches the providers through the proxy of the settings, and what is on this
/// computer without any.
pub fn http_client<'a>(
    settings: &Settings,
    mut addresses: impl Iterator<Item = &'a str>,
) -> anyhow::Result<reqwest::Client> {
    let mut builder = reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none());
    let (mode, proxy) = (
        settings.text("network_proxy"),
        settings.text("network_proxy_url"),
    );
    if mode == "direct" || addresses.all(is_loopback) {
        builder = builder.no_proxy();
    } else if mode == "custom" && !proxy.is_empty() {
        let here = reqwest::NoProxy::from_string("localhost,127.0.0.1,::1");
        builder = builder.proxy(
            reqwest::Proxy::all(proxy)
                .context("read the address of the proxy")?
                .no_proxy(here),
        );
    }
    Ok(builder.build()?)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::store::{Store, set_setting};

    #[test]
    fn the_providers_are_the_ones_of_the_current_app() {
        let source = include_str!("../../../desktop/src/settings/ai/llm/shared.tsx");
        let start = source.find("const _PROVIDERS").unwrap_or_default();
        let (mut provider, mut addresses) = ("", Vec::new());
        let (mut addressed, mut keyless, mut elsewhere) = (Vec::new(), Vec::new(), Vec::new());
        let mut has_address = false;
        for chunk in source[start..].split("    id: \"").skip(1) {
            provider = chunk.split('"').next().unwrap_or(provider);
            let address = chunk
                .split_once("baseUrl: \"")
                .and_then(|(_, rest)| rest.split('"').next());
            has_address |= address.is_some();
            let needs = chunk.split_once("requirements: [").unwrap().1;
            let needs = &needs[..needs.find("],\n").unwrap()];
            match address {
                Some(address) => addresses.push((provider, address)),
                None if needs.contains("base_url") => addressed.push(provider),
                None => elsewhere.push(provider),
            }
            if !needs.contains("api_key") && !elsewhere.contains(&provider) {
                keyless.push(provider);
            }
        }
        assert!(has_address);
        addresses.sort_unstable();
        for list in [&mut addressed, &mut keyless, &mut elsewhere] {
            list.sort_unstable();
        }
        assert_eq!(addresses, ADDRESSES);
        assert_eq!(addressed, ADDRESSED);
        assert_eq!(keyless, KEYLESS);
        elsewhere.retain(|provider| *provider != BUILT_IN);
        assert_eq!(elsewhere, PROGRAMS);
    }

    #[test]
    fn only_a_server_on_this_computer_is_told_everything() {
        let here = "http://127.0.0.1:11434/v1";
        for (provider, model, address, expected) in [
            ("ollama", "qwen3", here, true),
            ("ollama", "qwen3", "http://[::1]:1/v1", true),
            ("ollama", "gpt-oss:120b-Cloud", here, false),
            ("ollama", "glm:cloud", here, false),
            ("ollama", "qwen3", "http://192.168.0.4:11434/v1", false),
            ("ollama", "qwen3", "http://localhost.example.com/v1", false),
            ("custom", "qwen3", here, false),
        ] {
            assert_eq!(
                runs_here(provider, model, address),
                expected,
                "{model} at {address}"
            );
        }
    }

    #[test]
    fn the_model_is_the_one_chosen_in_the_current_app() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        store.block_on(|db| async move {
            let keys: Keys = Arc::new(|name| {
                Ok(match name {
                    "llm:anthropic" => Some(" secret ".to_owned()),
                    "llm:chatgpt" => Some(r#"{"type":"oauth"}"#.to_owned()),
                    _ => None,
                })
            });
            let choose = async |settings: &[(&str, Value)]| {
                for (key, value) in settings {
                    set_setting(&db, key, value.clone()).await.unwrap();
                }
            };
            let load = async || load_writers(&db, &keys, None).await;
            assert!(matches!(load().await, Err(ModelError::NotSetUp)));

            choose(&[
                ("current_llm_provider", json!("anthropic")),
                ("current_llm_model", json!("claude")),
                ("current_llm_reasoning_effort", json!("high")),
                ("summary_fallback_provider", json!("ollama")),
                ("summary_fallback_model", json!("qwen3")),
                (
                    "llm_model_parameters",
                    json!(r#"{"anthropic:claude":{"temperature":"0.5","topP":3,"maxTokens":900}}"#),
                ),
            ])
            .await;
            let writers = load().await.unwrap();
            let model = &writers.model;
            assert_eq!(model.model.protocol, Protocol::Anthropic);
            assert_eq!(model.model.key, "secret");
            assert_eq!(model.model.effort, Some(Effort::High));
            assert!(!model.model.hidden.is_empty());
            assert_eq!((model.temperature, model.top_p), (Some(0.5), None));
            assert_eq!(model.answer_limit(), Some(900));
            assert_eq!(model.context, HOSTED_CONTEXT);
            let fallback = writers.fallback.unwrap();
            assert!(fallback.model.hidden.is_empty() && fallback.slow_to_start);
            assert_eq!(fallback.model.effort, None);
            assert_eq!(fallback.context, LOCAL_CONTEXT);

            choose(&[("current_llm_provider", json!("openai"))]).await;
            assert!(matches!(load().await, Err(ModelError::NotSetUp)));
            choose(&[("current_llm_provider", json!("chatgpt"))]).await;
            assert!(matches!(load().await, Err(ModelError::NotSetUp)));
            choose(&[("intelligence_disabled", json!(true))]).await;
            assert!(matches!(load().await, Err(ModelError::Off)));
        });
    }
}
