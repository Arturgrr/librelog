//! The browser's end of the bridge between Librelog's browser extension and
//! the running app, and what both ends agree on.
//!
//! Ported from Anarlog's `crates/chrome-native-host` (MIT, Copyright (c)
//! Fastrepl, Inc., revision 4fa90060c3a145092b7c0438e374c66e873c5415). It
//! talks to the app over loopback instead of a Unix socket, so it also works
//! on Windows, and serves Firefox as well as Chromium browsers.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

pub const PROTOCOL_VERSION: u32 = 1;
/// The name both browsers know the host by.
pub const HOST_NAME: &str = "com.arturgrr.librelog.browser_meeting";
/// Fixed by the public `key` in the Chrome build's manifest.
pub const CHROME_ORIGIN: &str = "chrome-extension://pkbkcobicagijnngoeojlkanicilolpl/";
/// `browser_specific_settings.gecko.id` in the Firefox build's manifest.
pub const FIREFOX_ID: &str = "browser-meeting@librelog";
pub const MAX_FRAME: usize = 256 * 1024;

const ENDPOINT_DIR_NAME: &str = "librelog-browser-meeting";
const APP_TIMEOUT: Duration = Duration::from_secs(5);
const FORWARDED: &[&str] = &[
    "meeting_start",
    "meeting_pause",
    "meeting_resume",
    "meeting_stop",
    "meeting_detach",
    "meeting_cues",
    "meeting_chat",
    "meeting_chat_messages",
    "meeting_camera",
];
const NO_APP: &str = "Open Librelog, then click the extension again.";
const MISMATCH: &str = "Update Librelog and the extension together.";

/// Where the running app listens, in a file only its user can read. The two
/// secrets last as long as that run of the app: `secret` proves the host to
/// the app, `answer` proves the app to the host, so another program that got
/// hold of the port of an app that crashed learns nothing.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EndpointRecord {
    pub protocol: u32,
    pub app: String,
    pub pid: u32,
    pub port: u16,
    pub secret: String,
    pub answer: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Hello {
    pub protocol: u32,
    pub secret: String,
    pub origin: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HelloReply {
    Welcome { protocol: u32, answer: String },
    Refused { message: String },
}

pub fn allowed_origin(origin: &str) -> bool {
    origin == CHROME_ORIGIN || origin == FIREFOX_ID
}

/// Chromium passes the extension's origin; Firefox passes the path of the
/// host's manifest and then the extension's id.
pub fn extension_origin(args: impl IntoIterator<Item = String>) -> Option<String> {
    args.into_iter().find(|arg| allowed_origin(arg))
}

pub fn endpoint_dir() -> Option<PathBuf> {
    Some(dirs::data_dir()?.join(ENDPOINT_DIR_NAME))
}

/// Browsers frame messages with a length in the machine's own byte order; the
/// app's side uses the same.
pub fn read_frame(reader: &mut impl Read) -> io::Result<Option<Vec<u8>>> {
    let mut len = [0u8; 4];
    match reader.read_exact(&mut len) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(error) => return Err(error),
    }
    let len = u32::from_ne_bytes(len) as usize;
    if len > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "message too large",
        ));
    }
    let mut body = vec![0u8; len];
    reader.read_exact(&mut body)?;
    Ok(Some(body))
}

pub fn encode_frame(message: &impl Serialize) -> io::Result<Vec<u8>> {
    let body = serde_json::to_vec(message)?;
    let mut frame = (body.len() as u32).to_ne_bytes().to_vec();
    frame.extend_from_slice(&body);
    Ok(frame)
}

fn write_frame(writer: &mut impl Write, message: &impl Serialize) -> io::Result<()> {
    writer.write_all(&encode_frame(message)?)?;
    writer.flush()
}

fn tell_error(stdout: &mut impl Write, message: &str) -> io::Result<()> {
    write_frame(
        stdout,
        &serde_json::json!({ "event": "error", "message": message }),
    )
}

fn forwardable(message: &serde_json::Value) -> bool {
    message["type"]
        .as_str()
        .is_some_and(|kind| FORWARDED.contains(&kind))
}

/// The apps that said where they listen, latest first.
fn endpoints(dir: &Path) -> Vec<EndpointRecord> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return vec![];
    };
    let mut found = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "json"))
        .filter_map(|entry| {
            let metadata = std::fs::symlink_metadata(entry.path()).ok()?;
            if !metadata.is_file() || !private(&metadata) {
                return None;
            }
            let record: EndpointRecord =
                serde_json::from_slice(&std::fs::read(entry.path()).ok()?).ok()?;
            Some((metadata.modified().unwrap_or(std::time::UNIX_EPOCH), record))
        })
        .collect::<Vec<_>>();
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found.into_iter().map(|(_, record)| record).collect()
}

#[cfg(unix)]
fn private(metadata: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    metadata.permissions().mode() & 0o077 == 0
}

#[cfg(not(unix))]
fn private(_metadata: &std::fs::Metadata) -> bool {
    true
}

fn connect(records: &[EndpointRecord], origin: &str) -> Result<TcpStream, String> {
    let mut problem = NO_APP;
    for record in records {
        if record.protocol != PROTOCOL_VERSION {
            problem = MISMATCH;
            continue;
        }
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, record.port));
        let Ok(mut stream) = TcpStream::connect_timeout(&address, APP_TIMEOUT) else {
            continue;
        };
        let hello = Hello {
            protocol: PROTOCOL_VERSION,
            secret: record.secret.clone(),
            origin: origin.to_owned(),
        };
        if stream.set_read_timeout(Some(APP_TIMEOUT)).is_err()
            || write_frame(&mut stream, &hello).is_err()
        {
            continue;
        }
        let reply = read_frame(&mut stream)
            .ok()
            .flatten()
            .and_then(|body| serde_json::from_slice::<HelloReply>(&body).ok());
        match reply {
            Some(HelloReply::Welcome { protocol, answer })
                if protocol == PROTOCOL_VERSION && answer == record.answer =>
            {
                if stream.set_read_timeout(None).is_ok() {
                    return Ok(stream);
                }
            }
            Some(HelloReply::Refused { message }) => return Err(message),
            _ => {}
        }
    }
    Err(problem.into())
}

/// Passes messages between the browser and the app until either leaves.
pub fn run(
    stdin: impl Read + Send + 'static,
    stdout: &mut impl Write,
    dir: &Path,
    origin: &str,
) -> io::Result<()> {
    let mut from_app = match connect(&endpoints(dir), origin) {
        Ok(stream) => stream,
        Err(message) => return tell_error(stdout, &message),
    };
    write_frame(
        stdout,
        &serde_json::json!({ "event": "connected", "protocol": PROTOCOL_VERSION }),
    )?;
    let mut to_app = from_app.try_clone()?;
    std::thread::spawn(move || {
        let mut stdin = stdin;
        while let Ok(Some(body)) = read_frame(&mut stdin) {
            let Ok(message) = serde_json::from_slice::<serde_json::Value>(&body) else {
                continue;
            };
            if forwardable(&message) && write_frame(&mut to_app, &message).is_err() {
                break;
            }
        }
        // The app then lets go of the tab.
        let _ = to_app.shutdown(Shutdown::Write);
    });
    while let Some(body) = read_frame(&mut from_app)? {
        if let Ok(message) = serde_json::from_slice::<serde_json::Value>(&body) {
            write_frame(stdout, &message)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;
    use std::net::TcpListener;

    use serde_json::{Value, json};

    use super::*;

    fn record(dir: &Path, name: &str, port: u16) -> PathBuf {
        let path = dir.join(format!("{name}.json"));
        let record = EndpointRecord {
            protocol: PROTOCOL_VERSION,
            app: name.into(),
            pid: 1,
            port,
            secret: "secret".into(),
            answer: "answer".into(),
        };
        std::fs::write(&path, serde_json::to_vec(&record).unwrap()).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        path
    }

    /// An app that greets with `answer`, answers a start, and returns what it got.
    fn app(answer: &'static str) -> (u16, std::thread::JoinHandle<Vec<Value>>) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut got = vec![];
            while let Ok(Some(body)) = read_frame(&mut stream) {
                let message: Value = serde_json::from_slice(&body).unwrap();
                if message.get("secret").is_some() {
                    let welcome = HelloReply::Welcome {
                        protocol: PROTOCOL_VERSION,
                        answer: answer.into(),
                    };
                    write_frame(&mut stream, &welcome).unwrap();
                } else if message["type"] == "meeting_start" {
                    write_frame(&mut stream, &json!({"event": "started"})).unwrap();
                }
                got.push(message);
            }
            got
        });
        (port, handle)
    }

    fn talk(dir: &Path, messages: &[Value]) -> Vec<Value> {
        let input = messages
            .iter()
            .flat_map(|message| encode_frame(message).unwrap())
            .collect::<Vec<_>>();
        let mut output = Vec::new();
        run(Cursor::new(input), &mut output, dir, CHROME_ORIGIN).unwrap();
        let mut output = Cursor::new(output);
        std::iter::from_fn(|| read_frame(&mut output).unwrap())
            .map(|body| serde_json::from_slice(&body).unwrap())
            .collect()
    }

    #[test]
    fn passes_only_meet_messages_to_the_app() {
        let dir = tempfile::tempdir().unwrap();
        let (port, app) = app("answer");
        record(dir.path(), "app", port);
        let told = talk(
            dir.path(),
            &[
                json!({"type": "meeting_start", "url": "https://meet.google.com/abc-defg-hij"}),
                json!({"type": "run_this", "command": "x"}),
                json!({"type": "meeting_detach"}),
            ],
        );
        assert_eq!(told[0], json!({"event": "connected", "protocol": 1}));
        assert_eq!(told[1], json!({"event": "started"}));
        let got = app.join().unwrap();
        assert_eq!(got[0]["origin"], CHROME_ORIGIN);
        let kinds = got[1..].iter().map(|m| m["type"].as_str().unwrap());
        assert_eq!(
            kinds.collect::<Vec<_>>(),
            ["meeting_start", "meeting_detach"]
        );
    }

    #[test]
    fn a_program_that_took_a_dead_apps_port_is_not_believed() {
        let dir = tempfile::tempdir().unwrap();
        let (port, _app) = app("guess");
        record(dir.path(), "app", port);
        assert_eq!(
            talk(dir.path(), &[json!({"type": "meeting_start"})]),
            [json!({"event": "error", "message": NO_APP})]
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_record_others_can_read_is_skipped() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = record(dir.path(), "app", 1);
        assert_eq!(endpoints(dir.path()).len(), 1);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(endpoints(dir.path()).is_empty());
    }

    #[test]
    fn only_librelogs_own_extensions_start_the_host() {
        let args = |args: &[&str]| extension_origin(args.iter().map(|arg| arg.to_string()));
        assert_eq!(
            args(&[CHROME_ORIGIN, "--parent-window=0"]).as_deref(),
            Some(CHROME_ORIGIN)
        );
        assert_eq!(
            args(&["/home/a/.mozilla/x.json", FIREFOX_ID]).as_deref(),
            Some(FIREFOX_ID)
        );
        assert_eq!(
            args(&["chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/"]),
            None
        );
    }

    #[test]
    fn the_extension_builds_carry_the_ids_the_host_expects() {
        let manifest: Value = serde_json::from_str(include_str!(
            "../../../browser-extension/manifests/firefox.json"
        ))
        .unwrap();
        assert_eq!(
            manifest["browser_specific_settings"]["gecko"]["id"],
            FIREFOX_ID
        );
        let config = include_str!("../../../browser-extension/extension/config.js");
        assert!(config.contains(HOST_NAME));
    }
}
