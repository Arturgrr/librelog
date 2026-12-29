use std::{
    io::{self, BufRead as _, BufReader, Read as _, Write as _},
    net::{TcpListener, TcpStream},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use anlg_llm_client::Work;
use serde_json::{Value, json};

use super::{OnComputer, Standing, World};

/// The programs of a made-up computer.
#[derive(Clone)]
pub struct FakePrograms(Arc<Mutex<Standing>>);

impl FakePrograms {
    pub fn new(standing: Standing) -> Self {
        Self(Arc::new(Mutex::new(standing)))
    }

    pub fn set(&self, standing: Standing) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = standing;
    }
}

impl OnComputer for FakePrograms {
    fn standing(&self, _: &'static str) -> Work<Standing> {
        let standing = *self.0.lock().unwrap_or_else(PoisonError::into_inner);
        Box::pin(async move { Ok(standing) })
    }

    fn models(&self, _: &'static str) -> Work<Vec<String>> {
        Box::pin(async { Ok(vec!["default".into(), "gemini-3.8-pro".into()]) })
    }
}

/// Stands in for all the servers that sign in.
pub struct FakeSignIn {
    pub address: String,
    asked: Arc<Mutex<Vec<(String, String)>>>,
}

impl FakeSignIn {
    /// The address and the body of each request.
    pub fn asked(&self) -> MutexGuard<'_, Vec<(String, String)>> {
        self.asked.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn world(&self, programs: FakePrograms) -> World {
        World {
            programs: Arc::new(programs),
            instead: Some(self.address.clone()),
            chatgpt_port: 0,
        }
    }
}

/// Codes with a "wrong" in them are refused, and the first look at a device is
/// too early.
pub fn serve_sign_in() -> io::Result<FakeSignIn> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let address = format!("http://{}", listener.local_addr()?);
    let asked = Arc::new(Mutex::new(Vec::new()));
    let heard = asked.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = answer(stream, &heard);
        }
    });
    Ok(FakeSignIn { address, asked })
}

fn answer(mut stream: TcpStream, asked: &Mutex<Vec<(String, String)>>) -> io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut first = String::new();
    reader.read_line(&mut first)?;
    let mut length = 0;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let Some((name, value)) = line.split_once(':') else {
            break;
        };
        if name.eq_ignore_ascii_case("content-length") {
            length = value.trim().parse().unwrap_or(0);
        }
    }
    let mut body = String::new();
    reader.take(length).read_to_string(&mut body)?;
    let path = first.split_whitespace().nth(1).unwrap_or_default();
    let (times, waits) = {
        let mut asked = asked.lock().unwrap_or_else(PoisonError::into_inner);
        let polls = asked.iter().filter(|(before, _)| before == path).count();
        asked.push((path.to_owned(), body.clone()));
        (asked.len(), polls == 0 && body.contains("device_code"))
    };
    let (status, answer) = answer_to(path, &body, times, waits);
    let answer = answer.to_string();
    write!(
        stream,
        "HTTP/1.1 {status} Answer\r\ncontent-type: application/json\r\n\
         content-length: {}\r\nconnection: close\r\n\r\n{answer}",
        answer.len()
    )
}

fn answer_to(path: &str, body: &str, times: usize, waits: bool) -> (u16, Value) {
    match path {
        _ if body.contains("wrong") => (400, json!({ "error_description": "Not that code." })),
        _ if waits => (400, json!({ "error": "authorization_pending" })),
        "/login/device/code" | "/oauth2/device/code" => (
            200,
            json!({
                "device_code": "device",
                "user_code": "ABCD-1234",
                "verification_uri": "https://example.com/device",
                "interval": 1,
            }),
        ),
        "/login/oauth/access_token" => (200, json!({ "access_token": "github" })),
        "/copilot_internal/v2/token" => (
            200,
            json!({ "token": "copilot", "expires_at": 4_000_000_000_u64 }),
        ),
        _ => (
            200,
            json!({
                "access_token": format!("access-{times}"),
                "refresh_token": format!("refresh-{times}"),
                "expires_in": 3600,
            }),
        ),
    }
}
