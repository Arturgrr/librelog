use std::collections::HashMap;
use std::io;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use chrome_native_host::{
    EndpointRecord, Hello, HelloReply, MAX_FRAME, PROTOCOL_VERSION, allowed_origin, encode_frame,
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;

use super::protocol::{
    BrowserMeetingEvent, BrowserMeetingMessage, BrowserMeetingReceived, BrowserMeetingStatus,
    read_message,
};
use super::register;

const HELLO_TIMEOUT: Duration = Duration::from_secs(5);
/// More tabs than anybody records at once.
const MAX_CONNECTIONS: usize = 8;

type Emit = Arc<dyn Fn(BrowserMeetingReceived) + Send + Sync>;
type Connections = Arc<Mutex<HashMap<String, mpsc::UnboundedSender<BrowserMeetingEvent>>>>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Running {
    task: tokio::task::JoinHandle<()>,
    record: PathBuf,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.task.abort();
        let _ = std::fs::remove_file(&self.record);
    }
}

pub(crate) struct BrowserMeeting {
    emit: Emit,
    connections: Connections,
    running: Mutex<Option<Running>>,
    status: Mutex<BrowserMeetingStatus>,
    starting: tokio::sync::Mutex<()>,
}

impl BrowserMeeting {
    pub(crate) fn new(emit: impl Fn(BrowserMeetingReceived) + Send + Sync + 'static) -> Self {
        Self {
            emit: Arc::new(emit),
            connections: Default::default(),
            running: Default::default(),
            status: Default::default(),
            starting: Default::default(),
        }
    }

    pub(crate) fn status(&self) -> BrowserMeetingStatus {
        lock(&self.status).clone()
    }

    /// Listens, says where, and tells the browsers about the host. Asking
    /// again while it runs only looks for browsers installed since.
    pub(crate) async fn start(&self, app: &str) -> BrowserMeetingStatus {
        let _guard = self.starting.lock().await;
        let mut status = BrowserMeetingStatus::default();
        match self.listen_and_register(app).await {
            Ok(browsers) => status.browsers = browsers,
            Err(error) => status.error = Some(error.to_string()),
        }
        status.running = lock(&self.running).is_some();
        *lock(&self.status) = status.clone();
        status
    }

    async fn listen_and_register(&self, app: &str) -> io::Result<Vec<String>> {
        let dir = chrome_native_host::endpoint_dir()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no data folder"))?;
        if lock(&self.running).is_none() {
            let running = listen(&dir, app, self.emit.clone(), self.connections.clone()).await?;
            *lock(&self.running) = Some(running);
        }
        tokio::task::spawn_blocking(move || register::register(&dir))
            .await
            .map_err(io::Error::other)?
    }

    /// Lets go of every tab and takes the host out of the browsers.
    pub(crate) async fn stop(&self) {
        let _guard = self.starting.lock().await;
        self.stop_listening();
        let _ = tokio::task::spawn_blocking(register::unregister).await;
        *lock(&self.status) = BrowserMeetingStatus::default();
    }

    pub(crate) fn stop_listening(&self) {
        drop(lock(&self.running).take());
        lock(&self.connections).clear();
    }

    pub(crate) fn send(&self, connection: &str, event: BrowserMeetingEvent) -> bool {
        lock(&self.connections)
            .get(connection)
            .is_some_and(|events| events.send(event).is_ok())
    }
}

async fn listen(
    dir: &Path,
    app: &str,
    emit: Emit,
    connections: Connections,
) -> io::Result<Running> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let record = EndpointRecord {
        protocol: PROTOCOL_VERSION,
        app: app.to_owned(),
        pid: std::process::id(),
        port: listener.local_addr()?.port(),
        secret: secret(),
        answer: secret(),
    };
    let path = dir.join(format!("{app}.json"));
    write_private(dir, &path, &serde_json::to_vec(&record)?)?;
    let task = tokio::spawn(async move {
        // Ends every connection with the listener.
        let mut serving = tokio::task::JoinSet::new();
        loop {
            tokio::select! {
                accepted = listener.accept() => {
                    let Ok((stream, _)) = accepted else {
                        tokio::time::sleep(Duration::from_millis(200)).await;
                        continue;
                    };
                    if serving.len() < MAX_CONNECTIONS {
                        serving.spawn(serve(
                            stream,
                            record.clone(),
                            emit.clone(),
                            connections.clone(),
                        ));
                    }
                }
                Some(_) = serving.join_next() => {}
            }
        }
    });
    Ok(Running { task, record: path })
}

fn secret() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

/// Replaces `path` with a file that was never readable by other users.
fn write_private(dir: &Path, path: &Path, body: &[u8]) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    io::Write::write_all(&mut file, body)?;
    file.persist(path).map_err(|error| error.error)?;
    Ok(())
}

fn same(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

async fn read_frame(reader: &mut (impl AsyncRead + Unpin)) -> io::Result<Vec<u8>> {
    let mut len = [0u8; 4];
    reader.read_exact(&mut len).await?;
    let len = u32::from_ne_bytes(len) as usize;
    if len > MAX_FRAME {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut body = vec![0u8; len];
    reader.read_exact(&mut body).await?;
    Ok(body)
}

async fn admit(stream: &mut TcpStream, record: &EndpointRecord) -> io::Result<bool> {
    let body = tokio::time::timeout(HELLO_TIMEOUT, read_frame(stream)).await??;
    let known = serde_json::from_slice::<Hello>(&body)
        .is_ok_and(|hello| same(&hello.secret, &record.secret) && allowed_origin(&hello.origin));
    // Nothing is said to a stranger.
    if known {
        let welcome = HelloReply::Welcome {
            protocol: PROTOCOL_VERSION,
            answer: record.answer.clone(),
        };
        stream.write_all(&encode_frame(&welcome)?).await?;
    }
    Ok(known)
}

/// Tells the window that the tab left, however the connection ends.
struct Connected {
    id: String,
    emit: Emit,
    connections: Connections,
}

impl Drop for Connected {
    fn drop(&mut self) {
        lock(&self.connections).remove(&self.id);
        (self.emit)(BrowserMeetingReceived {
            connection: self.id.clone(),
            message: BrowserMeetingMessage::MeetingDetach,
        });
    }
}

async fn serve(
    mut stream: TcpStream,
    record: EndpointRecord,
    emit: Emit,
    connections: Connections,
) {
    if !admit(&mut stream, &record).await.unwrap_or(false) {
        return;
    }
    let id = uuid::Uuid::new_v4().to_string();
    let (events, mut outgoing) = mpsc::unbounded_channel();
    lock(&connections).insert(id.clone(), events);
    let connected = Connected {
        id: id.clone(),
        emit: emit.clone(),
        connections,
    };
    let (mut reader, mut writer) = stream.into_split();
    let reading = async {
        while let Ok(body) = read_frame(&mut reader).await {
            if let Some(message) = read_message(&body) {
                emit(BrowserMeetingReceived {
                    connection: id.clone(),
                    message,
                });
            }
        }
    };
    let writing = async {
        while let Some(event) = outgoing.recv().await {
            let Ok(frame) = encode_frame(&event) else {
                continue;
            };
            if writer.write_all(&frame).await.is_err() || event.is_last() {
                break;
            }
        }
    };
    tokio::select! {
        () = reading => {}
        () = writing => {}
    }
    drop(connected);
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;
    use std::sync::mpsc as std_mpsc;

    use super::*;

    fn input(messages: &[serde_json::Value]) -> Vec<u8> {
        messages
            .iter()
            .flat_map(|message| encode_frame(message).unwrap())
            .collect()
    }

    /// The real host against the real listener.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_tab_starts_through_the_host_and_is_told_when_it_ends() {
        let dir = tempfile::tempdir().unwrap();
        let (seen, received) = std_mpsc::channel();
        let connections = Connections::default();
        let running = listen(
            dir.path(),
            "test",
            Arc::new(move |message| seen.send(message).unwrap()),
            connections.clone(),
        )
        .await
        .unwrap();

        let host_dir = dir.path().to_owned();
        let host = std::thread::spawn(move || {
            let start = serde_json::json!({
                "type": "meeting_start", "url": "https://meet.google.com/abc-defg-hij"
            });
            // A browser keeps stdin open for as long as the port is.
            let stdin = io::Read::chain(Cursor::new(input(&[start])), Waits);
            let mut stdout = Vec::new();
            chrome_native_host::run(
                stdin,
                &mut stdout,
                &host_dir,
                chrome_native_host::CHROME_ORIGIN,
            )
            .unwrap();
            stdout
        });

        let first = tokio::task::spawn_blocking(move || {
            let first = received.recv_timeout(Duration::from_secs(10)).unwrap();
            (first, received)
        });
        let (first, received) = first.await.unwrap();
        assert_eq!(
            first.message,
            BrowserMeetingMessage::MeetingStart {
                url: "https://meet.google.com/abc-defg-hij".into()
            }
        );
        lock(&connections)[&first.connection]
            .send(BrowserMeetingEvent::Ended)
            .unwrap();
        let stdout = tokio::task::spawn_blocking(move || host.join().unwrap())
            .await
            .unwrap();
        let mut stdout = Cursor::new(stdout);
        let told = std::iter::from_fn(|| chrome_native_host::read_frame(&mut stdout).unwrap())
            .map(|body| {
                serde_json::from_slice::<serde_json::Value>(&body).unwrap()["event"].clone()
            })
            .collect::<Vec<_>>();
        assert_eq!(told, ["connected", "ended"]);
        assert_eq!(
            received.recv().unwrap().message,
            BrowserMeetingMessage::MeetingDetach
        );
        drop(running);
        assert!(!dir.path().join("test.json").exists());
    }

    struct Waits;

    impl io::Read for Waits {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            std::thread::park_timeout(Duration::from_secs(30));
            Ok(0)
        }
    }

    #[tokio::test]
    async fn a_program_without_the_secret_is_dropped_unheard() {
        let dir = tempfile::tempdir().unwrap();
        let (seen, received) = std_mpsc::channel();
        let _running = listen(
            dir.path(),
            "test",
            Arc::new(move |message| seen.send(message).unwrap()),
            Connections::default(),
        )
        .await
        .unwrap();
        let record: EndpointRecord =
            serde_json::from_slice(&std::fs::read(dir.path().join("test.json")).unwrap()).unwrap();
        for hello in [
            Hello {
                protocol: PROTOCOL_VERSION,
                secret: "wrong".into(),
                origin: chrome_native_host::CHROME_ORIGIN.into(),
            },
            Hello {
                protocol: PROTOCOL_VERSION,
                secret: record.secret.clone(),
                origin: "https://meet.google.com".into(),
            },
        ] {
            let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, record.port))
                .await
                .unwrap();
            stream
                .write_all(&encode_frame(&hello).unwrap())
                .await
                .unwrap();
            assert!(read_frame(&mut stream).await.is_err());
        }
        assert!(received.try_recv().is_err());
    }
}
