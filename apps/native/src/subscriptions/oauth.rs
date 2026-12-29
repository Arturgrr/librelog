//! How each subscription signs in, with the addresses and the ids of the current
//! app's `subscriptions/oauth.ts`.

use std::time::Duration;

use base64::{Engine as _, prelude::BASE64_URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use url::Url;

use super::credential::{Credential, account_of, now};
use crate::{
    i18n::tr,
    store::{self, Settings},
};

const PATIENCE: Duration = Duration::from_secs(30);
const DEVICE: &str = "urn:ietf:params:oauth:grant-type:device_code";

mod claude {
    pub const ID: &str = "9d1c250a-e61b-44d9-88ed-5944d1962f5e";
    pub const AUTHORIZE: &str = "https://claude.ai/oauth/authorize";
    pub const TOKEN: &str = "https://platform.claude.com/v1/oauth/token";
    pub const REDIRECT: &str = "https://platform.claude.com/oauth/code/callback";
    pub const SCOPE: &str = "user:profile user:inference";
}

pub const CHATGPT_PORT: u16 = 1455;

mod chatgpt {
    pub const ID: &str = "app_EMoamEEZ73f0CkXaXp7hrann";
    pub const AUTHORIZE: &str = "https://auth.openai.com/oauth/authorize";
    pub const TOKEN: &str = "https://auth.openai.com/oauth/token";
    pub const REDIRECT: &str = "http://localhost:1455/auth/callback";
    pub const SCOPE: &str = "openid profile email offline_access";
}

mod copilot {
    pub const ID: &str = "Iv1.b507a08c87ecfe98";
    pub const DEVICE: &str = "https://github.com/login/device/code";
    pub const TOKEN: &str = "https://github.com/login/oauth/access_token";
    pub const SESSION: &str = "https://api.github.com/copilot_internal/v2/token";
    pub const AGENT: &str = "GitHubCopilotChat/0.26.7";
}

mod grok {
    pub const ID: &str = "b1a00492-073a-47ea-816f-4c329264a828";
    pub const DEVICE: &str = "https://auth.x.ai/oauth2/device/code";
    pub const TOKEN: &str = "https://auth.x.ai/oauth2/token";
    pub const SCOPE: &str = "openid profile email offline_access grok-cli:access api:access";
}

pub const COPILOT_HEADERS: [(&str, &str); 4] = [
    ("user-agent", copilot::AGENT),
    ("editor-version", "vscode/1.99.3"),
    ("editor-plugin-version", "copilot-chat/0.26.7"),
    ("copilot-integration-id", "vscode-chat"),
];

/// A subscription that signs in with the browser.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Plan {
    Claude,
    ChatGpt,
    Grok,
    Copilot,
}

impl Plan {
    pub fn of(provider: &str) -> Option<Self> {
        Some(match provider {
            "claude" => Self::Claude,
            "chatgpt" => Self::ChatGpt,
            "grok" => Self::Grok,
            "github_copilot" => Self::Copilot,
            _ => return None,
        })
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::ChatGpt => "chatgpt",
            Self::Grok => "grok",
            Self::Copilot => "github_copilot",
        }
    }
}

/// What is asked for a sign-in.
#[derive(Clone)]
pub struct Web {
    pub http: reqwest::Client,
    /// A made-up server that stands in for all of them.
    pub instead: Option<String>,
}

impl Web {
    pub fn new(settings: &Settings) -> anyhow::Result<Self> {
        Ok(Self {
            http: store::http_client(settings, std::iter::once(claude::TOKEN))?,
            instead: None,
        })
    }
}

type Fields<'a> = &'a [(&'a str, &'a str)];
type Answer = Result<(bool, Value), String>;

impl Web {
    fn at(&self, address: &str) -> String {
        match (&self.instead, Url::parse(address)) {
            (Some(instead), Ok(url)) => format!("{instead}{}", url.path()),
            _ => address.to_owned(),
        }
    }

    async fn send(&self, request: reqwest::RequestBuilder) -> Answer {
        let request = request.header("accept", "application/json");
        let answer = request.timeout(PATIENCE).send().await;
        let answer = answer.map_err(|error| error.without_url().to_string())?;
        let status = answer.status();
        let text = answer.text().await.map_err(|error| error.to_string())?;
        let body = match text.trim() {
            "" => json!({}),
            text => serde_json::from_str(text).map_err(|_| text.to_owned())?,
        };
        Ok((status.as_u16() < 400, body))
    }

    async fn form(&self, address: &str, fields: Fields<'_>) -> Answer {
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(fields)
            .finish();
        let request = self.http.post(self.at(address)).body(body);
        self.send(request.header("content-type", "application/x-www-form-urlencoded"))
            .await
    }

    async fn json(&self, address: &str, fields: Fields<'_>, agent: Option<&str>) -> Answer {
        let body: serde_json::Map<_, _> = fields
            .iter()
            .map(|(name, value)| ((*name).to_owned(), json!(value)))
            .collect();
        let mut request = self
            .http
            .post(self.at(address))
            .header("content-type", "application/json")
            .body(Value::Object(body).to_string());
        if let Some(agent) = agent {
            request = request.header("user-agent", agent);
        }
        self.send(request).await
    }
}

fn text<'a>(answer: &'a Value, name: &str) -> Option<&'a str> {
    answer[name].as_str().filter(|text| !text.is_empty())
}

/// What a server says went wrong, or `otherwise`.
fn why(answer: &Value, otherwise: &'static str) -> String {
    ["error_description", "error", "message"]
        .iter()
        .find_map(|name| text(answer, name))
        .map_or_else(|| tr(otherwise).into(), str::to_owned)
}

/// A sign-in that ends with a code that the browser shows or brings.
#[derive(Clone, Debug, PartialEq)]
pub struct ByCode {
    pub address: String,
    pub state: String,
    verifier: String,
}

/// A sign-in that ends once a code is typed in the browser.
#[derive(Clone, Debug, PartialEq)]
pub struct ByDevice {
    pub address: String,
    pub code: String,
    pub every: Duration,
    device: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Session {
    Code(ByCode),
    Device(ByDevice),
}

fn random<const LENGTH: usize>() -> Result<String, String> {
    let mut bytes = [0; LENGTH];
    getrandom::fill(&mut bytes).map_err(|error| error.to_string())?;
    Ok(BASE64_URL_SAFE_NO_PAD.encode(bytes))
}

fn by_code(plan: Plan) -> Result<ByCode, String> {
    let verifier = random::<32>()?;
    let challenge = BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(&verifier));
    // Anthropic refuses a shorter one.
    let state = if plan == Plan::Claude {
        random::<32>()?
    } else {
        random::<16>()?
    };
    let address = authorize(plan, &challenge, &state);
    Ok(ByCode {
        address,
        state,
        verifier,
    })
}

fn authorize(plan: Plan, challenge: &str, state: &str) -> String {
    let (address, fields): (_, Vec<(&str, &str)>) = if plan == Plan::Claude {
        let fields = vec![
            ("code", "true"),
            ("client_id", claude::ID),
            ("response_type", "code"),
            ("redirect_uri", claude::REDIRECT),
            ("scope", claude::SCOPE),
            ("code_challenge", challenge),
            ("code_challenge_method", "S256"),
            ("state", state),
        ];
        (claude::AUTHORIZE, fields)
    } else {
        let fields = vec![
            ("response_type", "code"),
            ("client_id", chatgpt::ID),
            ("redirect_uri", chatgpt::REDIRECT),
            ("scope", chatgpt::SCOPE),
            ("code_challenge", challenge),
            ("code_challenge_method", "S256"),
            ("state", state),
            ("id_token_add_organizations", "true"),
            ("codex_cli_simplified_flow", "true"),
            ("originator", "codex_cli_rs"),
        ];
        (chatgpt::AUTHORIZE, fields)
    };
    // With %20 for a space, which some of them ask for.
    let encode = |text| percent_encoding::utf8_percent_encode(text, PLAIN).to_string();
    let fields = fields
        .into_iter()
        .map(|(name, value)| format!("{name}={}", encode(value)));
    format!("{address}?{}", fields.collect::<Vec<_>>().join("&"))
}

/// What `encodeURIComponent` escapes.
const PLAIN: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');

/// Begins to sign in. The person goes on in the browser, at the address of the
/// session.
pub async fn start(plan: Plan, web: &Web) -> Result<Session, String> {
    let ((ok, answer), otherwise) = match plan {
        Plan::Claude | Plan::ChatGpt => return by_code(plan).map(Session::Code),
        Plan::Copilot => {
            let fields = [("client_id", copilot::ID), ("scope", "read:user")];
            let agent = Some(copilot::AGENT);
            let asked = web.json(copilot::DEVICE, &fields, agent).await?;
            (asked, "Could not start GitHub Copilot login.")
        }
        Plan::Grok => {
            let fields = [("client_id", grok::ID), ("scope", grok::SCOPE)];
            let asked = web.form(grok::DEVICE, &fields).await?;
            (asked, "Could not start Grok login.")
        }
    };
    let field = |name| text(&answer, name).map(str::to_owned);
    let address = field("verification_uri_complete").or_else(|| field("verification_uri"));
    match (field("user_code"), field("device_code"), address) {
        (Some(code), Some(device), Some(address)) if ok => Ok(Session::Device(ByDevice {
            address,
            code,
            device,
            every: Duration::from_secs(answer["interval"].as_u64().unwrap_or(5).max(1)),
        })),
        _ => Err(why(&answer, otherwise)),
    }
}

/// The code that was pasted, and the state that came with it.
fn pasted(typed: &str) -> Option<(String, Option<String>)> {
    let some = |text: &str| Some(text.trim().to_owned()).filter(|text| !text.is_empty());
    if let Ok(url) = Url::parse(typed.trim()) {
        let field = |name| {
            let found = url.query_pairs().find(|(key, _)| key == name);
            found.and_then(|(_, value)| some(&value))
        };
        if let Some(code) = field("code") {
            return Some((code, field("state")));
        }
    }
    match typed.split_once('#') {
        Some((code, state)) => Some((some(code)?, some(state))),
        None => Some((some(typed)?, None)),
    }
}

impl ByCode {
    #[cfg(test)]
    pub fn waiting_for(state: &str) -> Self {
        Self {
            address: String::new(),
            state: state.to_owned(),
            verifier: String::new(),
        }
    }

    /// Whether a text that was copied is what ends this sign-in, and not
    /// something else that only looks like it.
    pub fn is_ended_by(&self, copied: &str) -> bool {
        pasted(copied).is_some_and(|(_, state)| state.as_ref() == Some(&self.state))
    }
}

/// Ends a sign-in with the code that the browser gave.
pub async fn finish(
    plan: Plan,
    session: &ByCode,
    typed: &str,
    web: &Web,
) -> Result<Credential, String> {
    let (code, state) =
        pasted(typed).ok_or_else(|| tr("Paste the authorization code to continue."))?;
    if state.as_ref().is_some_and(|state| *state != session.state) {
        return Err(tr("This sign-in expired. Try connecting again.").into());
    }
    let verifier = ("code_verifier", &*session.verifier);
    let grant = ("grant_type", "authorization_code");
    let (answer, otherwise) = if plan == Plan::Claude {
        let fields = [
            grant,
            ("client_id", claude::ID),
            ("code", &code),
            ("state", &session.state),
            ("redirect_uri", claude::REDIRECT),
            verifier,
        ];
        let answer = web.json(claude::TOKEN, &fields, None).await?;
        (answer, "Could not connect Claude subscription.")
    } else {
        let fields = [
            grant,
            ("client_id", chatgpt::ID),
            ("code", &code),
            ("redirect_uri", chatgpt::REDIRECT),
            verifier,
        ];
        let answer = web.form(chatgpt::TOKEN, &fields).await?;
        (answer, "Could not connect ChatGPT subscription.")
    };
    credential(answer, otherwise, None)
}

/// Whether the code was typed in the browser: none while it wasn't.
pub async fn poll(plan: Plan, session: &ByDevice, web: &Web) -> Result<Option<Credential>, String> {
    let device = ("device_code", &*session.device);
    let grant = ("grant_type", DEVICE);
    let copilot = plan == Plan::Copilot;
    let ((ok, answer), otherwise) = if copilot {
        let fields = [("client_id", copilot::ID), device, grant];
        let agent = Some(copilot::AGENT);
        let asked = web.json(copilot::TOKEN, &fields, agent).await?;
        (asked, "GitHub Copilot authorization failed.")
    } else {
        let fields = [("client_id", grok::ID), device, grant];
        let asked = web.form(grok::TOKEN, &fields).await?;
        (asked, "Grok authorization failed.")
    };
    let error = text(&answer, "error");
    if matches!(error, Some("authorization_pending" | "slow_down")) {
        return Ok(None);
    }
    let Some(token) = text(&answer, "access_token") else {
        return if ok && error.is_none() {
            Ok(None)
        } else {
            Err(why(&answer, otherwise))
        };
    };
    if copilot {
        let signed_in = Credential {
            refresh: token.to_owned(),
            access: String::new(),
            expires: 0,
            account_id: None,
        };
        return refresh(plan, &signed_in, web).await.map(Some);
    }
    credential((ok, answer), otherwise, None).map(Some)
}

/// Another token, once the one there is expires.
pub async fn refresh(plan: Plan, old: &Credential, web: &Web) -> Result<Credential, String> {
    let fields = |id| {
        [
            ("grant_type", "refresh_token"),
            ("client_id", id),
            ("refresh_token", &*old.refresh),
        ]
    };
    let (answer, otherwise) = match plan {
        Plan::Claude => (
            web.json(claude::TOKEN, &fields(claude::ID), None).await?,
            "Could not refresh Claude subscription.",
        ),
        Plan::ChatGpt => (
            web.form(chatgpt::TOKEN, &fields(chatgpt::ID)).await?,
            "Could not refresh ChatGPT subscription.",
        ),
        Plan::Grok => (
            web.form(grok::TOKEN, &fields(grok::ID)).await?,
            "Could not refresh Grok subscription.",
        ),
        Plan::Copilot => return copilot_session(old, web).await,
    };
    credential(answer, otherwise, Some(old))
}

async fn copilot_session(old: &Credential, web: &Web) -> Result<Credential, String> {
    let mut request = web
        .http
        .get(web.at(copilot::SESSION))
        .bearer_auth(&old.refresh);
    for (name, value) in COPILOT_HEADERS {
        request = request.header(name, value);
    }
    let (ok, answer) = web.send(request).await?;
    let token = text(&answer, "token").filter(|_| ok);
    let token = token.ok_or_else(|| why(&answer, "Could not refresh GitHub Copilot access."))?;
    let expires = answer["expires_at"].as_u64().filter(|at| *at > 0);
    Ok(Credential {
        access: token.to_owned(),
        expires: expires.map_or_else(|| now() + 25 * 60 * 1000, |at| at * 1000),
        ..old.clone()
    })
}

fn credential(
    (ok, answer): (bool, Value),
    otherwise: &'static str,
    old: Option<&Credential>,
) -> Result<Credential, String> {
    let access = text(&answer, "access_token").filter(|_| ok);
    let access = access.ok_or_else(|| why(&answer, otherwise))?;
    let lasts = answer["expires_in"].as_u64().unwrap_or(3600);
    let old_refresh = old.map(|old| &*old.refresh);
    Ok(Credential {
        refresh: text(&answer, "refresh_token")
            .or(old_refresh)
            .unwrap_or(access)
            .to_owned(),
        access: access.to_owned(),
        expires: now() + lasts * 1000,
        account_id: text(&answer, "id_token")
            .and_then(account_of)
            .or_else(|| account_of(access))
            .or_else(|| text(&answer, "account_id").map(str::to_owned))
            .or_else(|| old?.account_id.clone()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_is_the_one_of_the_current_app() {
        let source = include_str!("../../../desktop/src/settings/ai/llm/subscriptions/oauth.ts");
        for known in [
            claude::ID,
            claude::AUTHORIZE,
            claude::TOKEN,
            claude::REDIRECT,
            claude::SCOPE,
            chatgpt::ID,
            chatgpt::AUTHORIZE,
            chatgpt::TOKEN,
            chatgpt::SCOPE,
            copilot::ID,
            copilot::DEVICE,
            copilot::TOKEN,
            copilot::SESSION,
            copilot::AGENT,
            grok::ID,
            grok::DEVICE,
            grok::TOKEN,
            grok::SCOPE,
        ]
        .into_iter()
        .chain(COPILOT_HEADERS.map(|(_, value)| value))
        {
            assert!(source.contains(&format!("\"{known}\"")), "{known}");
        }
        assert!(source.contains(&format!("CHATGPT_CALLBACK_PORT = {CHATGPT_PORT};")));
        let address = authorize(Plan::Claude, "abc", "x y");
        assert!(
            address.starts_with("https://claude.ai/oauth/authorize?code=true&client_id=9d1c250a-"),
            "{address}"
        );
        assert!(address.contains("scope=user%3Aprofile%20user%3Ainference"));
        assert!(address.ends_with("&state=x%20y"));
        assert!(authorize(Plan::ChatGpt, "abc", "s").contains(
            "redirect_uri=http%3A%2F%2Flocalhost%3A1455%2Fauth%2Fcallback&scope=openid%20"
        ));
    }

    #[test]
    fn what_the_browser_gives_is_read_in_any_shape() {
        let some = |code: &str, state: Option<&str>| Some((code.into(), state.map(Into::into)));
        assert_eq!(pasted(" abc#st "), some("abc", Some("st")));
        assert_eq!(pasted("abc"), some("abc", None));
        assert_eq!(
            pasted("http://localhost:1455/auth/callback?code=ac_1&state=st"),
            some("ac_1", Some("st"))
        );
        assert_eq!(pasted("  "), None);
        assert_eq!(pasted("#st"), None);
        let session = by_code(Plan::Claude).unwrap();
        let state = &session.state;
        assert!(session.is_ended_by(&format!("abc#{state}\n")));
        for other in [
            "",
            "hello",
            "issue#12",
            "ac_123",
            &format!("#{state}"),
            state,
        ] {
            assert!(!session.is_ended_by(other), "{other}");
        }
    }
}
