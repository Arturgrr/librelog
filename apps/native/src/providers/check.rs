//! Whether an address and a key are right, asked in the way of each provider, as
//! `packages/provider-validation` does.

use std::{sync::LazyLock, time::Duration};

use gpui::SharedString;
use regex::Regex;
use reqwest::{Method, StatusCode, Url};
use serde_json::Value;

use super::Kind;
use crate::i18n::{fill, tr};

const PATIENCE: Duration = Duration::from_secs(8);
const LARGEST_ANSWER: usize = 8 * 1024 * 1024;
const LONGEST_KEY: usize = 8192;
const WRONG_KEY: &str = "librelog-invalid-key-verification";

#[derive(Clone, Copy, Debug, PartialEq, thiserror::Error)]
pub enum Trouble {
    #[error("not a key")]
    NotAKey,
    #[error("not an address")]
    NotAnAddress,
    #[error("the address has more than an address")]
    Credentials,
    #[error("not encrypted")]
    Insecure,
    #[error("the key was rejected")]
    Rejected,
    #[error("too many requests")]
    TooMany,
    #[error("nothing at the address")]
    NothingThere,
    #[error("the provider failed")]
    Provider,
    #[error("the answer doesn't confirm the key")]
    Unconfirmed,
    #[error("any key is taken")]
    AnyKey,
    #[error("no answer")]
    Network,
}

impl Trouble {
    /// It can be right and only not be confirmed now.
    pub fn passes(self) -> bool {
        matches!(self, Self::TooMany | Self::Provider | Self::Network)
    }

    pub fn text(self, name: &str, address: Option<&str>) -> SharedString {
        match self {
            Self::NotAKey => tr("Enter a valid API key."),
            Self::NotAnAddress => tr("Enter a valid base URL."),
            Self::Credentials => tr("Enter a base URL without credentials or query parameters."),
            Self::Insecure => tr("Use HTTPS for provider credentials."),
            Self::Rejected => tr(
                "The provider rejected this key or its permissions. Check the key and try again.",
            ),
            Self::TooMany => tr("The provider is rate limiting verification. Try again shortly."),
            Self::NothingThere => match address {
                Some(address) => fill(
                    fill(
                        tr("Nothing answered at this base URL. For {name} it’s {expected}."),
                        "name",
                        name,
                    ),
                    "expected",
                    address,
                ),
                None => tr(
                    "Nothing answered at this base URL. Check that it’s the provider’s API base URL.",
                ),
            },
            Self::Provider => {
                tr("The provider couldn’t check this key right now. Try again shortly.")
            }
            Self::Unconfirmed => {
                tr("The provider did not confirm this key. Check the key and connection.")
            }
            Self::AnyKey => tr(
                "This endpoint doesn’t support API key verification. Use an authenticated model-list endpoint.",
            ),
            Self::Network => tr("Couldn’t verify this key. Check your connection and try again."),
        }
    }
}

/// The ones that only find out whether the key is right when they transcribe.
const CHECKED_LATER: &[&str] = &[
    "alebex",
    "amazon_bedrock",
    "custom",
    "fishaudio",
    "gradium",
    "inworld",
    "modulate",
    "nvidia",
    "sarvam",
    "zoom_scribe",
];

pub fn is_checked_later(kind: Kind, provider: &str) -> bool {
    kind == Kind::Speech && CHECKED_LATER.contains(&provider)
}

/// The ones that transcribe at the addresses of OpenAI.
const LIKE_OPENAI: &[&str] = &[
    "aquavoice",
    "groq",
    "meta",
    "mistral",
    "openai",
    "openrouter",
    "scaleway",
    "siliconflow",
    "tinfoil",
    "together",
    "xai",
    "zai",
];

/// Where the API begins, for who pastes only the name of the server.
const PATHS: &[(&str, &str)] = &[
    ("api.anthropic.com", "/v1"),
    ("api.cerebras.ai", "/v1"),
    ("api.fireworks.ai", "/inference/v1"),
    ("api.groq.com", "/openai/v1"),
    ("api.mistral.ai", "/v1"),
    ("api.openai.com", "/v1"),
    ("api.together.xyz", "/v1"),
    ("api.x.ai", "/v1"),
    ("generativelanguage.googleapis.com", "/v1beta"),
    ("openrouter.ai", "/api/v1"),
];

macro_rules! pattern {
    ($name:ident, $pattern:literal) => {
        static $name: LazyLock<Regex> =
            LazyLock::new(|| Regex::new($pattern).expect("a valid pattern"));
    };
}
pattern!(SCHEME, r"(?i)^[a-z][a-z\d+.-]*:");
pattern!(BARE, r"^[\w-]+(?:\.[\w-]+)+(?::\d+)?(?:/|$)");
pattern!(
    OPENAI,
    r"/(?:chat/completions|completions|responses|models|embeddings|audio/(?:transcriptions|translations|speech))$"
);
pattern!(
    ANTHROPIC,
    r"/(?:messages(?:/count_tokens|/batches)?|models|complete)$"
);
pattern!(GOOGLE, r"/(?:openai|models)(?:/.*)?$");
pattern!(AZURE, r"/(?:deployments(?:/.*)?|v1(?:/.*)?|models)$");
pattern!(DEEPGRAM, r"/(?:listen|projects)$");

fn endpoints(kind: Kind, provider: &str) -> Option<&'static Regex> {
    match provider {
        "anthropic" => Some(&ANTHROPIC),
        "google_generative_ai" => Some(&GOOGLE),
        "azure_openai" => Some(&AZURE),
        "deepgram" => Some(&DEEPGRAM),
        "builtin" => None,
        _ if kind == Kind::Text || LIKE_OPENAI.contains(&provider) => Some(&OPENAI),
        _ => None,
    }
}

/// People paste the whole address of a request. Only where the API begins is
/// kept, and what goes after it is added to each request.
pub fn tidy_address(kind: Kind, provider: &str, address: &str) -> String {
    let mut text = address.trim().to_owned();
    if !SCHEME.is_match(&text) && BARE.is_match(&text) {
        text = format!("https://{text}");
    }
    let Ok(mut url) = Url::parse(&text) else {
        return text;
    };
    if !matches!(url.scheme(), "http" | "https") {
        return text;
    }
    let mut path = url.path().trim_end_matches('/').to_owned();
    if let Some(endpoints) = endpoints(kind, provider) {
        let without = endpoints.replace(&path, "").into_owned();
        if without != path {
            path = without;
            url.set_query(None);
            url.set_fragment(None);
        }
        if path.is_empty() {
            let known = PATHS.iter().find(|(host, _)| url.host_str() == Some(host));
            path = known.map_or(String::new(), |(_, path)| (*path).to_owned());
        }
    }
    url.set_path(&path);
    let text = url.to_string();
    if path.is_empty() && url.query().is_none() && url.fragment().is_none() {
        return text.trim_end_matches('/').to_owned();
    }
    text
}

/// What is asked and what a right key gets for it.
struct Question {
    url: String,
    method: Method,
    headers: Vec<(&'static str, String)>,
    body: Option<String>,
    confirms: fn(&Value) -> bool,
    /// The answer is only text.
    plain: bool,
    /// It also has to refuse a wrong key, or its answer proves nothing.
    refuses: bool,
    /// Being refused what it asks for already tells it from a wrong one.
    forbidden_is_right: bool,
}

fn lists_models(answer: &Value) -> bool {
    let failed = answer.get("error").is_some_and(|error| !error.is_null());
    !failed && (answer["data"].is_array() || answer["models"].is_array())
}

fn question(provider: &str, address: &str, key: &str) -> Result<Question, Trouble> {
    let base = address.trim_end_matches('/');
    let url = Url::parse(base).map_err(|_| Trouble::NotAnAddress)?;
    let host = url.host_str().unwrap_or_default();
    let origin = url.origin().ascii_serialization();
    let mut ask = Question {
        url: format!("{base}/models"),
        method: Method::GET,
        headers: vec![("authorization", format!("Bearer {key}"))],
        body: None,
        confirms: lists_models,
        plain: false,
        refuses: false,
        forbidden_is_right: false,
    };
    match provider {
        "anthropic" => {
            ask.refuses = host != "api.anthropic.com";
            ask.headers = vec![
                ("x-api-key", key.into()),
                ("anthropic-version", "2023-06-01".into()),
            ];
        }
        "google_generative_ai" => {
            ask.refuses = host != "generativelanguage.googleapis.com";
            ask.headers = vec![("x-goog-api-key", key.into())];
        }
        "azure_openai" => {
            let base = base.strip_suffix("/v1").unwrap_or(base);
            let base = base.strip_suffix("/openai").unwrap_or(base);
            ask.url = format!("{base}/openai/models?api-version=2024-10-21");
            ask.headers = vec![("api-key", key.into())];
        }
        "azure_ai" => ask.headers = vec![("api-key", key.into())],
        "azure_speech" => {
            ask.url = format!("{origin}/sts/v1.0/issueToken");
            ask.method = Method::POST;
            ask.headers = vec![("ocp-apim-subscription-key", key.into())];
            ask.body = Some(String::new());
            ask.plain = true;
            ask.confirms = |answer| {
                answer
                    .as_str()
                    .is_some_and(|text| text.split('.').count() == 3)
            };
        }
        "google_cloud" => {
            ask.url = format!("{base}/operations?pageSize=1");
            ask.refuses = host != "speech.googleapis.com";
            ask.confirms = |answer| {
                answer.is_object()
                    && answer.get("error").is_none()
                    && answer.get("operations").is_none_or(Value::is_array)
            };
        }
        "google_vertex_ai" => {
            ask.url = format!("{origin}/v1beta1/publishers/google/models?pageSize=1");
            ask.refuses = true;
            ask.confirms = |answer| answer["publisherModels"].is_array();
        }
        "corti" => {
            let region = match host {
                "api.eu.corti.app" => "eu",
                "api.us.corti.app" => "us",
                _ => return Err(Trouble::NotAnAddress),
            };
            let (id, secret) = key.split_once(':').ok_or(Trouble::NotAKey)?;
            if id.is_empty() || secret.is_empty() {
                return Err(Trouble::NotAKey);
            }
            let tenant = match url.path().replace('/', "") {
                tenant if tenant.is_empty() => "base".into(),
                tenant => tenant,
            };
            ask.url = format!(
                "https://auth.{region}.corti.app/realms/{tenant}/protocol/openid-connect/token"
            );
            ask.method = Method::POST;
            ask.headers = vec![("content-type", "application/x-www-form-urlencoded".into())];
            ask.body = Some(
                url::form_urlencoded::Serializer::new(String::new())
                    .append_pair("grant_type", "client_credentials")
                    .append_pair("client_id", id.trim())
                    .append_pair("client_secret", secret.trim())
                    .append_pair("scope", "openid")
                    .finish(),
            );
            ask.confirms = |answer| answer["access_token"].is_string();
        }
        "venice" => {
            ask.url = format!("{base}/api_keys/rate_limits");
            ask.refuses = host != "api.venice.ai";
            ask.confirms = |answer| answer["data"]["accessPermitted"] == true;
        }
        "openrouter" => {
            ask.url = format!("{base}/key");
            ask.confirms = |answer| answer["data"]["label"].is_string();
        }
        "deepgram" => {
            ask.url = format!("{base}/projects");
            ask.headers = vec![("authorization", format!("Token {key}"))];
            ask.confirms = |answer| answer["projects"].is_array();
        }
        "assemblyai" => {
            ask.url = format!("{base}/v2/transcript?limit=1");
            ask.headers = vec![("authorization", key.into())];
            ask.confirms = |answer| answer["transcripts"].is_array();
        }
        "siliconflow" => {
            ask.url = format!("{base}/user/info");
            ask.confirms = |answer| answer["status"] == true;
        }
        "xai" => {
            ask.url = format!("{base}/api-key");
            ask.confirms =
                |answer| answer["api_key_blocked"] == false && answer["api_key_disabled"] == false;
        }
        "cloudflare_workers_ai" => {
            ask.url = format!("{origin}/client/v4/user/tokens/verify");
            ask.confirms =
                |answer| answer["success"] == true && answer["result"]["status"] == "active";
        }
        "cartesia" => {
            ask.url = format!("{base}/voices?limit=1");
            ask.headers.push(("cartesia-version", "2025-04-16".into()));
            ask.refuses = true;
            ask.confirms = |answer| answer.is_array() || answer["data"].is_array();
        }
        "nari" => {
            ask.url = format!("{origin}/v1/voices?model=qwen3-tts");
            ask.refuses = true;
            ask.confirms = |answer| answer["object"] == "list" && answer["data"].is_array();
        }
        "wisprflow" => {
            ask.url = format!("{origin}/api/v1/dash/warmup_dash");
            ask.refuses = true;
            ask.confirms = |answer| answer["status"] == "warmed";
        }
        "speechify" => {
            ask.url = format!("{origin}/v1/voices");
            ask.forbidden_is_right = true;
            ask.confirms = |answer| answer["voices"].is_array();
        }
        "smallestai" => {
            ask.url = format!("{base}/waves/v1/voice-cloning");
            ask.refuses = true;
            ask.confirms = |answer| answer["data"].is_array();
        }
        "fireworks" => {
            ask.url = format!("{origin}/inference/v1/models");
            ask.refuses = true;
        }
        "deepseek" => {
            ask.url = format!("{base}/user/balance");
            ask.confirms = |answer| answer["is_available"].is_boolean();
        }
        "cohere" => {
            ask.url = format!("{origin}/v1/check-api-key");
            ask.method = Method::POST;
            ask.headers
                .push(("content-type", "application/json".into()));
            ask.body = Some("{}".into());
            ask.confirms = |answer| answer["valid"] == true;
        }
        "soniox" => {
            ask.url = format!("{base}/v1/transcriptions?limit=1");
            ask.confirms = |answer| answer["transcriptions"].is_array();
        }
        "speechmatics" => {
            ask.url = format!("{base}/jobs");
            ask.confirms = |answer| answer["jobs"].is_array();
        }
        "revai" => {
            ask.url = format!("{base}/account");
            ask.confirms = |answer| answer["id"].is_string();
        }
        "elevenlabs" => {
            ask.url = format!("{base}/v1/user");
            ask.headers = vec![("xi-api-key", key.into())];
            ask.confirms = |answer| answer["user_id"].is_string();
        }
        "gladia" => {
            ask.url = format!("{base}/v2/live?limit=1");
            ask.headers = vec![("x-gladia-key", key.into())];
            ask.confirms = |answer| answer["items"].is_array();
        }
        "pyannote" => {
            ask.url = format!("{base}/v1/test");
            ask.confirms = |answer| answer["status"] == "OK";
        }
        "dashscope" => {
            ask.url = format!("{base}/compatible-mode/v1/models");
            ask.refuses = true;
        }
        "openai" => ask.refuses = host != "api.openai.com",
        "groq" => ask.refuses = host != "api.groq.com",
        "mistral" => ask.refuses = host != "api.mistral.ai",
        _ => ask.refuses = true,
    }
    Ok(ask)
}

fn of_status(status: StatusCode) -> Trouble {
    match status.as_u16() {
        401 | 403 => Trouble::Rejected,
        429 => Trouble::TooMany,
        404 | 405 | 410 => Trouble::NothingThere,
        _ => Trouble::Provider,
    }
}

/// The body of an answer, unless it is longer than it should be.
pub(super) async fn body(mut answer: reqwest::Response) -> anyhow::Result<Vec<u8>> {
    let mut body = Vec::new();
    while let Some(chunk) = answer.chunk().await? {
        anyhow::ensure!(
            body.len() + chunk.len() <= LARGEST_ANSWER,
            "the answer is too long"
        );
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

async fn send(http: &reqwest::Client, ask: &Question) -> Result<reqwest::Response, Trouble> {
    let mut request = http.request(ask.method.clone(), &ask.url);
    for (name, value) in &ask.headers {
        request = request.header(*name, value);
    }
    if let Some(body) = &ask.body {
        request = request.body(body.clone());
    }
    request.send().await.map_err(|_| Trouble::Network)
}

/// Asks the provider whether the key is right.
pub async fn check(
    http: &reqwest::Client,
    kind: Kind,
    provider: &str,
    address: &str,
    key: &str,
) -> Result<(), Trouble> {
    let key = key.trim();
    let keyless = kind == Kind::Speech && provider == "nvidia";
    if (key.is_empty() && !keyless)
        || key.len() > LONGEST_KEY
        || key.contains(|letter: char| letter.is_control())
    {
        return Err(Trouble::NotAKey);
    }
    let url = Url::parse(address).map_err(|_| Trouble::NotAnAddress)?;
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(Trouble::Credentials);
    }
    let here = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    if url.scheme() != "https" && !(url.scheme() == "http" && here) {
        return Err(Trouble::Insecure);
    }
    if is_checked_later(kind, provider) {
        return Ok(());
    }
    let ask = question(provider, address, key)?;
    let work = async {
        let answer = send(http, &ask).await?;
        let status = answer.status();
        if !(ask.forbidden_is_right && status == StatusCode::FORBIDDEN) {
            if !status.is_success() {
                return Err(of_status(status));
            }
            let body = body(answer).await.map_err(|_| Trouble::Network)?;
            let value = if ask.plain {
                Value::String(String::from_utf8_lossy(&body).into_owned())
            } else {
                // A web page and not an API.
                serde_json::from_slice(&body).map_err(|_| Trouble::NothingThere)?
            };
            if !(ask.confirms)(&value) {
                return Err(Trouble::Unconfirmed);
            }
        }
        if ask.refuses {
            let status = send(http, &question(provider, address, WRONG_KEY)?)
                .await?
                .status();
            match of_status(status) {
                Trouble::Rejected => {}
                _ if status.is_success() => return Err(Trouble::AnyKey),
                trouble => return Err(trouble),
            }
        }
        Ok(())
    };
    tokio::time::timeout(PATIENCE, work)
        .await
        .unwrap_or(Err(Trouble::Network))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_where_the_api_begins_is_kept() {
        for (kind, provider, pasted, kept) in [
            (
                Kind::Text,
                "anthropic",
                "api.anthropic.com/v1/messages",
                "https://api.anthropic.com/v1",
            ),
            (
                Kind::Text,
                "openai",
                "https://api.openai.com/",
                "https://api.openai.com/v1",
            ),
            (
                Kind::Text,
                "custom",
                " http://localhost:4000/v1/chat/completions?a=1 ",
                "http://localhost:4000/v1",
            ),
            (
                Kind::Text,
                "azure_openai",
                "https://x.openai.azure.com/openai/deployments/a/chat?api-version=1",
                "https://x.openai.azure.com/openai",
            ),
            (
                Kind::Speech,
                "deepgram",
                "https://api.deepgram.com/v1/listen?model=nova-3",
                "https://api.deepgram.com/v1",
            ),
            (
                Kind::Speech,
                "soniox",
                "https://api.soniox.com/",
                "https://api.soniox.com",
            ),
            (Kind::Speech, "custom", "not an address", "not an address"),
        ] {
            assert_eq!(tidy_address(kind, provider, pasted), kept, "{pasted}");
        }
    }

    #[test]
    fn the_lists_are_the_ones_of_the_current_app() {
        let source = include_str!("../../../../packages/provider-validation/src/index.ts");
        let part = |from: &str, to: &str| {
            let rest = source.split_once(from).unwrap().1;
            let names = rest.split_once(to).unwrap().0.split('"').skip(1).step_by(2);
            let mut names: Vec<_> = names.collect();
            names.sort_unstable();
            names
        };
        assert_eq!(part("OPENAI_COMPATIBLE_STT = new Set([", "]"), LIKE_OPENAI);
        assert_eq!(
            part("type === \"stt\" &&\n    [", "].includes"),
            CHECKED_LATER
        );
        let paths = part("DEFAULT_PATHS: Record<string, string> = {", "};");
        assert_eq!(paths.len(), PATHS.len() * 2);
        for (host, path) in PATHS {
            assert!(
                source.contains(&format!("\"{host}\": \"{path}\"")),
                "{host}"
            );
        }
        for name in part("switch (provider) {", "function record")
            .into_iter()
            .filter(|name| source.contains(&format!("    case \"{name}\"")))
        {
            let known = include_str!("check.rs").contains(&format!("\"{name}\" =>"));
            assert!(known, "{name}");
        }
    }
}
