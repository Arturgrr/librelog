use std::path::PathBuf;

use anlg_server_protocol::ServerKind;

/// What the binary decides at start; the owner's settings live in the database.
#[derive(Debug, Clone)]
pub struct Config {
    pub kind: ServerKind,
    pub default_name: String,
    pub version: String,
    pub data_dir: PathBuf,
    /// Where the public link pages are served, when it differs from the API's own.
    pub public_url: Option<String>,
    /// Where this API is reached, for links in e-mails and pairing QR codes.
    pub api_url: Option<String>,
    pub workers: usize,
    /// Trust `X-Forwarded-For` from a reverse proxy in front of the server.
    pub trust_proxy: bool,
    pub ffmpeg: String,
    pub ffprobe: String,
    /// Watchtower's HTTP update endpoint and token, when the server runs under Docker.
    pub update_hook: Option<(String, String)>,
    /// GitHub releases API for the latest server version.
    pub update_check_url: Option<String>,
    pub update_command: String,
    pub data_region: Option<String>,
}

impl Config {
    pub fn for_tests(kind: ServerKind, data_dir: PathBuf) -> Self {
        Self {
            kind,
            default_name: "Test".into(),
            version: "0.0.0-test".into(),
            data_dir,
            public_url: Some("http://public.test".into()),
            api_url: Some("http://api.test".into()),
            workers: 1,
            trust_proxy: false,
            ffmpeg: "ffmpeg".into(),
            ffprobe: "ffprobe".into(),
            update_hook: None,
            update_check_url: None,
            update_command: "docker compose pull && docker compose up -d".into(),
            data_region: None,
        }
    }

    pub fn replica_dir(&self) -> PathBuf {
        self.data_dir.join("replicas")
    }

    pub fn models_dir(&self) -> PathBuf {
        self.data_dir.join("models")
    }

    pub fn temp_dir(&self) -> PathBuf {
        self.data_dir.join("tmp")
    }
}
