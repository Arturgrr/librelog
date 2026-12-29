//! The providers of AI: which there are, how each is reached and the models that
//! they say they have. Nothing is asked before a screen needs it.

mod check;
mod list;
mod names;
mod pull;
mod speech_table;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
#[cfg(test)]
mod tests;
mod text_table;

use std::{
    collections::HashMap,
    rc::{Rc, Weak},
    sync::Arc,
    time::{Duration, Instant},
};

use anlg_secure_store::Secret;
use gpui::{App, AppContext as _, Context, Entity, EventEmitter, Global, SharedString, Task};
use serde_json::{Value, json};
use tokio::{runtime::Runtime, task::JoinHandle};

use crate::{
    i18n::tr,
    identity::APP_ID,
    library::Live,
    models::{For, choice_of, save},
    store::{self, Keys, SETTINGS_TABLES, Settings, Store},
    subscriptions::{self, Account, Credential, Plan, Standing, Web},
    transcriber::keys_of_the_computer,
};

pub use check::is_checked_later;
pub use list::{Listed, Listing, Reason, sees_by_name};
pub use names::text_model_name;
pub use pull::Pull;
use speech_table::SPEECH;
use text_table::TEXT;

const SCOPE: &str = "ai-provider-api-keys";
/// How long after the last letter a connection is saved.
const TYPING: Duration = Duration::from_millis(500);
const LOOK_AGAIN: Duration = Duration::from_secs(5);
/// Asking it starts the program.
const ASK_A_PROGRAM_AGAIN: Duration = Duration::from_secs(30);

/// What a provider is for.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Kind {
    Speech,
    Text,
}

impl Kind {
    /// As the settings and the names of the keys have it.
    pub fn code(self) -> &'static str {
        match self {
            Self::Speech => "stt",
            Self::Text => "llm",
        }
    }

    pub fn providers(self) -> &'static [Provider] {
        match self {
            Self::Speech => SPEECH,
            Self::Text => TEXT,
        }
    }
}

/// What stands for a provider in the lists.
#[derive(Clone, Copy)]
pub enum Art {
    Icon(&'static str),
    /// In the color of the text.
    Mark(&'static str),
    Picture(&'static str),
    /// One for each appearance.
    Black(&'static str),
}

/// What it says and where it goes.
type Link = (fn() -> SharedString, &'static str);

pub struct Provider {
    pub id: &'static str,
    pub name: &'static str,
    pub badge: Option<fn() -> SharedString>,
    pub art: Art,
    /// The speech models that it is known to have.
    pub models: &'static [&'static str],
    pub links: &'static [Link],
    pub about: Option<fn() -> SharedString>,
}

pub fn provider(kind: Kind, id: &str) -> Option<&'static Provider> {
    kind.providers().iter().find(|provider| provider.id == id)
}

impl Provider {
    /// The app runs it: there is nothing to connect to.
    pub fn is_on_device(&self) -> bool {
        matches!(
            self.id,
            "soniqo" | "apple_speech" | "gguf" | "local_file" | "builtin"
        )
    }

    pub fn address(&self, kind: Kind) -> Option<&'static str> {
        match kind {
            Kind::Speech => store::speech_address(self.id),
            Kind::Text => store::text_address(self.id),
        }
    }

    pub fn needs_key(&self, kind: Kind) -> bool {
        !match kind {
            Kind::Speech => store::speech_takes_no_key(self.id),
            Kind::Text => store::text_takes_no_key(self.id) || self.answers_here(),
        }
    }

    /// It signs in with the browser, not with a key.
    pub fn plan(&self) -> Option<Plan> {
        Plan::of(self.id)
    }

    /// A program of the computer that answers what it is asked.
    pub fn answers_here(&self) -> bool {
        store::runs_a_program(self.id)
    }

    /// The person says which model it has.
    pub fn takes_any_model(&self) -> bool {
        matches!(self.id, "custom" | "nvidia" | "openai_compatible")
    }

    /// It lists what it transcribes with.
    fn lists_speech(&self) -> bool {
        self.id == "litellm"
    }

    fn is_program(&self, kind: Kind) -> bool {
        kind == Kind::Text && store::is_local_server(self.id)
    }
}

/// Where the keys are kept. Slow: it can ask the person first.
pub trait Vault: Send + Sync + 'static {
    fn read(&self, name: &str) -> anyhow::Result<Option<String>>;
    fn write(&self, name: &str, key: &str) -> anyhow::Result<()>;
    fn forget(&self, name: &str) -> anyhow::Result<()>;
}

/// The keychain of the system. Keys are written as this app's, and the current
/// app's are only read.
pub struct Keychain;

fn own(name: &str) -> anyhow::Result<Secret> {
    Secret::new(APP_ID, SCOPE, name).map_err(anyhow::Error::msg)
}

impl Vault for Keychain {
    fn read(&self, name: &str) -> anyhow::Result<Option<String>> {
        keys_of_the_computer()(name)
    }

    fn write(&self, name: &str, key: &str) -> anyhow::Result<()> {
        own(name)?.write(key).map_err(anyhow::Error::msg)
    }

    fn forget(&self, name: &str) -> anyhow::Result<()> {
        own(name)?.delete().map_err(anyhow::Error::msg)?;
        if self.read(name)?.is_some() {
            // The current app has one, which would come back.
            self.write(name, " ")?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Setup {
    #[default]
    Checking,
    Ready,
    /// It couldn't be asked whether the key is right.
    Unsure,
    Rejected,
    /// The program that has the models doesn't answer.
    Stopped,
    Missing {
        address: bool,
        key: bool,
    },
}

impl Setup {
    pub fn is_usable(self) -> bool {
        matches!(self, Self::Ready | Self::Unsure)
    }
}

/// How a provider is reached now.
#[derive(Default)]
pub struct Connection {
    /// Empty while it is where the provider usually is.
    pub address: String,
    pub key: String,
    pub setup: Setup,
    pub saving: bool,
    /// Why what was typed was not saved.
    pub problem: Option<SharedString>,
    /// The models that it says it has.
    pub models: Option<Rc<Listing>>,
    pub listing: bool,
    pub list_problem: Option<SharedString>,
    /// How the program that it is stands.
    pub standing: Option<Result<Standing, SharedString>>,
    asked: Option<Instant>,
    /// Its key was read, or is being read.
    looked: bool,
    known: bool,
    saved: Option<Value>,
    typing: Option<Task<()>>,
    reading: Option<Task<()>>,
    asking: Option<Task<()>>,
    fetching: Option<Task<()>>,
}

impl Connection {
    /// The address and the key were read.
    pub fn is_known(&self) -> bool {
        self.known
    }

    pub fn is_saved(&self) -> bool {
        !self.address.is_empty() || !self.key.is_empty()
    }

    fn address_or<'a>(&'a self, provider: &Provider, kind: Kind) -> &'a str {
        match &*self.address {
            "" => provider.address(kind).unwrap_or_default(),
            address => address,
        }
    }
}

pub enum ProvidersEvent {
    /// A provider that had no key got one.
    Connected(Kind, &'static str),
    /// What was typed for it was saved, or everything was forgotten.
    Saved(Kind, &'static str),
}

/// The providers as they are set up on this computer.
pub struct Providers {
    vault: Arc<dyn Vault>,
    runtime: Runtime,
    live: Entity<Live<Settings>>,
    connections: HashMap<(Kind, &'static str), Connection>,
    /// Gone once no screen shows the providers.
    shown: Weak<()>,
    watch: Task<()>,
    /// The model that Ollama downloads, or did last.
    pull: Option<Pull>,
}

impl EventEmitter<ProvidersEvent> for Providers {}

struct Installed {
    vault: Arc<dyn Vault>,
    entity: Option<Entity<Providers>>,
}

impl Global for Installed {}

pub fn install(vault: Arc<dyn Vault>, cx: &mut App) {
    cx.set_global(Installed {
        vault,
        entity: None,
    });
}

/// The providers of the app, which start with the first screen that asks.
pub fn providers(cx: &mut App) -> Entity<Providers> {
    let installed = cx.global::<Installed>();
    if let Some(providers) = &installed.entity {
        return providers.clone();
    }
    let vault = installed.vault.clone();
    let live = Live::new(
        SETTINGS_TABLES,
        |db| Box::pin(async move { Settings::load(&db).await }),
        cx,
    );
    let providers = cx.new(|cx| {
        cx.observe(&live, |this: &mut Providers, _, cx| this.follow(cx))
            .detach();
        Providers {
            vault,
            runtime: tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .thread_name("librelog-providers")
                .enable_all()
                .build()
                .expect("a runtime for the providers"),
            live,
            connections: HashMap::new(),
            shown: Weak::new(),
            watch: Task::ready(()),
            pull: None,
        }
    });
    cx.global_mut::<Installed>().entity = Some(providers.clone());
    providers
}

impl Providers {
    pub fn settings(&self, cx: &App) -> Rc<Settings> {
        self.live.read(cx).value()
    }

    /// Whether the settings were read.
    pub fn loaded(&self, cx: &App) -> bool {
        self.live.read(cx).loaded()
    }

    pub fn connection(&self, kind: Kind, id: &str) -> Option<&Connection> {
        let provider = provider(kind, id)?;
        self.connections.get(&(kind, provider.id))
    }

    /// Whether the provider can be used, without a connection for the ones that
    /// the app runs.
    pub fn setup(&self, kind: Kind, provider: &Provider) -> Setup {
        if provider.is_on_device() {
            return Setup::Ready;
        }
        match self.connections.get(&(kind, provider.id)) {
            Some(connection) => connection.setup,
            None => Setup::Missing {
                address: provider.address(kind).is_none(),
                key: provider.needs_key(kind),
            },
        }
    }

    pub fn keys(&self) -> Keys {
        let vault = self.vault.clone();
        Arc::new(move |name| vault.read(name))
    }

    pub fn runtime(&self) -> &Runtime {
        &self.runtime
    }

    /// Looks every few seconds at what runs on this computer while what this
    /// gives is kept.
    pub fn show(&mut self, cx: &mut Context<Self>) -> Rc<()> {
        if let Some(shown) = self.shown.upgrade() {
            return shown;
        }
        let shown = Rc::new(());
        self.shown = Rc::downgrade(&shown);
        self.watch = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(LOOK_AGAIN).await;
                let goes_on = this.update(cx, |this, cx| {
                    let shown = this.shown.strong_count() > 0;
                    if shown {
                        this.look_at_programs(cx);
                    }
                    shown
                });
                if !goes_on.unwrap_or(false) {
                    return;
                }
            }
        });
        self.look_at_programs(cx);
        shown
    }

    fn look_at_programs(&mut self, cx: &mut Context<Self>) {
        if !self.loaded(cx) {
            return;
        }
        let looks = |it: &&Provider| it.is_program(Kind::Text) || it.answers_here();
        for provider in TEXT.iter().filter(looks) {
            let known = self.connections.get(&(Kind::Text, provider.id));
            let waits = provider.answers_here()
                && known
                    .and_then(|known| known.asked)
                    .is_some_and(|asked| asked.elapsed() < ASK_A_PROGRAM_AGAIN);
            if waits {
                continue;
            }
            match known.map(|known| known.known) {
                Some(true) => self.ask(Kind::Text, provider, cx),
                Some(false) => {}
                None => self.look(Kind::Text, provider, cx),
            }
        }
    }

    /// Reads the key of a provider that a screen shows and checks it, once.
    pub fn look(&mut self, kind: Kind, provider: &'static Provider, cx: &mut Context<Self>) {
        if provider.is_on_device() || !self.loaded(cx) {
            return;
        }
        let connection = self.connections.entry((kind, provider.id)).or_default();
        if std::mem::replace(&mut connection.looked, true) {
            return;
        }
        self.read(kind, provider, cx);
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        let settings = self.settings(cx);
        for kind in [Kind::Speech, Kind::Text] {
            for provider in kind.providers() {
                let saved = settings.provider(kind.code(), provider.id);
                match self.connections.get(&(kind, provider.id)) {
                    Some(known) if known.saved.as_ref() == saved => {}
                    None if saved.is_none() => {}
                    _ => {
                        let entry = self.connections.entry((kind, provider.id));
                        entry.or_default().looked = true;
                        self.read(kind, provider, cx);
                    }
                }
            }
        }
        if self.shown.strong_count() > 0 {
            self.look_at_programs(cx);
        }
        cx.notify();
    }

    fn read(&mut self, kind: Kind, provider: &'static Provider, cx: &mut Context<Self>) {
        let settings = self.settings(cx);
        let saved = settings.provider(kind.code(), provider.id);
        let field = |name: &str| {
            let value = saved.and_then(|saved| saved.get(name)?.as_str());
            value.unwrap_or_default().trim().to_owned()
        };
        let address = match check::tidy_address(kind, provider.id, &field("base_url")) {
            address if Some(&*address) == provider.address(kind) => String::new(),
            address => address,
        };
        // Older versions kept it beside the address.
        let old = field("api_key");
        let vault = self.vault.clone();
        let name = format!("{}:{}", kind.code(), provider.id);
        let key = self
            .runtime
            .spawn_blocking(move || vault.read(&name).map(|key| key.unwrap_or(old)));
        let connection = self.connections.entry((kind, provider.id)).or_default();
        connection.saved = saved.cloned();
        connection.reading = Some(cx.spawn(async move |this, cx| {
            let key = flat(key.await);
            let _ = this.update(cx, |this, cx| {
                let connection = this.connections.entry((kind, provider.id)).or_default();
                connection.address = address;
                match key {
                    Ok(key) if key.starts_with('{') && provider.plan().is_none() => {
                        connection.key.clear();
                    }
                    Ok(key) => connection.key = key.trim().to_owned(),
                    Err(error) => {
                        tracing::warn!(%error, provider = provider.id, "could not read a key");
                        connection.problem = Some(error.to_string().into());
                    }
                }
                connection.known = true;
                connection.setup = Setup::Checking;
                this.ask(kind, provider, cx);
                cx.notify();
            });
        }));
    }

    fn http(&self, address: &str, cx: &App) -> anyhow::Result<reqwest::Client> {
        store::http_client(&self.settings(cx), std::iter::once(address))
    }

    /// Finds out whether a provider can be used with what is saved.
    fn ask(&mut self, kind: Kind, provider: &'static Provider, cx: &mut Context<Self>) {
        let entry = (kind, provider.id);
        if provider.answers_here() {
            return self.ask_program(provider, cx);
        }
        let Some(connection) = self.connections.get(&entry) else {
            return;
        };
        let address = connection.address_or(provider, kind).to_owned();
        let key = connection.key.clone();
        let missing = Setup::Missing {
            address: address.is_empty(),
            key: key.is_empty() && provider.needs_key(kind),
        };
        let nothing_missing = Setup::Missing {
            address: false,
            key: false,
        };
        if missing != nothing_missing {
            return self.settle(kind, provider, missing, cx);
        }
        let program = provider.is_program(kind);
        // Renewing a sign-in is left to what uses it.
        let signed_in = kind == Kind::Text && provider.plan().is_some();
        if signed_in || !program && !provider.needs_key(kind) {
            return self.settle(kind, provider, Setup::Ready, cx);
        }
        let http = match self.http(&address, cx) {
            Ok(http) => http,
            Err(error) => {
                tracing::warn!(%error, "no way to reach a provider");
                return self.settle(kind, provider, Setup::Unsure, cx);
            }
        };
        let asked = self.runtime.spawn(async move {
            if program {
                return match list::is_running(&http, provider.id, &address, &key).await {
                    true => Setup::Ready,
                    false => Setup::Stopped,
                };
            }
            match check::check(&http, kind, provider.id, &address, &key).await {
                Ok(()) => Setup::Ready,
                Err(trouble) if trouble.passes() => Setup::Unsure,
                Err(trouble) => {
                    tracing::info!(%trouble, provider = provider.id, "a key was not taken");
                    Setup::Rejected
                }
            }
        });
        let connection = self.connections.entry(entry).or_default();
        connection.asking = Some(cx.spawn(async move |this, cx| {
            let setup = asked.await.unwrap_or(Setup::Unsure);
            let _ = this.update(cx, |this, cx| this.settle(kind, provider, setup, cx));
        }));
    }

    fn ask_program(&mut self, provider: &'static Provider, cx: &mut Context<Self>) {
        let asked = subscriptions::world(cx).programs.standing(provider.id);
        let asked = self.runtime.spawn(asked);
        let connection = self.connections.entry((Kind::Text, provider.id));
        let connection = connection.or_default();
        connection.asked = Some(Instant::now());
        connection.asking = Some(cx.spawn(async move |this, cx| {
            let found = asked.await.unwrap_or_else(|error| Err(error.to_string()));
            let _ = this.update(cx, |this, cx| {
                let setup = if found == Ok(Standing::Ready) {
                    Setup::Ready
                } else {
                    Setup::Stopped
                };
                let connection = this.connections.entry((Kind::Text, provider.id));
                let connection = connection.or_default();
                connection.known = true;
                connection.looked = true;
                connection.standing = Some(found.map_err(SharedString::from));
                this.settle(Kind::Text, provider, setup, cx);
                cx.notify();
            });
        }));
    }

    /// Asks a program how it stands without waiting for the next time.
    pub fn check_again(&mut self, provider: &'static Provider, cx: &mut Context<Self>) {
        let connection = self.connections.entry((Kind::Text, provider.id));
        connection.or_default().standing = None;
        self.ask_program(provider, cx);
        cx.notify();
    }

    /// What signs in and reaches the subscriptions.
    pub fn web(&self, cx: &App) -> anyhow::Result<Web> {
        Ok(Web {
            instead: subscriptions::world(cx).instead,
            ..Web::new(&self.settings(cx))?
        })
    }

    /// Keeps the sign-in of a subscription.
    pub fn signed_in(
        &mut self,
        provider: &'static Provider,
        credential: &Credential,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        let connection = self.connections.entry((Kind::Text, provider.id));
        let connection = connection.or_default();
        connection.problem = None;
        let address = connection.address.clone();
        self.save(Kind::Text, provider, address, credential.write(), cx)
    }

    fn settle(
        &mut self,
        kind: Kind,
        provider: &'static Provider,
        setup: Setup,
        cx: &mut Context<Self>,
    ) {
        let connection = self.connections.entry((kind, provider.id)).or_default();
        let before = std::mem::replace(&mut connection.setup, setup);
        if !setup.is_usable() {
            connection.models = None;
            connection.list_problem = None;
        } else if !before.is_usable() || connection.models.is_none() && !connection.listing {
            self.list(kind, provider, cx);
        }
        if before != setup {
            cx.notify();
        }
    }

    /// Asks a provider for its models again.
    pub fn list(&mut self, kind: Kind, provider: &'static Provider, cx: &mut Context<Self>) {
        let speech = kind == Kind::Speech;
        if !speech && provider.answers_here() {
            let listed = subscriptions::world(cx).programs.models(provider.id);
            let listed = async move {
                let models = listed.await.map_err(SharedString::from)?;
                Ok((list::text_only(models), None))
            };
            return self.fetch(kind, provider, listed, cx);
        }
        if speech && !provider.lists_speech() {
            return;
        }
        let Some(connection) = self.connections.get(&(kind, provider.id)) else {
            return;
        };
        let address = connection.address_or(provider, kind).to_owned();
        let key = connection.key.clone();
        let http = self.http(&address, cx);
        let signed_in = provider.plan().filter(|_| !speech);
        let account = signed_in
            .zip(Credential::read(&key))
            .map(|(plan, credential)| {
                let account = Account::new(plan, credential, self.keys(), self.web(cx)?);
                anyhow::Ok((plan, account.kept_in(self.vault.clone())))
            });
        let asked = async move {
            let wrong = |error: anyhow::Error| SharedString::from(error.to_string());
            let http = http.map_err(wrong)?;
            if let Some(account) = account {
                let (plan, account) = account.map_err(wrong)?;
                return Ok(list::plan_models(&http, plan, &address, &account).await);
            }
            if !speech {
                let models = list::text_models(&http, provider.id, &address, &key).await?;
                return Ok((models, None));
            }
            let models = list::speech_models(&http, &address, &key).await?;
            let models = models.into_iter().map(|id| Listed {
                id,
                reads_images: false,
                reasons: Vec::new(),
            });
            Ok((models.collect(), None))
        };
        self.fetch(kind, provider, asked, cx);
    }

    fn fetch(
        &mut self,
        kind: Kind,
        provider: &'static Provider,
        asked: impl Future<Output = Result<(Listing, Option<SharedString>), SharedString>>
        + Send
        + 'static,
        cx: &mut Context<Self>,
    ) {
        let asked = self.runtime.spawn(asked);
        let connection = self.connections.entry((kind, provider.id)).or_default();
        connection.listing = true;
        connection.fetching = Some(cx.spawn(async move |this, cx| {
            let models = asked.await;
            let _ = this.update(cx, |this, cx| {
                let connection = this.connections.entry((kind, provider.id)).or_default();
                connection.listing = false;
                match models.unwrap_or_else(|_| Err(tr("Unknown error"))) {
                    Ok((models, problem)) => {
                        connection.models = Some(Rc::new(models));
                        connection.list_problem = problem;
                    }
                    Err(why) => connection.list_problem = Some(why),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Saves an address and a key once the person stops typing them.
    pub fn typed(
        &mut self,
        kind: Kind,
        provider: &'static Provider,
        address: String,
        key: String,
        cx: &mut Context<Self>,
    ) {
        let connection = self.connections.entry((kind, provider.id)).or_default();
        connection.problem = None;
        connection.saving = false;
        connection.typing = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TYPING).await;
            let saved = this.update(cx, |this, cx| this.save(kind, provider, address, key, cx));
            if let Ok(saved) = saved {
                saved.await;
            }
        }));
        cx.notify();
    }

    fn save(
        &mut self,
        kind: Kind,
        provider: &'static Provider,
        address: String,
        key: String,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        let usual = provider.address(kind);
        let key = key.trim().to_owned();
        let address = check::tidy_address(
            kind,
            provider.id,
            match address.trim() {
                "" => usual.unwrap_or_default(),
                address => address,
            },
        );
        let checks = provider.needs_key(kind)
            && !provider.is_program(kind)
            && !Credential::read(&key).is_some_and(|_| provider.plan().is_some());
        let connection = self.connections.entry((kind, provider.id)).or_default();
        let had_key = !connection.key.is_empty();
        let missing = address.is_empty() || provider.needs_key(kind) && key.is_empty();
        if missing && !connection.is_saved() {
            // There is more to type.
            return Task::ready(());
        }
        connection.saving = true;
        cx.notify();
        let http = self.http(&address, cx);
        let vault = self.vault.clone();
        let db = cx.global::<Store>().db();
        // One server for both, whose address and key are typed once.
        let kinds: &[Kind] = match provider.id {
            "litellm" => &[Kind::Speech, Kind::Text],
            _ if kind == Kind::Speech => &[Kind::Speech],
            _ => &[Kind::Text],
        };
        let (new_address, new_key) = (address.clone(), key.clone());
        let work = self.runtime.spawn(async move {
            if checks {
                let checked = check::check(&http?, kind, provider.id, &new_address, &new_key).await;
                checked.map_err(|trouble| anyhow::anyhow!(trouble.text(provider.name, usual)))?;
            } else if !reqwest::Url::parse(&new_address)
                .is_ok_and(|url| matches!(url.scheme(), "http" | "https"))
            {
                anyhow::bail!(tr("Enter a valid base URL."));
            }
            for kind in kinds {
                let name = format!("{}:{}", kind.code(), provider.id);
                let (vault, key) = (vault.clone(), new_key.clone());
                flat(
                    tokio::task::spawn_blocking(move || match &*key {
                        "" => vault.forget(&name),
                        key => vault.write(&name, key),
                    })
                    .await,
                )?;
                let row = row_of(*kind, &new_address);
                let id = format!("ai_provider:{}:{}", kind.code(), provider.id);
                store::set_setting(&db, &id, row).await?;
            }
            anyhow::Ok(())
        });
        let row = row_of(kind, &address);
        cx.spawn(async move |this, cx| {
            let saved = flat(work.await);
            let _ = this.update(cx, |this, cx| {
                let connection = this.connections.entry((kind, provider.id)).or_default();
                connection.saving = false;
                match saved {
                    Err(error) => connection.problem = Some(error.to_string().into()),
                    Ok(()) => {
                        connection.address = if Some(&*address) == usual {
                            String::new()
                        } else {
                            address
                        };
                        let connected = !had_key && !key.is_empty();
                        connection.key = key;
                        connection.known = true;
                        connection.looked = true;
                        connection.saved = Some(row);
                        connection.models = None;
                        connection.listing = false;
                        if checks {
                            this.settle(kind, provider, Setup::Ready, cx);
                        } else {
                            this.ask(kind, provider, cx);
                        }
                        for other in kinds.iter().filter(|other| **other != kind) {
                            // The key can change and the address not.
                            this.read(*other, provider, cx);
                        }
                        cx.emit(ProvidersEvent::Saved(kind, provider.id));
                        if connected {
                            cx.emit(ProvidersEvent::Connected(kind, provider.id));
                        }
                    }
                }
                cx.notify();
            });
        })
    }

    /// Forgets the address and the key of a provider, and stops using it.
    pub fn reset(&mut self, kind: Kind, provider: &'static Provider, cx: &mut Context<Self>) {
        let vault = self.vault.clone();
        let db = cx.global::<Store>().db();
        let settings = self.settings(cx);
        let choices: &[&str] = match kind {
            Kind::Speech => &[
                "current_stt",
                "dictation_stt",
                "annotate_stt",
                "stt_fallback",
            ],
            Kind::Text => &["current_llm", "dictation_cleanup", "summary_fallback"],
        };
        let used: Vec<_> = choices
            .iter()
            .filter(|of| settings.text(&format!("{of}_provider")) == provider.id)
            .flat_map(|of| [format!("{of}_provider"), format!("{of}_model")])
            .collect();
        let name = format!("{}:{}", kind.code(), provider.id);
        let work = self.runtime.spawn(async move {
            flat(tokio::task::spawn_blocking(move || vault.forget(&name)).await)?;
            store::forget_provider(&db, kind.code(), provider.id).await?;
            for setting in used {
                store::set_setting(&db, &setting, "".into()).await?;
            }
            anyhow::Ok(())
        });
        let connection = self.connections.entry((kind, provider.id)).or_default();
        connection.saving = true;
        connection.problem = None;
        connection.typing = Some(cx.spawn(async move |this, cx| {
            let done = flat(work.await);
            let _ = this.update(cx, |this, cx| {
                let connection = this.connections.entry((kind, provider.id)).or_default();
                connection.saving = false;
                match done {
                    Err(error) => connection.problem = Some(error.to_string().into()),
                    Ok(()) => {
                        connection.address.clear();
                        connection.key.clear();
                        connection.models = None;
                        cx.emit(ProvidersEvent::Saved(kind, provider.id));
                        this.ask(kind, provider, cx);
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Whether a text model can be asked for something: the error says why not.
    pub fn greet(
        &self,
        choice: (String, String),
        cx: &App,
    ) -> JoinHandle<Result<(), SharedString>> {
        let (settings, keys) = (self.settings(cx), self.keys());
        let settings = Settings::clone(&settings);
        let there =
            !store::runs_a_program(&choice.0) || subscriptions::world(cx).programs.answers();
        self.runtime.spawn(async move {
            if !there {
                return Ok(());
            }
            let greeting = tokio::task::spawn_blocking(move || {
                store::greeting(&settings, &keys, &choice).map_err(|error| error.to_string())
            });
            let said = match greeting.await {
                Ok(Ok(greeting)) => greeting.await.map_err(|error| error.to_string()),
                Ok(Err(why)) => Err(why),
                Err(error) => Err(error.to_string()),
            };
            said.map(drop).map_err(SharedString::from)
        })
    }

    /// The models that can be chosen for something right away, by provider. The
    /// speech ones that run here are not among them.
    pub fn choices(&self, kind: Kind) -> Vec<(&'static Provider, Vec<String>)> {
        let ready = |provider: &&Provider| {
            !provider.is_on_device() && self.setup(kind, provider).is_usable()
        };
        let models = |provider: &'static Provider| {
            let models: Vec<_> = if kind == Kind::Speech {
                usual_model(provider.id)
                    .into_iter()
                    .map(str::to_owned)
                    .collect()
            } else {
                let known = self.connections.get(&(kind, provider.id));
                let models = known.and_then(|known| known.models.clone());
                let models = models.iter().flat_map(|models| models.iter());
                models
                    .filter(|model| model.reasons.is_empty())
                    .map(|model| model.id.clone())
                    .collect()
            };
            (provider, models)
        };
        let providers = kind.providers().iter().filter(ready).map(models);
        providers.filter(|(_, models)| !models.is_empty()).collect()
    }
}

fn row_of(kind: Kind, address: &str) -> Value {
    json!({ "type": kind.code(), "base_url": address, "api_key": "" })
}

fn flat<T>(joined: Result<anyhow::Result<T>, tokio::task::JoinError>) -> anyhow::Result<T> {
    joined.map_err(anyhow::Error::from)?
}

/// The speech model that a provider is used with unless another one is chosen.
const USUAL_MODELS: &[(&str, &str)] = &[
    ("alebex", "alebex-asr"),
    ("amazon_bedrock", "amazon.nova-2-sonic-v1:0"),
    ("aquavoice", "avalon-v1.5"),
    ("assemblyai", "assemblyai-stt-3-7"),
    ("aws_transcribe", "amazon-transcribe"),
    ("azure_speech", "fast-transcription"),
    ("cartesia", "ink-2"),
    ("cloudflare_workers_ai", "nova-3"),
    ("cohere", "cohere-transcribe-2.0"),
    ("corti", "corti-transcribe"),
    ("dashscope", "qwen3-asr-flash-realtime"),
    ("deepgram", "nova-3-general"),
    ("elevenlabs", "scribe_v3"),
    ("fishaudio", "transcribe-2-pro"),
    ("gladia", "solaria-1"),
    ("google_cloud", "latest_long"),
    ("google_generative_ai", "gemini-transcribe-live-1"),
    ("gradium", "default"),
    ("groq", "whisper-large-v3-turbo"),
    ("inworld", "inworld/inworld-stt-1"),
    ("meta", "muse-voice-transcribe-1.0"),
    ("mistral", "voxtral-mini-2602"),
    ("modulate", "velma-2-stt-streaming-multilingual-vfast"),
    ("nari", "qwen3-asr-fast"),
    ("nvidia", "nemotron-asr-streaming"),
    ("openai", "gpt-live-transcribe"),
    ("openrouter", "openai/gpt-transcribe"),
    ("pyannote", "parakeet-tdt-0.6b-v3"),
    ("revai", "machine"),
    ("sarvam", "saaras:v3"),
    ("scaleway", "whisper-large-v3"),
    ("siliconflow", "FunAudioLLM/SenseVoiceSmall"),
    ("smallestai", "pulse"),
    ("soniox", "stt-rt-v5"),
    ("speechify", "homer-1.0"),
    ("speechmatics", "enhanced"),
    ("tinfoil", "whisper-large-v3-turbo"),
    ("together", "openai/whisper-large-v3"),
    ("wisprflow", "flow"),
    ("xai", "xai-stt"),
    ("zai", "glm-asr-2512"),
    ("zoom_scribe", "zoom-scribe-multilingual"),
];

pub fn usual_model(provider: &str) -> Option<&'static str> {
    let usual = USUAL_MODELS.iter().find(|(id, _)| *id == provider);
    usual.map(|(_, model)| *model)
}

/// What a text model is chosen for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Writes {
    Notes,
    Cleanup,
    /// The notes, when their model fails.
    Fallback,
    /// The chat.
    Assistant,
    /// The recaps of the screen memory.
    Recap,
}

impl Writes {
    pub fn setting(self) -> &'static str {
        match self {
            Self::Notes => "current_llm",
            Self::Cleanup => "dictation_cleanup",
            Self::Fallback => "summary_fallback",
            Self::Assistant => "assistant_llm",
            Self::Recap => "screen_memory_recap",
        }
    }
}

/// Chooses a text model, or none.
pub fn choose_text(provider: &str, model: &str, whose: Writes, cx: &mut App) {
    let of = whose.setting();
    let mut settings = vec![
        (format!("{of}_provider"), json!(provider)),
        (format!("{of}_model"), json!(model)),
    ];
    if whose == Writes::Notes {
        // Another model can refuse the effort of this one.
        settings.push(("current_llm_reasoning_effort".into(), json!("default")));
    }
    save(settings, cx);
}

/// The provider and the model that a setting names, if it names both.
pub fn chosen_model(settings: &Settings, of: &str) -> Option<(String, String)> {
    let provider = settings.text(&format!("{of}_provider"));
    let model = settings.text(&format!("{of}_model"));
    (!provider.is_empty() && !model.is_empty()).then_some((provider, model))
}

/// The speech model of a part of the app and whether it is its own, not the one
/// of the notes.
pub fn speech_of(settings: &Settings, whose: For) -> (Option<(String, String)>, bool) {
    match chosen_model(settings, choice_of(whose)) {
        Some(own) => (Some(own), true),
        None => (
            chosen_model(settings, choice_of(For::Notes)),
            whose == For::Notes,
        ),
    }
}

/// And the one that writes for it.
pub fn text_of(settings: &Settings, whose: Writes) -> (Option<(String, String)>, bool) {
    match chosen_model(settings, whose.setting()) {
        Some(own) => (Some(own), true),
        None if matches!(whose, Writes::Cleanup | Writes::Assistant) => {
            (chosen_model(settings, "current_llm"), false)
        }
        None => (None, true),
    }
}
