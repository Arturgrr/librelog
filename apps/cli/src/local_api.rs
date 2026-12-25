//! The running desktop app's local API: found through the discovery file it
//! writes beside its database while "Local transcription API" is on, and
//! reached on 127.0.0.1 with the bearer token in that file.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;

use crate::{Args, Error, Result, db};

pub const DISCOVERY_FILENAME: &str = "transcription-api.json";
const API_VERSION: u64 = 1;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
/// For requests the app answers at once.
pub const QUICK_TIMEOUT: Duration = Duration::from_secs(30);
/// The app decodes the recording up to the last clip asked for.
const CLIPS_TIMEOUT: Duration = Duration::from_secs(180);

const NOT_RUNNING: &str = "Librelog's local API is not running. Open Librelog and turn on Settings > Agents and integrations > Local transcription API";

#[derive(Deserialize)]
struct Discovery {
    api_version: u64,
    url: String,
    token: String,
}

pub struct LocalApi {
    url: url::Url,
    token: String,
    discovery: PathBuf,
    client: reqwest::Client,
}

/// The discovery file of the database the other commands use.
pub fn discovery_path(args: &Args) -> Result<PathBuf> {
    let database = db::resolve_path(args)?;
    Ok(database
        .parent()
        .unwrap_or(Path::new("."))
        .join(DISCOVERY_FILENAME))
}

pub fn connect(args: &Args) -> Result<LocalApi> {
    LocalApi::from_discovery(&discovery_path(args)?)
}

impl LocalApi {
    pub fn from_discovery(path: &Path) -> Result<Self> {
        let unavailable = |reason: String| Error::LocalApiUnavailable(reason);
        let metadata = match std::fs::metadata(path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(unavailable(format!(
                    "{NOT_RUNNING} ({} not found).",
                    path.display()
                )));
            }
            Err(error) => {
                return Err(unavailable(format!(
                    "could not read {}: {error}",
                    path.display()
                )));
            }
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            // The token in it lets anyone holding it dictate and transcribe.
            if metadata.permissions().mode() & 0o077 != 0 {
                return Err(unavailable(format!(
                    "{} can be read by other users, so its token is not used. Turn the local transcription API off and on in Librelog to write it again.",
                    path.display()
                )));
            }
        }
        #[cfg(not(unix))]
        let _ = metadata;
        let contents = std::fs::read_to_string(path)
            .map_err(|error| unavailable(format!("could not read {}: {error}", path.display())))?;
        let discovery: Discovery = serde_json::from_str(&contents).map_err(|_| {
            unavailable(format!(
                "{} is not a Librelog discovery file. Turn the local transcription API off and on in Librelog to write it again.",
                path.display()
            ))
        })?;
        if discovery.api_version != API_VERSION {
            return Err(unavailable(format!(
                "Librelog's local API is version {}, and this CLI speaks version {API_VERSION}. Update Librelog and its CLI to the same release.",
                discovery.api_version
            )));
        }
        let url = url::Url::parse(&discovery.url)
            .ok()
            .filter(|url| {
                url.scheme() == "http"
                    && matches!(url.host_str(), Some("127.0.0.1" | "localhost"))
                    && url.port().is_some()
            })
            .ok_or_else(|| {
                unavailable(format!(
                    "{} names {}, which is not Librelog on this computer; its token is not sent there.",
                    path.display(),
                    discovery.url
                ))
            })?;
        if discovery.token.trim().is_empty() {
            return Err(unavailable(format!("{} has no token.", path.display())));
        }
        let client = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(CONNECT_TIMEOUT)
            .build()
            .map_err(|error| Error::operation("start the HTTP client", error.to_string()))?;
        Ok(Self {
            url,
            token: discovery.token.trim().to_string(),
            discovery: path.to_path_buf(),
            client,
        })
    }

    fn endpoint(&self, path: &str) -> String {
        format!("{}{path}", self.url.as_str().trim_end_matches('/'))
    }

    /// Sends `request` with the token. `timeout` bounds the whole exchange;
    /// without one it waits as long as the app does.
    async fn send(
        &self,
        request: reqwest::RequestBuilder,
        timeout: Option<Duration>,
    ) -> Result<reqwest::Response> {
        let request = request.bearer_auth(&self.token);
        let request = match timeout {
            Some(timeout) => request.timeout(timeout),
            None => request,
        };
        let response = request.send().await.map_err(|error| {
            if error.is_connect() {
                Error::LocalApiUnavailable(format!(
                    "{NOT_RUNNING} (nothing answers at {}; {} is left from an earlier run).",
                    self.url,
                    self.discovery.display()
                ))
            } else if error.is_timeout() {
                Error::LocalApiUnavailable(format!(
                    "Librelog did not answer at {} in time.",
                    self.url
                ))
            } else {
                Error::operation("call Librelog's local API", error.to_string())
            }
        })?;
        if response.status().is_success() {
            return Ok(response);
        }
        let status = response.status();
        let body: serde_json::Value = response
            .bytes()
            .await
            .ok()
            .and_then(|body| serde_json::from_slice(&body).ok())
            .unwrap_or_default();
        let code = body["error"]["code"]
            .as_str()
            .unwrap_or("http_error")
            .to_string();
        let message = body["error"]["message"]
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| format!("Librelog answered {status}."));
        if code == "invalid_api_key" {
            return Err(Error::LocalApiUnavailable(format!(
                "Librelog refused the token in {}: {message}",
                self.discovery.display()
            )));
        }
        Err(Error::Api { code, message })
    }

    pub async fn get_json(&self, path: &str) -> Result<serde_json::Value> {
        let response = self
            .send(self.client.get(self.endpoint(path)), Some(QUICK_TIMEOUT))
            .await?;
        read_json(response).await
    }

    pub async fn post_json(
        &self,
        path: &str,
        body: Option<serde_json::Value>,
        timeout: Option<Duration>,
    ) -> Result<serde_json::Value> {
        let mut request = self.client.post(self.endpoint(path));
        if let Some(body) = body {
            request = request
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .body(body.to_string());
        }
        read_json(self.send(request, timeout).await?).await
    }

    /// The parts of a meeting's recording in `ranges` (start and end in
    /// milliseconds) as base64 MP3s, in the same order; `None` past its end.
    pub async fn meeting_clips(
        &self,
        meeting_id: &str,
        ranges: &[(i64, i64)],
    ) -> Result<Vec<Option<String>>> {
        #[derive(Deserialize)]
        struct Clip {
            data: Option<String>,
        }
        #[derive(Deserialize)]
        struct Clips {
            clips: Vec<Clip>,
        }
        let mut path = self.url.clone();
        path.set_path("");
        if let Ok(mut segments) = path.path_segments_mut() {
            segments.extend(["v1", "meetings", meeting_id, "clips"]);
        }
        let ranges: Vec<_> = ranges
            .iter()
            .map(|(start, end)| serde_json::json!({ "start_ms": start, "end_ms": end }))
            .collect();
        let answer = self
            .post_json(
                path.path(),
                Some(serde_json::json!({ "clips": ranges })),
                Some(CLIPS_TIMEOUT),
            )
            .await?;
        let Clips { clips } = serde_json::from_value(answer)
            .map_err(|error| Error::operation("read Librelog's answer", error.to_string()))?;
        if clips.len() != ranges.len() {
            return Err(Error::operation(
                "read Librelog's answer",
                "it has another number of clips",
            ));
        }
        Ok(clips.into_iter().map(|clip| clip.data).collect())
    }

    /// Follows a server-sent event stream, handing each event's data to
    /// `on_event` until the app closes the stream.
    pub async fn events(
        &self,
        path: &str,
        mut on_event: impl FnMut(serde_json::Value) -> Result<()>,
    ) -> Result<()> {
        let mut response = self
            .send(
                self.client
                    .get(self.endpoint(path))
                    .header(reqwest::header::ACCEPT, "text/event-stream"),
                None,
            )
            .await?;
        // Bytes, so a character split between two chunks stays whole.
        let mut pending = Vec::new();
        loop {
            let chunk = response
                .chunk()
                .await
                .map_err(|error| Error::operation("read Librelog's events", error.to_string()))?;
            let Some(chunk) = chunk else {
                return Ok(());
            };
            pending.extend_from_slice(&chunk);
            let Some(end) = pending.windows(2).rposition(|pair| pair == b"\n\n") else {
                continue;
            };
            let whole = pending.drain(..end + 2).collect::<Vec<_>>();
            for data in event_data(&String::from_utf8_lossy(&whole)) {
                let value = serde_json::from_str(&data).map_err(|error| {
                    Error::operation("read Librelog's events", error.to_string())
                })?;
                on_event(value)?;
            }
        }
    }

    /// Uploads `audio` as OpenAI's multipart form with `fields`, and returns
    /// the response body as the app sent it.
    pub async fn transcribe(
        &self,
        file_name: &str,
        audio: Vec<u8>,
        fields: &[(&str, String)],
    ) -> Result<String> {
        let boundary = format!("librelog-cli-{}", uuid::Uuid::new_v4().simple());
        let body = multipart(&boundary, file_name, audio, fields);
        let request = self
            .client
            .post(self.endpoint("/v1/audio/transcriptions"))
            .header(
                reqwest::header::CONTENT_TYPE,
                format!("multipart/form-data; boundary={boundary}"),
            )
            .body(body);
        self.send(request, None)
            .await?
            .text()
            .await
            .map_err(|error| Error::operation("read the transcription", error.to_string()))
    }
}

/// The data of each event in `events`, whole events of a server-sent event
/// stream. Comments, such as keep-alives, carry no data and are skipped.
fn event_data(events: &str) -> Vec<String> {
    events
        .split("\n\n")
        .filter_map(|event| {
            let data = event
                .lines()
                .filter_map(|line| line.strip_prefix("data:"))
                .map(|data| data.strip_prefix(' ').unwrap_or(data))
                .collect::<Vec<_>>();
            (!data.is_empty()).then(|| data.join("\n"))
        })
        .collect()
}

async fn read_json(response: reqwest::Response) -> Result<serde_json::Value> {
    let failed = |error: String| Error::operation("read Librelog's answer", error);
    let body = response
        .bytes()
        .await
        .map_err(|error| failed(error.to_string()))?;
    serde_json::from_slice(&body).map_err(|error| failed(error.to_string()))
}

fn multipart(
    boundary: &str,
    file_name: &str,
    audio: Vec<u8>,
    fields: &[(&str, String)],
) -> Vec<u8> {
    let mut body = Vec::with_capacity(audio.len() + 1024);
    for (name, value) in fields {
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
            )
            .as_bytes(),
        );
    }
    let file_name: String = file_name
        .chars()
        .map(|c| if c == '"' || c.is_control() { '_' } else { c })
        .collect();
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{file_name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(&audio);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    body
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    pub(crate) fn write_discovery(dir: &Path, url: &str, token: &str) -> PathBuf {
        let path = dir.join(DISCOVERY_FILENAME);
        std::fs::write(
            &path,
            serde_json::json!({"api_version": 1, "url": url, "token": token, "pid": 1}).to_string(),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        path
    }

    /// A request the mock server received: its head and its body.
    pub(crate) type Received = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

    /// Answers each request with the next of `responses` (status, body), and
    /// keeps what it received.
    pub(crate) async fn mock_server(responses: Vec<(u16, String)>) -> (String, Received) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let received: Received = Arc::default();
        let seen = Arc::clone(&received);
        tokio::spawn(async move {
            for (status, body) in responses {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                let mut buffer = [0u8; 8192];
                let (head, body_start) = loop {
                    let read = stream.read(&mut buffer).await.unwrap();
                    request.extend_from_slice(&buffer[..read]);
                    if let Some(end) = request.windows(4).position(|w| w == b"\r\n\r\n") {
                        break (
                            String::from_utf8_lossy(&request[..end]).to_string(),
                            end + 4,
                        );
                    }
                };
                let length = head
                    .lines()
                    .find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse::<usize>().ok())?
                    })
                    .unwrap_or(0);
                while request.len() < body_start + length {
                    let read = stream.read(&mut buffer).await.unwrap();
                    request.extend_from_slice(&buffer[..read]);
                }
                seen.lock()
                    .unwrap()
                    .push((head, request[body_start..body_start + length].to_vec()));
                let response = format!(
                    "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(response.as_bytes()).await.unwrap();
                stream.shutdown().await.ok();
            }
        });
        (url, received)
    }

    fn unavailable(result: Result<LocalApi>) -> String {
        match result {
            Err(Error::LocalApiUnavailable(reason)) => reason,
            Err(other) => panic!("expected local_api_unavailable, got {other}"),
            Ok(_) => panic!("expected local_api_unavailable"),
        }
    }

    #[test]
    fn discovery_refuses_missing_foreign_and_unsafe_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(DISCOVERY_FILENAME);
        assert!(unavailable(LocalApi::from_discovery(&path)).contains("not running"));

        write_discovery(dir.path(), "http://example.com:47810", "llt_x");
        assert!(unavailable(LocalApi::from_discovery(&path)).contains("not Librelog"));

        std::fs::write(&path, "{").unwrap();
        assert!(unavailable(LocalApi::from_discovery(&path)).contains("not a Librelog discovery"));

        write_discovery(dir.path(), "http://127.0.0.1:47810", "llt_x");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
            assert!(unavailable(LocalApi::from_discovery(&path)).contains("other users"));
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        assert!(LocalApi::from_discovery(&path).is_ok());
    }

    #[tokio::test]
    async fn a_stale_file_says_the_app_is_not_running_and_errors_keep_the_apps_code() {
        let dir = tempfile::tempdir().unwrap();
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = closed.local_addr().unwrap().port();
        drop(closed);
        let path = write_discovery(dir.path(), &format!("http://127.0.0.1:{port}"), "llt_x");
        let api = LocalApi::from_discovery(&path).unwrap();
        let error = api.get_json("/v1/health").await.unwrap_err();
        assert_eq!(error.code(), "local_api_unavailable");
        assert_eq!(error.exit_code(), 5);

        let (url, received) = mock_server(vec![(
            409,
            r#"{"error":{"message":"Dictation is off.","code":"dictation_off"}}"#.into(),
        )])
        .await;
        let path = write_discovery(dir.path(), &url, "llt_secret");
        let api = LocalApi::from_discovery(&path).unwrap();
        let error = api
            .post_json("/v1/dictation/start", None, Some(QUICK_TIMEOUT))
            .await
            .unwrap_err();
        assert!(matches!(&error, Error::Api { code, .. } if code == "dictation_off"));
        let json: serde_json::Value = serde_json::from_str(&error.to_json()).unwrap();
        assert_eq!(json["error"]["api_code"], "dictation_off");
        let (head, _) = &received.lock().unwrap()[0];
        assert!(head.starts_with("POST /v1/dictation/start "));
        assert!(
            head.to_ascii_lowercase()
                .contains("authorization: bearer llt_secret")
        );
        assert!(head.contains(&format!("host: {}", url.trim_start_matches("http://"))));
    }

    #[test]
    fn event_data_skips_keep_alives() {
        assert_eq!(
            event_data(
                ": keep-alive\n\nevent: status\ndata: {\"a\":1}\n\nevent: status\ndata: {\"a\":2}\n\n"
            ),
            vec![r#"{"a":1}"#.to_string(), r#"{"a":2}"#.to_string()]
        );
    }
}
