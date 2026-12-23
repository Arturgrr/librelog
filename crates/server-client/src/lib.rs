//! The app's side of a Librelog server.
//!
//! [`Client`] speaks the server's API; [`sync_space`] keeps the local library
//! and one space on the server in step, sealing every row first when the
//! space is end-to-end encrypted.

mod copy;
pub use copy::{CopyProgress, CopyReport, CopyStep, CopyTarget, copy_account, upload_annotation};

use std::time::Duration;

use anlg_e2ee::WorkspaceKey;
use anlg_server_protocol::*;
use anlg_server_sync::{ApplyReport, IncomingRow, Scope, Waiting, teams};
use reqwest::{Method, StatusCode};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use sqlx::SqlitePool;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The server answered with an error of its own.
    #[error("{message}")]
    Api {
        status: u16,
        code: String,
        message: String,
    },
    #[error("cannot reach the server: {0}")]
    Network(String),
    #[error("the server speaks API {0}, this app speaks {API_MAJOR}; update the {1}")]
    Incompatible(u32, &'static str),
    #[error(transparent)]
    Sync(#[from] anlg_server_sync::Error),
    #[error("{0}")]
    Invalid(String),
}

impl Error {
    pub fn status(&self) -> Option<u16> {
        match self {
            Self::Api { status, .. } => Some(*status),
            _ => None,
        }
    }

    /// The device was removed or its token revoked: pair again.
    pub fn is_unauthorized(&self) -> bool {
        self.status() == Some(401)
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

impl From<reqwest::Error> for Error {
    fn from(error: reqwest::Error) -> Self {
        Self::Network(error.to_string())
    }
}

#[derive(Clone)]
pub struct Client {
    base: String,
    token: Option<String>,
    http: reqwest::Client,
}

/// Turns what a person typed into the server's address.
pub fn normalize_url(input: &str) -> Result<String> {
    let input = input.trim().trim_end_matches('/');
    let with_scheme = if input.contains("://") {
        input.to_string()
    } else if input.starts_with("localhost") || input.starts_with("127.") {
        format!("http://{input}")
    } else {
        format!("https://{input}")
    };
    let url = url::Url::parse(&with_scheme).map_err(|_| {
        Error::Invalid("Enter the server's address, such as librelog.example.com.".into())
    })?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(Error::Invalid(
            "The address must start with https://.".into(),
        ));
    }
    Ok(url.as_str().trim_end_matches('/').to_string())
}

impl Client {
    pub fn new(base: &str, token: Option<String>) -> Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("Librelog/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(120))
            .build()?;
        Ok(Self {
            base: normalize_url(base)?,
            token,
            http,
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base
    }

    pub fn with_token(&self, token: String) -> Self {
        Self {
            token: Some(token),
            ..self.clone()
        }
    }

    fn request(&self, method: Method, path: &str) -> reqwest::RequestBuilder {
        let mut request = self.http.request(method, format!("{}{path}", self.base));
        if let Some(token) = &self.token {
            request = request.bearer_auth(token);
        }
        request
    }

    async fn read<T: DeserializeOwned>(response: reqwest::Response) -> Result<T> {
        let status = response.status();
        if status.is_success() {
            let bytes = response.bytes().await?;
            let bytes = if bytes.is_empty() {
                &b"null"[..]
            } else {
                &bytes[..]
            };
            return serde_json::from_slice(bytes).map_err(|e| Error::Invalid(e.to_string()));
        }
        let body: Option<ApiError> = response.json().await.ok();
        Err(match body {
            Some(body) => Error::Api {
                status: status.as_u16(),
                code: body.error.code,
                message: body.error.message,
            },
            None => Error::Api {
                status: status.as_u16(),
                code: "http".into(),
                message: format!("The server answered {status}."),
            },
        })
    }

    async fn send<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Option<&impl Serialize>,
    ) -> Result<T> {
        let mut request = self.request(method, path);
        if let Some(body) = body {
            request = request.json(body);
        }
        Self::read(request.send().await?).await
    }

    pub async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        self.send(Method::GET, path, None::<&()>).await
    }

    pub async fn post<T: DeserializeOwned>(&self, path: &str, body: &impl Serialize) -> Result<T> {
        self.send(Method::POST, path, Some(body)).await
    }

    pub async fn patch<T: DeserializeOwned>(&self, path: &str, body: &impl Serialize) -> Result<T> {
        self.send(Method::PATCH, path, Some(body)).await
    }

    pub async fn put<T: DeserializeOwned>(&self, path: &str, body: &impl Serialize) -> Result<T> {
        self.send(Method::PUT, path, Some(body)).await
    }

    pub async fn delete(&self, path: &str) -> Result<()> {
        self.send::<Value>(Method::DELETE, path, None::<&()>)
            .await
            .map(drop)
    }

    /// Who the server is, after checking this app can talk to it.
    pub async fn info(&self) -> Result<ServerInfo> {
        let info: ServerInfo = self.get("/v1/info").await?;
        if !compatible(info.api_major) {
            let outdated = if info.api_major > API_MAJOR {
                "app"
            } else {
                "server"
            };
            return Err(Error::Incompatible(info.api_major, outdated));
        }
        Ok(info)
    }

    pub async fn pair(&self, request: &PairRequest) -> Result<PairResponse> {
        self.post("/v1/pair", request).await
    }

    pub async fn me(&self) -> Result<User> {
        self.get("/v1/me").await
    }

    pub async fn spaces(&self) -> Result<Vec<Space>> {
        self.get("/v1/spaces").await
    }

    pub async fn create_space(&self, request: &CreateSpace) -> Result<Space> {
        self.post("/v1/spaces", request).await
    }

    pub async fn key_grants(&self, space_id: &str) -> Result<Vec<KeyGrant>> {
        self.get(&format!("/v1/spaces/{space_id}/keys")).await
    }

    pub async fn push(&self, space_id: &str, request: &PushChanges) -> Result<PushResult> {
        self.post(&format!("/v1/spaces/{space_id}/changes"), request)
            .await
    }

    pub async fn pull(&self, space_id: &str, after: i64, limit: i64) -> Result<PullResult> {
        self.get(&format!(
            "/v1/spaces/{space_id}/changes?after={after}&limit={limit}"
        ))
        .await
    }

    /// Uploads a file in parts and returns it once the server has it whole.
    pub async fn upload(&self, request: &CreateFile, bytes: &[u8]) -> Result<FileInfo> {
        let file = self.start_upload(request).await?;
        let part_size = file.part_size.max(1) as usize;
        for (index, chunk) in bytes.chunks(part_size).enumerate() {
            self.upload_part(&file.id, index as i64, chunk.to_vec())
                .await?;
        }
        self.complete_upload(&file.id).await
    }

    pub async fn start_upload(&self, request: &CreateFile) -> Result<FileInfo> {
        self.post("/v1/files", request).await
    }

    pub async fn upload_part(&self, file_id: &str, index: i64, bytes: Vec<u8>) -> Result<()> {
        let response = self
            .request(Method::PUT, &format!("/v1/files/{file_id}/parts/{index}"))
            .body(bytes)
            .send()
            .await?;
        Self::read::<Value>(response).await.map(drop)
    }

    pub async fn complete_upload(&self, file_id: &str) -> Result<FileInfo> {
        self.post(&format!("/v1/files/{file_id}/complete"), &())
            .await
    }

    pub async fn download(&self, file_id: &str) -> Result<Vec<u8>> {
        let response = self
            .request(Method::GET, &format!("/v1/files/{file_id}"))
            .send()
            .await?;
        if response.status() != StatusCode::OK {
            return Self::read::<Value>(response).await.map(|_| Vec::new());
        }
        Ok(response.bytes().await?.to_vec())
    }

    pub async fn create_job(&self, request: &CreateJob) -> Result<Job> {
        self.post("/v1/jobs", request).await
    }

    /// The job, once it ends or after `wait` seconds.
    pub async fn job(&self, id: &str, wait: Option<u64>) -> Result<Job> {
        match wait {
            Some(seconds) => self.get(&format!("/v1/jobs/{id}?wait={seconds}")).await,
            None => self.get(&format!("/v1/jobs/{id}")).await,
        }
    }

    pub async fn search(&self, request: &SearchRequest) -> Result<Value> {
        self.post("/v1/search", request).await
    }

    pub async fn search_words(&self, request: &SearchRequest) -> Result<Value> {
        self.post("/v1/search/words", request).await
    }

    pub async fn publish(&self, request: &CreatePublication) -> Result<CreatedPublication> {
        self.post("/v1/publications", request).await
    }

    pub async fn claim_mcp(&self, user_code: &str) -> Result<McpApproval> {
        self.post(
            "/v1/mcp/approvals/claim",
            &serde_json::json!({ "userCode": user_code }),
        )
        .await
    }

    pub async fn decide_mcp(&self, id: &str, decision: &ApproveMcp) -> Result<()> {
        self.post::<Value>(&format!("/v1/mcp/approvals/{id}"), decision)
            .await
            .map(drop)
    }
}

/// What one round of syncing did.
#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncOutcome {
    pub pushed: usize,
    pub pulled: usize,
    pub applied: usize,
    pub kept_local: usize,
    /// Changes that would have touched the notes of another space here.
    pub refused: usize,
    /// Changes this device could not open (a key it lacks, a newer app).
    pub unreadable: usize,
    pub cursor: i64,
}

/// One space this device syncs with.
pub struct SyncTarget<'a> {
    pub space_id: &'a str,
    /// Whose notes go there: the personal library's or one team's.
    pub scope: &'a Scope,
    /// This person's devices on the server.
    pub own_devices: &'a [String],
    /// `false` for a role that only reads the space.
    pub writes: bool,
    /// The space key when the space is end-to-end encrypted.
    pub key: Option<&'a WorkspaceKey>,
    pub device_id: &'a str,
    /// The last sequence number this device applied.
    pub cursor: i64,
}

const PUSH_BATCH: i64 = 500;
const PULL_BATCH: i64 = 500;

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default()
}

/// Pushes what changed here, then applies what changed elsewhere.
///
/// Rows edited here and not pushed yet keep the local edit; it goes out on
/// the next round. Save `cursor` from the outcome for the next call.
pub async fn sync_space(
    client: &Client,
    pool: &SqlitePool,
    target: SyncTarget<'_>,
) -> Result<SyncOutcome> {
    let mut outcome = SyncOutcome {
        cursor: target.cursor,
        ..Default::default()
    };
    // The first time, everything here waits to be pushed: what the space has
    // that is newer comes first, so an old copy never replaces it.
    if target.cursor == 0 {
        pull(client, pool, &target, Waiting::Newest, &mut outcome).await?;
    }
    if target.writes {
        push(client, pool, &target, &mut outcome).await?;
    }
    pull(client, pool, &target, Waiting::Keep, &mut outcome).await?;
    Ok(outcome)
}

async fn push(
    client: &Client,
    pool: &SqlitePool,
    target: &SyncTarget<'_>,
    outcome: &mut SyncOutcome,
) -> Result<()> {
    let writer = anlg_server_sync::writer_id(target.device_id);
    loop {
        let rows = teams::pending(pool, target.scope, PUSH_BATCH).await?;
        if rows.is_empty() {
            break;
        }
        let edited_at = now_ms();
        let changes = rows
            .iter()
            .map(|row| match target.key {
                Some(key) => anlg_server_sync::to_sealed_change(
                    key,
                    target.space_id,
                    &writer,
                    row.generation.max(0) as u64,
                    row,
                    edited_at,
                ),
                None => Ok(anlg_server_sync::to_plain_change(row, edited_at)),
            })
            .collect::<Result<Vec<_>, _>>()?;
        client
            .push(
                target.space_id,
                &PushChanges {
                    base_seq: outcome.cursor,
                    changes,
                },
            )
            .await?;
        if let Scope::Team(team) = target.scope {
            teams::sent(pool, team, &rows).await?;
        }
        anlg_server_sync::acknowledge(pool, &rows).await?;
        outcome.pushed += rows.len();
        if (rows.len() as i64) < PUSH_BATCH {
            break;
        }
    }
    Ok(())
}

async fn pull(
    client: &Client,
    pool: &SqlitePool,
    target: &SyncTarget<'_>,
    waiting: Waiting,
    outcome: &mut SyncOutcome,
) -> Result<()> {
    loop {
        let page = client
            .pull(target.space_id, outcome.cursor, PULL_BATCH)
            .await?;
        let mut incoming: Vec<IncomingRow> = Vec::new();
        for pulled in &page.changes {
            outcome.cursor = outcome.cursor.max(pulled.seq);
            outcome.pulled += 1;
            if pulled.device_id.as_deref() == Some(target.device_id) {
                continue;
            }
            match anlg_server_sync::open_change(&pulled.change, target.space_id, target.key) {
                Ok(row) => incoming.push(IncomingRow {
                    mine: pulled
                        .device_id
                        .as_ref()
                        .is_some_and(|id| target.own_devices.contains(id)),
                    ..row
                }),
                Err(_) => outcome.unreadable += 1,
            }
        }
        if !incoming.is_empty() {
            let ApplyReport {
                applied,
                kept_local,
                refused,
                failed,
                ..
            } = anlg_server_sync::apply_in(pool, target.scope, &incoming, waiting).await?;
            outcome.applied += applied;
            outcome.kept_local += kept_local;
            outcome.refused += refused;
            outcome.unreadable += failed.len();
        }
        outcome.cursor = outcome
            .cursor
            .max(if page.has_more { 0 } else { page.head_seq });
        if !page.has_more {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
