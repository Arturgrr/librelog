//! What other programs reach this app through: the local API, which also dictates and
//! records for them, and the MCP server over HTTP. Both follow the settings.

mod control;
mod jobs;
mod meeting;
mod notices;
mod outside;
mod requests;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
#[cfg(test)]
mod tests;

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use anlg_agent_setup::write_agents_file;
use anlg_db_core::Db;
use anlg_fs_sync_core::FsSyncCore;
use anlg_local_api::{
    mcp_server::{self, McpServer, McpServerStatus},
    transcription_api::{
        AnnotationRequestState, DictationControlRequest, TranscriptionApi, TranscriptionApiConfig,
        TranscriptionApiJob, TranscriptionApiJobOutcome, TranscriptionApiModel,
        TranscriptionApiStatus,
        bridge::{Bridge, BridgeEvent},
        clips::{ClipError, ClipRange, may_leave},
        token::{MCP_SECRET_KEY, SECRET_KEY, generate, is_token},
    },
};
use futures::{
    StreamExt as _,
    channel::mpsc::{UnboundedSender, unbounded},
};
use gpui::{App, AppContext as _, Context, Entity, Global, Task};
use tokio::runtime::Runtime;
use tokio_util::sync::CancellationToken;

pub use outside::{Outside, ThisComputer};
pub use requests::asker;

use crate::{
    annotate::{self, annotate},
    dictation::{self, Reply, dictation},
    models::{self, Here, Model, models},
    preferences::preferences,
    store::{self, Keys, SETTINGS_TABLES, Settings, Store},
};
use meeting::Meeting;

/// The current app has 47810 and 47811, and both can be open.
const API_PORT: u16 = 47_820;
const MCP_PORT: u16 = 47_821;

pub const API_PORT_SETTING: &str = "local_transcription_api_port";
pub const MCP_PORT_SETTING: &str = "mcp_http_port";

/// The port that was chosen, or else the one of this app.
pub fn port(settings: &Settings, key: &str) -> u16 {
    let own = if key == MCP_PORT_SETTING {
        MCP_PORT
    } else {
        API_PORT
    };
    settings
        .chosen(key)
        .and_then(|port| port.as_f64())
        .map_or(own, |port| port as u16)
}

pub fn allowed_origins(text: &str) -> Vec<String> {
    text.split(|it: char| it.is_whitespace() || it == ',')
        .filter(|origin| !origin.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Which of the two servers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Server {
    Api,
    Mcp,
}

impl Server {
    fn secret(self) -> &'static str {
        match self {
            Self::Api => SECRET_KEY,
            Self::Mcp => MCP_SECRET_KEY,
        }
    }
}

/// What the servers are told, one thing after the other.
enum Change {
    Api(Option<TranscriptionApiConfig>),
    Mcp(Option<u16>),
    NewToken(
        Server,
        futures::channel::oneshot::Sender<Result<String, String>>,
    ),
    Look,
}

enum Message {
    Asked(BridgeEvent),
    Status(TranscriptionApiStatus, McpServerStatus),
}

/// The part that works on its own threads.
struct Servers {
    api: TranscriptionApi,
    mcp: McpServer,
    outside: Arc<dyn Outside>,
    database: PathBuf,
    profile: PathBuf,
}

impl Servers {
    async fn token(&self, server: Server) -> Result<String, String> {
        let outside = self.outside.clone();
        run_blocking(move || {
            let key = server.secret();
            match outside.read_secret(key)? {
                Some(token) if is_token(&token) => Ok(token),
                _ => {
                    let token = generate();
                    outside.write_secret(key, &token)?;
                    Ok(token)
                }
            }
        })
        .await
    }

    async fn new_token(&self, server: Server) -> Result<String, String> {
        let outside = self.outside.clone();
        let token = generate();
        let new = token.clone();
        run_blocking(move || outside.write_secret(server.secret(), &new)).await?;
        match server {
            Server::Api => self.api.set_token(token.clone()).await,
            Server::Mcp => {
                if let Some(port) = self.mcp.port().await {
                    self.start_mcp(port).await;
                }
            }
        }
        Ok(token)
    }

    async fn start_mcp(&self, port: u16) {
        let ready = async {
            let cli = self.outside.cli_binary();
            let cli = cli.ok_or("The CLI is not included in this build of Librelog.")?;
            Ok::<_, String>((cli, self.token(Server::Mcp).await?))
        };
        match ready.await {
            Ok((cli, token)) => self.mcp.start(&cli, &self.database, port, token).await,
            Err(error) => self.mcp.could_not_start(error).await,
        }
    }

    async fn start_api(&self, config: TranscriptionApiConfig) -> Option<String> {
        match self.token(Server::Api).await {
            Ok(token) => {
                let folder = Some(self.profile.clone());
                self.api.start(config, token, folder).await;
                None
            }
            Err(error) => Some(error),
        }
    }
}

async fn run_blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| error.to_string())?
}

/// What a job of the API is done with.
#[derive(Clone)]
struct Desk {
    db: Arc<Db>,
    keys: Keys,
    here: Here,
    /// Someone dictates, who goes first.
    dictating: Arc<AtomicBool>,
}

pub struct Agents {
    runtime: Runtime,
    servers: Arc<Servers>,
    changes: UnboundedSender<Change>,
    desk: Desk,
    api: Option<TranscriptionApiConfig>,
    mcp: Option<u16>,
    api_status: Option<TranscriptionApiStatus>,
    mcp_status: Option<McpServerStatus>,
    jobs: HashMap<String, CancellationToken>,
    /// The dictation that each command waits for.
    prints: HashMap<String, String>,
    meeting: Meeting,
    asked: Option<annotate::Request>,
    _messages: Task<()>,
    _notices: Task<()>,
}

struct Installed(Entity<Agents>);

impl Global for Installed {}

pub fn agents(cx: &App) -> Option<Entity<Agents>> {
    cx.try_global::<Installed>().map(|it| it.0.clone())
}

/// Has to come after dictation and annotations.
pub fn install(keys: Keys, outside: Arc<dyn Outside>, cx: &mut App) -> anyhow::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("librelog-agents")
        .enable_all()
        .build()?;
    let store = cx.global::<Store>().clone();
    let (messages, mut heard) = unbounded();
    let (changes, asked) = unbounded();
    let servers = Arc::new(Servers {
        api: TranscriptionApi::new(bridge(&store, messages.clone())),
        mcp: McpServer::default(),
        outside,
        database: absolute(store.database()),
        profile: store.profile().to_owned(),
    });
    runtime.spawn(serve(servers.clone(), asked, messages));
    let (outside, folder) = (servers.outside.clone(), servers.profile.clone());
    runtime.spawn_blocking(move || {
        if let Err(error) = write_agents_file(&folder) {
            tracing::error!(%error, "the guide for agents was not written");
        }
        outside.keep_cli();
    });
    let desk = Desk {
        db: store.db(),
        keys,
        here: models::here(cx),
        dictating: Arc::default(),
    };
    let agents = cx.new(|cx| {
        cx.observe(&preferences(cx), |this: &mut Agents, _, cx| this.follow(cx))
            .detach();
        cx.observe(&models(cx), |this: &mut Agents, _, cx| this.tell_model(cx))
            .detach();
        cx.observe(&dictation(cx), |this: &mut Agents, dictation, cx| {
            let status = dictation.read(cx).status();
            let busy = status.capture.is_some() || !status.jobs.is_empty();
            this.desk.dictating.store(busy, Ordering::Relaxed);
        })
        .detach();
        cx.on_app_quit(|this: &mut Agents, _| {
            this.servers.api.stop_blocking();
            this.servers.mcp.stop_blocking();
            async {}
        })
        .detach();
        requests::follow(cx);
        let mut this = Agents {
            runtime,
            servers,
            changes,
            desk,
            api: None,
            mcp: None,
            api_status: None,
            mcp_status: None,
            jobs: HashMap::new(),
            prints: HashMap::new(),
            meeting: Meeting::follow(cx),
            asked: None,
            _notices: notices::follow(cx),
            _messages: cx.spawn(async move |this, cx| {
                while let Some(message) = heard.next().await {
                    if this.update(cx, |this, cx| this.take(message, cx)).is_err() {
                        return;
                    }
                }
            }),
        };
        this.follow(cx);
        this
    });
    cx.set_global(Installed(agents));
    Ok(())
}

fn absolute(path: PathBuf) -> PathBuf {
    std::path::absolute(&path).unwrap_or(path)
}

fn bridge(store: &Store, messages: UnboundedSender<Message>) -> Bridge {
    let (db, files, of) = (store.db(), store.files(), store.db());
    Bridge::new(move |event| match event {
        BridgeEvent::DataChanged(tables) => {
            db.change_notifier().notify_external_change(&tables);
        }
        BridgeEvent::SettingsChanged(_) => {
            let tables = SETTINGS_TABLES.iter().map(|it| String::from(*it));
            let tables: Vec<_> = tables.collect();
            db.change_notifier().notify_external_change(&tables);
        }
        event => {
            let _ = messages.unbounded_send(Message::Asked(event));
        }
    })
    .with_clips(move |note, ranges| cut_clips(of.clone(), files.clone(), note, ranges))
}

async fn cut_clips(
    db: Arc<Db>,
    files: Arc<FsSyncCore>,
    note: String,
    ranges: Vec<ClipRange>,
) -> Result<Vec<Vec<u8>>, ClipError> {
    if !may_leave(db.pool(), &note).await? {
        return Err(ClipError::NoMeeting);
    }
    let ranges: Vec<_> = ranges.iter().map(|it| (it.start_ms, it.end_ms)).collect();
    let cut = tokio::task::spawn_blocking(move || {
        let Ok(Some(recording)) = store::recording(&files, &note) else {
            return Err(ClipError::NoRecording);
        };
        let folder = recording.parent().ok_or(ClipError::NoRecording)?;
        anlg_fs_sync_core::audio::clips(folder, &ranges).map_err(ClipError::from)
    });
    cut.await.map_err(|_| ClipError::Failed)?
}

/// Starts and stops the servers in the order that it was asked for.
async fn serve(
    servers: Arc<Servers>,
    mut changes: futures::channel::mpsc::UnboundedReceiver<Change>,
    messages: UnboundedSender<Message>,
) {
    let mut api_error = None;
    while let Some(change) = changes.next().await {
        match change {
            Change::Api(Some(config)) => api_error = servers.start_api(config).await,
            Change::Api(None) => {
                servers.api.stop().await;
                api_error = None;
            }
            Change::Mcp(Some(port)) => servers.start_mcp(port).await,
            Change::Mcp(None) => servers.mcp.stop().await,
            Change::NewToken(server, answer) => {
                let _ = answer.send(servers.new_token(server).await);
            }
            Change::Look => {}
        }
        let mut api = servers.api.status().await;
        api.error = api.error.or_else(|| api_error.clone());
        let mcp = servers.mcp.status().await;
        if messages.unbounded_send(Message::Status(api, mcp)).is_err() {
            return;
        }
    }
}

impl Agents {
    /// Nothing until it was looked at.
    pub fn api(&self) -> Option<&TranscriptionApiStatus> {
        self.api_status.as_ref()
    }

    pub fn mcp(&self) -> Option<&McpServerStatus> {
        self.mcp_status.as_ref()
    }

    pub fn outside(&self) -> Arc<dyn Outside> {
        self.servers.outside.clone()
    }

    /// Looks at the servers again, for one may have stopped by itself.
    pub fn look(&self) {
        self.change(Change::Look);
    }

    fn change(&self, change: Change) {
        let _ = self.changes.unbounded_send(change);
    }

    pub fn token(&self, server: Server, cx: &App) -> Task<Result<String, String>> {
        let servers = self.servers.clone();
        let work = self
            .runtime
            .spawn(async move { servers.token(server).await });
        cx.background_spawn(async move { work.await.map_err(|error| error.to_string())? })
    }

    /// Those that have the old one are refused from now on.
    pub fn new_token(&self, server: Server, cx: &App) -> Task<Result<String, String>> {
        let (sender, made) = futures::channel::oneshot::channel();
        self.change(Change::NewToken(server, sender));
        cx.background_spawn(async move { made.await.map_err(|error| error.to_string())? })
    }

    /// Writes the file that Claude Desktop installs the MCP server from.
    pub fn write_bundle(
        &self,
        file: PathBuf,
        installed: String,
        cx: &App,
    ) -> Task<Result<(), String>> {
        let cli = self.servers.outside.cli_binary();
        let work = self.runtime.spawn(async move {
            let cli = cli.ok_or("The CLI is not included in this build of Librelog.")?;
            mcp_server::write_bundle(&cli, &file.to_string_lossy(), &installed).await
        });
        cx.background_spawn(async move { work.await.map_err(|error| error.to_string())? })
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        let settings = preferences(cx).read(cx).settings();
        let api =
            settings
                .is_on("local_transcription_api_enabled")
                .then(|| TranscriptionApiConfig {
                    port: port(&settings, API_PORT_SETTING),
                    max_upload_mb: settings.number("local_transcription_api_max_upload_mb") as u32,
                    allowed_origins: allowed_origins(
                        &settings.text("local_transcription_api_allowed_origins"),
                    ),
                });
        if self.api != api {
            if api.is_none() {
                self.stop_answering(cx);
            }
            self.api.clone_from(&api);
            self.change(Change::Api(api));
        }
        let mcp = settings
            .is_on("mcp_http_enabled")
            .then(|| port(&settings, MCP_PORT_SETTING));
        if self.mcp != mcp {
            self.mcp = mcp;
            self.change(Change::Mcp(mcp));
        }
        self.tell_model(cx);
    }

    /// Nobody can ask anything any more.
    fn stop_answering(&mut self, cx: &mut Context<Self>) {
        for (_, job) in self.jobs.drain() {
            job.cancel();
        }
        requests::end(cx);
    }

    /// The model that the API has, which is the one of the notes when it runs here.
    fn tell_model(&self, cx: &App) {
        let settings = preferences(cx).read(cx).settings();
        let (provider, id) = jobs::chosen(&settings);
        let model = store::local_speech(&settings, &provider, &id).map(|local| {
            let ready = match &local {
                models::LocalSpeech::File(file) => file.is_file(),
                models::LocalSpeech::Model(model) => {
                    models(cx).read(cx).is_here(&Model::Speech(model.clone()))
                }
            };
            TranscriptionApiModel {
                id,
                provider,
                ready,
            }
        });
        let model = model.filter(|_| self.api.is_some());
        self.servers.api.bridge.set_model(model);
    }

    fn take(&mut self, message: Message, cx: &mut Context<Self>) {
        match message {
            Message::Status(api, mcp) => {
                (self.api_status, self.mcp_status) = (Some(api), Some(mcp));
                cx.notify();
            }
            Message::Asked(event) => match event {
                BridgeEvent::Job(job) => self.transcribe(job, cx),
                BridgeEvent::Cancelled(job) => {
                    if let Some(job) = self.jobs.get(&job.id) {
                        job.cancel();
                    }
                }
                BridgeEvent::Control(request) => self.dictate(request, cx),
                BridgeEvent::ControlAbandoned(request) => {
                    if let Some(id) = self.prints.remove(&request.id) {
                        dictation(cx).update(cx, |it, cx| it.abandon(id, cx));
                    }
                }
                BridgeEvent::App(request) => {
                    let done = control::answer(&request, cx);
                    let servers = self.servers.clone();
                    cx.spawn(async move |_, _| {
                        servers.api.bridge.complete_app(&request.id, done.await);
                    })
                    .detach();
                }
                BridgeEvent::Annotation(request) => requests::ask(request, cx),
                // They were told where they came from.
                BridgeEvent::SettingsChanged(_) | BridgeEvent::DataChanged(_) => {}
            },
        }
    }

    fn transcribe(&mut self, job: TranscriptionApiJob, cx: &mut Context<Self>) {
        let stop = CancellationToken::new();
        let id = job.id.clone();
        self.jobs.insert(id.clone(), stop.clone());
        let desk = self.desk.clone();
        let work = self.runtime.spawn(jobs::run(desk, job, stop));
        cx.spawn(async move |this, cx| {
            let outcome = work
                .await
                .unwrap_or_else(|error| TranscriptionApiJobOutcome::Failed {
                    code: "transcription_failed".into(),
                    message: error.to_string(),
                });
            let _ = this.update(cx, |this, _| {
                this.jobs.remove(&id);
                this.servers.api.bridge.complete(&id, outcome);
            });
        })
        .detach();
    }

    fn dictate(&mut self, request: DictationControlRequest, cx: &mut Context<Self>) {
        let DictationControlRequest {
            id,
            action,
            print,
            microphone,
        } = request;
        let reply = dictation(cx).update(cx, |it, cx| it.control(action, print, microphone, cx));
        match reply {
            Reply::Now(outcome) => {
                self.servers.api.bridge.complete_control(&id, outcome);
            }
            Reply::Later {
                dictation: of,
                text,
            } => {
                self.prints.insert(id.clone(), of);
                cx.spawn(async move |this, cx| {
                    let outcome = text.await.unwrap_or_else(|_| {
                        dictation::failed("unavailable", "The dictation was cancelled.")
                    });
                    let _ = this.update(cx, |this, _| {
                        this.prints.remove(&id);
                        this.servers.api.bridge.complete_control(&id, outcome);
                    });
                })
                .detach();
            }
        }
    }

    fn report(&self, request: &str, state: AnnotationRequestState) {
        let bridge = &self.servers.api.bridge;
        bridge.set_annotation_request(request, state);
    }

    /// What a program asks the person to show, until they answer.
    pub fn asked(&self) -> Option<&annotate::Request> {
        self.asked.as_ref()
    }

    /// Begins to record what was asked for.
    pub fn show_it(&mut self, cx: &mut Context<Self>) {
        annotate(cx).update(cx, |annotate, cx| annotate.record(cx));
    }

    pub fn decline(&mut self, request: String, cx: &mut Context<Self>) {
        annotate(cx).update(cx, |annotate, cx| annotate.decline(request, cx));
    }
}
