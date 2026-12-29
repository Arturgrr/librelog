use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex, OnceLock, PoisonError},
};

use anlg_llm_client::{Access, SignIn, Work};

use super::{
    credential::{Credential, account_of, residency_of},
    oauth::{COPILOT_HEADERS, Plan, Web, refresh},
};
use crate::{providers::Vault, store::Keys};

static KEPT_IN: OnceLock<Arc<dyn Vault>> = OnceLock::new();

/// Where the renewed sign-ins of the app are written.
pub fn keep_in(vault: Arc<dyn Vault>) {
    let _ = KEPT_IN.set(vault);
}

/// The sign-in of the person in a subscription.
#[derive(Clone)]
pub struct Account {
    plan: Plan,
    held: Arc<Mutex<Credential>>,
    keys: Keys,
    vault: Option<Arc<dyn Vault>>,
    web: Web,
}

impl Account {
    pub fn new(plan: Plan, credential: Credential, keys: Keys, web: Web) -> Self {
        Self {
            plan,
            held: Arc::new(Mutex::new(credential)),
            keys,
            vault: KEPT_IN.get().cloned(),
            web,
        }
    }

    pub fn kept_in(self, vault: Arc<dyn Vault>) -> Self {
        Self {
            vault: Some(vault),
            ..self
        }
    }

    fn held(&self) -> Credential {
        let held = self.held.lock();
        held.unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// The sign-in, renewed only once however many ask for it: some of them end
    /// all the others when one is used twice.
    pub async fn credential(&self) -> Result<Credential, String> {
        type Turns = Mutex<HashMap<Plan, Arc<tokio::sync::Mutex<()>>>>;
        static TURNS: LazyLock<Turns> = LazyLock::new(Default::default);
        let held = self.held();
        if held.is_fresh() {
            return Ok(held);
        }
        let turn = {
            let mut turns = TURNS.lock().unwrap_or_else(PoisonError::into_inner);
            turns.entry(self.plan).or_default().clone()
        };
        let _turn = turn.lock().await;
        let name = format!("llm:{}", self.plan.id());
        let read = self.keys.clone();
        let stored = blocking({
            let name = name.clone();
            move || read(&name)
        })
        .await?;
        let latest = stored.as_deref().and_then(Credential::read);
        let latest = latest.unwrap_or(held);
        let fresh = if latest.is_fresh() {
            latest
        } else {
            let fresh = refresh(self.plan, &latest, &self.web).await?;
            if let Some(vault) = self.vault.clone() {
                let text = fresh.write();
                blocking(move || vault.write(&name, &text)).await?;
            }
            fresh
        };
        *self.held.lock().unwrap_or_else(PoisonError::into_inner) = fresh.clone();
        Ok(fresh)
    }
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> Result<T, String> {
    let done = tokio::task::spawn_blocking(work).await;
    done.map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())
}

pub const CHATGPT_HEADERS: [(&str, &str); 3] = [
    ("originator", "codex_cli_rs"),
    ("openai-beta", "responses=experimental"),
    ("user-agent", "codex_cli_rs"),
];
const CLAUDE_BETA: &str = "oauth-2025-04-20,interleaved-thinking-2025-05-14";

impl SignIn for Account {
    fn access(&self) -> Work<Access> {
        let account = self.clone();
        Box::pin(async move {
            let credential = account.credential().await?;
            let fixed = |headers: &[(&'static str, &str)]| {
                let headers = headers.iter();
                headers
                    .map(|(name, value)| (*name, (*value).to_owned()))
                    .collect::<Vec<_>>()
            };
            let token = credential.access;
            let headers = match account.plan {
                Plan::Claude => fixed(&[("anthropic-beta", CLAUDE_BETA)]),
                Plan::Copilot => fixed(&COPILOT_HEADERS),
                Plan::Grok => Vec::new(),
                Plan::ChatGpt => {
                    let mut headers = fixed(&CHATGPT_HEADERS);
                    let id = credential.account_id.or_else(|| account_of(&token));
                    headers.extend(id.map(|id| ("chatgpt-account-id", id)));
                    let place = residency_of(&token);
                    headers.extend(place.map(|place| ("x-openai-internal-codex-residency", place)));
                    headers.push(("session_id", uuid::Uuid::new_v4().to_string()));
                    headers
                }
            };
            Ok(Access { token, headers })
        })
    }
}
