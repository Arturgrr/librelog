use std::{
    collections::HashMap,
    io::{self, BufRead as _, BufReader, Read as _, Write as _},
    net::{TcpListener, TcpStream},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

use serde_json::{Value, json};

use super::Vault;

/// Keys that are only in the memory.
#[derive(Clone, Default)]
pub struct FakeVault(Arc<Mutex<HashMap<String, String>>>);

impl FakeVault {
    pub fn keys(&self) -> MutexGuard<'_, HashMap<String, String>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Vault for FakeVault {
    fn read(&self, name: &str) -> anyhow::Result<Option<String>> {
        Ok(self.keys().get(name).cloned())
    }

    fn write(&self, name: &str, key: &str) -> anyhow::Result<()> {
        self.keys().insert(name.into(), key.into());
        Ok(())
    }

    fn forget(&self, name: &str) -> anyhow::Result<()> {
        self.keys().remove(name);
        Ok(())
    }
}

impl anlg_known_voices::Vault for FakeVault {
    fn read(&self, scope: &str, key: &str) -> Result<Option<String>, String> {
        Ok(self.keys().get(&format!("{scope}/{key}")).cloned())
    }

    fn write(&self, scope: &str, key: &str, value: &str) -> Result<(), String> {
        self.keys().insert(format!("{scope}/{key}"), value.into());
        Ok(())
    }

    fn delete(&self, scope: &str, key: &str) -> Result<(), String> {
        self.keys().remove(&format!("{scope}/{key}"));
        Ok(())
    }
}

/// A provider that takes one key.
pub struct FakeProvider {
    pub address: String,
    /// The addresses that it was asked for, and whether with the right key.
    pub asked: Arc<Mutex<Vec<(String, bool)>>>,
}

/// Serves a provider that answers `listing` to all that is read from it, and
/// `hello` to what its models are told. An empty `key` takes any.
pub fn serve_provider(key: &'static str, listing: Value) -> io::Result<FakeProvider> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let address = format!("http://{}/v1", listener.local_addr()?);
    let asked = Arc::new(Mutex::new(Vec::new()));
    let heard = asked.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = answer(stream, key, &listing, &heard);
        }
    });
    Ok(FakeProvider { address, asked })
}

fn answer(
    mut stream: TcpStream,
    key: &str,
    listing: &Value,
    asked: &Mutex<Vec<(String, bool)>>,
) -> io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut first = String::new();
    reader.read_line(&mut first)?;
    let (mut length, mut right) = (0, key.is_empty());
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line.trim().is_empty() {
            break;
        }
        let (name, value) = line.split_once(':').unwrap_or_default();
        if name.eq_ignore_ascii_case("content-length") {
            length = value.trim().parse().unwrap_or(0);
        }
        right |= value.split_whitespace().any(|word| word == key);
    }
    io::copy(&mut reader.take(length), &mut io::sink())?;
    let mut words = first.split_whitespace();
    let (method, path) = (words.next(), words.next().unwrap_or_default());
    asked
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push((path.to_owned(), right));
    let (status, kind, body) = if !right {
        let body = json!({ "error": { "message": "wrong key" } });
        (401, "application/json", body.to_string())
    } else if method == Some("GET") {
        (200, "application/json", listing.to_string())
    } else {
        // In the two ways of OpenAI.
        let piece = json!({
            "type": "response.output_text.delta",
            "delta": "hello",
            "choices": [{ "index": 0, "delta": { "content": "hello" }, "finish_reason": "stop" }],
        });
        let end = json!({ "type": "response.completed", "choices": [] });
        let body = format!("data: {piece}\n\ndata: {end}\n\ndata: [DONE]\n\n");
        (200, "text/event-stream", body)
    };
    write!(
        stream,
        "HTTP/1.1 {status} Answer\r\ncontent-type: {kind}\r\ncontent-length: {}\r\n\
         connection: close\r\n\r\n{body}",
        body.len(),
    )
}

/// An Ollama that gives a model once `open` says so, or never.
pub fn serve_pull(open: Arc<AtomicBool>) -> io::Result<String> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let address = format!("http://{}/v1", listener.local_addr()?);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let open = open.clone();
            std::thread::spawn(move || give(stream, &open));
        }
    });
    Ok(address)
}

fn give(mut stream: TcpStream, open: &AtomicBool) -> io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let (mut first, mut length) = (String::new(), 0);
    reader.read_line(&mut first)?;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line.trim().is_empty() {
            break;
        }
        if let Some(value) = line.to_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse().unwrap_or(0);
        }
    }
    let mut body = String::new();
    reader.take(length).read_to_string(&mut body)?;
    let has = open.load(Ordering::Relaxed);
    let whole = |body: Value| {
        let body = body.to_string();
        format!(
            "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        )
    };
    if !first.contains("/api/pull") {
        let models = if has {
            vec![json!({ "name": "qwen3:4b" })]
        } else {
            vec![]
        };
        let answer = json!({ "models": models, "capabilities": ["completion", "tools"] });
        return stream.write_all(whole(answer).as_bytes());
    }
    stream.write_all(b"HTTP/1.1 200 OK\r\nconnection: close\r\n\r\n")?;
    if !body.contains("qwen3:4b") {
        let error = json!({ "error": "pull model manifest: file does not exist" });
        return writeln!(stream, "{error}");
    }
    let layer = |digest: &str, completed: u32| json!({ "status": "pulling", "digest": digest, "total": 100, "completed": completed });
    writeln!(stream, "{}", json!({ "status": "pulling manifest" }))?;
    writeln!(stream, "{}\n{}", layer("a", 100), layer("b", 0))?;
    while !open.load(Ordering::Relaxed) {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    writeln!(
        stream,
        "{}\n{}",
        layer("b", 100),
        json!({ "status": "success" })
    )
}
