use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use serde_json::json;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;

use super::bridge::Bridge;
use super::http::{self, ApiState, Policy, Queue};
use super::{API_VERSION, MeetingStatus, TranscriptionApiConfig, TranscriptionApiStatus};

/// Where a running server tells the CLI and other local tools its address and
/// token: beside the app's database, readable only by its owner, and removed
/// when the server stops.
pub(crate) const DISCOVERY_FILENAME: &str = "transcription-api.json";

const MIN_UPLOAD_MB: u32 = 1;
const MAX_UPLOAD_MB: u32 = 1024;

/// How long a restart waits for the port the stopped server held.
const REBIND_WAIT: Duration = Duration::from_secs(2);
const REBIND_RETRY: Duration = Duration::from_millis(50);

struct Running {
    port: u16,
    url: String,
    shutdown: tokio::sync::watch::Sender<()>,
    /// Closes once the server has let go of its port.
    released: oneshot::Receiver<()>,
    discovery: Option<PathBuf>,
}

/// The server's listener, which says when it is dropped: axum stops
/// listening a moment after it is told to shut down, not at once.
struct Listener {
    inner: TcpListener,
    _released: oneshot::Sender<()>,
}

impl axum::serve::Listener for Listener {
    type Io = TcpStream;
    type Addr = SocketAddr;

    fn accept(&mut self) -> impl Future<Output = (Self::Io, Self::Addr)> + Send {
        axum::serve::Listener::accept(&mut self.inner)
    }

    fn local_addr(&self) -> std::io::Result<Self::Addr> {
        self.inner.local_addr()
    }
}

/// The server's lifecycle. The desktop app starts it with its settings while
/// "Local transcription API" is on and stops it when it is turned off.
/// The token, the upload limit and the allowed origins apply to a running
/// server at once; only a new port restarts it. Every server it runs shares
/// one queue, so a restart never runs two jobs at once.
pub(crate) struct TranscriptionApi {
    pub(crate) bridge: Bridge,
    token: Arc<RwLock<String>>,
    policy: Arc<RwLock<Policy>>,
    queue: Arc<Queue>,
    /// Kept across restarts, so a new server knows the meeting at once.
    meeting: tokio::sync::watch::Sender<MeetingStatus>,
    running: tokio::sync::Mutex<Option<Running>>,
    error: std::sync::Mutex<Option<String>>,
}

impl TranscriptionApi {
    pub(crate) fn new(bridge: Bridge) -> Self {
        Self {
            bridge,
            token: Arc::default(),
            policy: Arc::default(),
            queue: Queue::new(),
            meeting: tokio::sync::watch::Sender::default(),
            running: tokio::sync::Mutex::new(None),
            error: std::sync::Mutex::new(None),
        }
    }

    pub(crate) async fn start(
        &self,
        config: TranscriptionApiConfig,
        token: String,
        discovery_dir: Option<PathBuf>,
    ) -> TranscriptionApiStatus {
        *self
            .token
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = token;
        *self
            .policy
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Policy {
            max_upload_bytes: config.max_upload_mb.clamp(MIN_UPLOAD_MB, MAX_UPLOAD_MB) as usize
                * 1024
                * 1024,
            allowed_origins: config
                .allowed_origins
                .iter()
                .map(|origin| origin.trim().to_string())
                .filter(|origin| !origin.is_empty())
                .collect(),
        };
        let mut running = self.running.lock().await;
        if let Some(current) = running.as_ref()
            && current.port == config.port
        {
            if let Some(path) = &current.discovery {
                self.write_discovery(path, &current.url);
            }
            return self.status_of(running.as_ref());
        }
        if let Some(previous) = running.take() {
            stop(previous).await;
        }
        match self.bind(config.port, discovery_dir).await {
            Ok(started) => {
                *running = Some(started);
                self.set_error(None);
            }
            Err(error) => {
                tracing::warn!(error, "transcription_api_start_failed");
                self.set_error(Some(error));
            }
        }
        self.status_of(running.as_ref())
    }

    async fn bind(
        &self,
        configured_port: u16,
        discovery_dir: Option<PathBuf>,
    ) -> Result<Running, String> {
        let listener = listen(configured_port)
            .await
            .map_err(|error| format!("Could not listen on port {configured_port}: {error}"))?;
        let port = listener
            .local_addr()
            .map_err(|error| error.to_string())?
            .port();
        let uploads = tempfile::Builder::new()
            .prefix("librelog-transcription-api-")
            .tempdir()
            .map_err(|error| format!("Could not create a folder for uploads: {error}"))?;
        let (shutdown, mut stopped) = tokio::sync::watch::channel(());
        let router = http::router(ApiState {
            backend: Arc::new(self.bridge.clone()),
            token: Arc::clone(&self.token),
            port,
            policy: Arc::clone(&self.policy),
            queue: Arc::clone(&self.queue),
            uploads: Arc::new(uploads),
            meeting: self.meeting.subscribe(),
            stopping: shutdown.subscribe(),
        });
        let (released_sender, released) = oneshot::channel();
        let listener = Listener {
            inner: listener,
            _released: released_sender,
        };
        tokio::spawn(async move {
            let served = axum::serve(listener, router)
                .with_graceful_shutdown(async move {
                    let _ = stopped.changed().await;
                })
                .await;
            if let Err(error) = served {
                tracing::warn!(%error, "transcription_api_stopped");
            }
        });
        let url = format!("http://127.0.0.1:{port}");
        let discovery = discovery_dir.map(|dir| dir.join(DISCOVERY_FILENAME));
        if let Some(path) = &discovery {
            self.write_discovery(path, &url);
        }
        tracing::info!(port, "transcription_api_started");
        Ok(Running {
            port: configured_port,
            url,
            shutdown,
            released,
            discovery,
        })
    }

    pub(crate) async fn stop(&self) {
        let running = self.running.lock().await.take();
        if let Some(running) = running {
            stop(running).await;
        }
        self.set_error(None);
    }

    /// Stops listening when the app quits, so the discovery file doesn't
    /// outlive it.
    pub(crate) fn stop_blocking(&self) {
        if let Ok(mut running) = self.running.try_lock()
            && let Some(running) = running.take()
        {
            signal_stop(running);
        }
    }

    /// Tells the server, and every caller following the meeting, what it is
    /// doing now; an unchanged status wakes no one.
    pub(crate) fn set_meeting(&self, status: MeetingStatus) {
        self.meeting.send_if_modified(|current| {
            let changed = *current != status;
            *current = status;
            changed
        });
    }

    pub(crate) async fn status(&self) -> TranscriptionApiStatus {
        let running = self.running.lock().await;
        self.status_of(running.as_ref())
    }

    /// Uses a new token at once, for the server and the discovery file.
    pub(crate) async fn set_token(&self, token: String) {
        *self
            .token
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = token;
        let running = self.running.lock().await;
        if let Some(running) = running.as_ref()
            && let Some(path) = &running.discovery
        {
            self.write_discovery(path, &running.url);
        }
    }

    fn status_of(&self, running: Option<&Running>) -> TranscriptionApiStatus {
        TranscriptionApiStatus {
            running: running.is_some(),
            url: running.map(|running| running.url.clone()),
            error: self
                .error
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone(),
        }
    }

    fn set_error(&self, error: Option<String>) {
        *self
            .error
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = error;
    }

    fn write_discovery(&self, path: &Path, url: &str) {
        let token = self
            .token
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        let contents = json!({
            "api_version": API_VERSION,
            "url": url,
            "token": token,
            "pid": std::process::id(),
        });
        if let Err(error) = write_private(path, &contents.to_string()) {
            tracing::warn!(%error, "transcription_api_discovery_write_failed");
        }
    }
}

/// Listens on `port`, waiting up to [`REBIND_WAIT`] while the system still
/// holds it for a server that just stopped.
async fn listen(port: u16) -> std::io::Result<TcpListener> {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let deadline = tokio::time::Instant::now() + REBIND_WAIT;
    loop {
        match TcpListener::bind(address).await {
            Err(error)
                if error.kind() == std::io::ErrorKind::AddrInUse
                    && tokio::time::Instant::now() < deadline =>
            {
                tokio::time::sleep(REBIND_RETRY).await;
            }
            listened => return listened,
        }
    }
}

/// Stops accepting connections; requests already in progress finish.
fn signal_stop(running: Running) -> oneshot::Receiver<()> {
    let _ = running.shutdown.send(());
    if let Some(path) = running.discovery {
        remove_own_discovery(&path);
    }
    tracing::info!("transcription_api_stopped");
    running.released
}

/// Stops the server and waits until its port is free again.
async fn stop(running: Running) {
    let released = signal_stop(running);
    let _ = tokio::time::timeout(REBIND_WAIT, released).await;
}

/// Removes the discovery file only when this process wrote it: another
/// Librelog build sharing the folder may have its own server running.
fn remove_own_discovery(path: &Path) {
    let ours = std::fs::read_to_string(path)
        .ok()
        .and_then(|contents| serde_json::from_str::<serde_json::Value>(&contents).ok())
        .and_then(|contents| contents["pid"].as_u64())
        .is_some_and(|pid| pid == u64::from(std::process::id()));
    if ours {
        let _ = std::fs::remove_file(path);
    }
}

/// Writes `contents` readable and writable by the owner only, replacing the
/// file in one step so a reader never sees half of it.
fn write_private(path: &Path, contents: &str) -> std::io::Result<()> {
    use std::io::Write;
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let mut file = tempfile::Builder::new()
        .prefix(".transcription-api-")
        .tempfile_in(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.as_file()
            .set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    file.write_all(contents.as_bytes())?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::bridge::Bridge;
    use super::*;

    fn config(port: u16) -> TranscriptionApiConfig {
        TranscriptionApiConfig {
            port,
            max_upload_mb: 25,
            allowed_origins: Vec::new(),
        }
    }

    #[tokio::test]
    async fn a_running_server_publishes_an_owner_only_discovery_file_that_follows_the_token() {
        let dir = tempfile::tempdir().unwrap();
        let api = TranscriptionApi::new(Bridge::new(|_| {}));
        let status = api
            .start(
                config(0),
                "llt_first".into(),
                Some(dir.path().to_path_buf()),
            )
            .await;
        assert!(status.running, "{status:?}");
        let url = status.url.unwrap();
        let path = dir.path().join(DISCOVERY_FILENAME);
        let read = || -> serde_json::Value {
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap()
        };
        assert_eq!(read()["url"], url.as_str());
        assert_eq!(read()["token"], "llt_first");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }

        let unauthorized = reqwest::get(format!("{url}/v1/health")).await.unwrap();
        assert_eq!(unauthorized.status(), 401);
        api.set_token("llt_second".into()).await;
        assert_eq!(read()["token"], "llt_second");
        let healthy = reqwest::Client::new()
            .get(format!("{url}/v1/health"))
            .bearer_auth("llt_second")
            .send()
            .await
            .unwrap();
        assert_eq!(healthy.status(), 200);

        let taken = url.rsplit(':').next().unwrap().parse::<u16>().unwrap();
        let other = TranscriptionApi::new(Bridge::new(|_| {}));
        let conflict = other.start(config(taken), "llt_other".into(), None).await;
        assert!(!conflict.running);
        assert!(conflict.error.unwrap().contains(&taken.to_string()));

        api.stop().await;
        assert!(!path.exists());
        assert!(!api.status().await.running);
    }

    #[tokio::test]
    async fn the_server_restarts_on_its_port_and_follows_new_origins_without_one() {
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let api = TranscriptionApi::new(Bridge::new(|_| {}));
        for _ in 0..20 {
            let started = api.start(config(port), "llt_token".into(), None).await;
            assert!(started.running, "{started:?}");
            api.stop().await;
        }

        let url = api
            .start(config(port), "llt_token".into(), None)
            .await
            .url
            .unwrap();
        let from = |origin: &'static str| {
            reqwest::Client::new()
                .get(format!("{url}/v1/health"))
                .bearer_auth("llt_token")
                .header("origin", origin)
                .send()
        };
        assert_eq!(from("https://app.example").await.unwrap().status(), 403);
        let changed = TranscriptionApiConfig {
            allowed_origins: vec![" https://app.example ".into()],
            ..config(port)
        };
        let status = api.start(changed, "llt_token".into(), None).await;
        assert_eq!(status.url.as_deref(), Some(url.as_str()));
        assert_eq!(from("https://app.example").await.unwrap().status(), 200);
        api.stop().await;
    }
}
