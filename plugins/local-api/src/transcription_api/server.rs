use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use serde_json::json;

use super::bridge::Bridge;
use super::http::{self, ApiState, Queue};
use super::{API_VERSION, TranscriptionApiConfig, TranscriptionApiStatus};

/// Where a running server tells the CLI and other local tools its address and
/// token: beside the app's database, readable only by its owner, and removed
/// when the server stops.
pub(crate) const DISCOVERY_FILENAME: &str = "transcription-api.json";

const MIN_UPLOAD_MB: u32 = 1;
const MAX_UPLOAD_MB: u32 = 1024;

struct Running {
    config: TranscriptionApiConfig,
    url: String,
    shutdown: tokio::sync::watch::Sender<()>,
    discovery: Option<PathBuf>,
    _uploads: tempfile::TempDir,
}

/// The server's lifecycle. The desktop app starts it with its settings while
/// "Local transcription API" is on and stops it when it is turned off.
pub(crate) struct TranscriptionApi {
    pub(crate) bridge: Bridge,
    token: Arc<RwLock<String>>,
    running: tokio::sync::Mutex<Option<Running>>,
    error: std::sync::Mutex<Option<String>>,
}

impl TranscriptionApi {
    pub(crate) fn new(bridge: Bridge) -> Self {
        Self {
            bridge,
            token: Arc::default(),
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
        let mut running = self.running.lock().await;
        if let Some(current) = running.as_ref()
            && current.config == config
        {
            if let Some(path) = &current.discovery {
                self.write_discovery(path, &current.url);
            }
            return self.status_of(running.as_ref());
        }
        if let Some(previous) = running.take() {
            stop(previous);
        }
        match self.bind(config, discovery_dir).await {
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
        config: TranscriptionApiConfig,
        discovery_dir: Option<PathBuf>,
    ) -> Result<Running, String> {
        let listener =
            tokio::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, config.port)))
                .await
                .map_err(|error| format!("Could not listen on port {}: {error}", config.port))?;
        let port = listener
            .local_addr()
            .map_err(|error| error.to_string())?
            .port();
        let uploads = tempfile::Builder::new()
            .prefix("librelog-transcription-api-")
            .tempdir()
            .map_err(|error| format!("Could not create a folder for uploads: {error}"))?;
        let router = http::router(ApiState {
            backend: Arc::new(self.bridge.clone()),
            token: Arc::clone(&self.token),
            port,
            max_upload_bytes: config.max_upload_mb.clamp(MIN_UPLOAD_MB, MAX_UPLOAD_MB) as usize
                * 1024
                * 1024,
            allowed_origins: Arc::new(
                config
                    .allowed_origins
                    .iter()
                    .map(|origin| origin.trim().to_string())
                    .filter(|origin| !origin.is_empty())
                    .collect(),
            ),
            queue: Queue::new(),
            upload_dir: uploads.path().to_path_buf(),
        });
        let (shutdown, mut stopped) = tokio::sync::watch::channel(());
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
            config,
            url,
            shutdown,
            discovery,
            _uploads: uploads,
        })
    }

    pub(crate) async fn stop(&self) {
        if let Some(running) = self.running.lock().await.take() {
            stop(running);
        }
        self.set_error(None);
    }

    /// Stops listening when the app quits, so the discovery file doesn't
    /// outlive it.
    pub(crate) fn stop_blocking(&self) {
        if let Ok(mut running) = self.running.try_lock()
            && let Some(running) = running.take()
        {
            stop(running);
        }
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

fn stop(running: Running) {
    let _ = running.shutdown.send(());
    if let Some(path) = running.discovery {
        remove_own_discovery(&path);
    }
    tracing::info!("transcription_api_stopped");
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
}
