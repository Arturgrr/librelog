//! `fetch` for scripts allowed to use the network: each request runs on its
//! own thread and answers over a channel, so the script's time limit always
//! holds.

use std::cell::Cell;
use std::io::Read;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Instant;

use serde::{Deserialize, Serialize};

const MAX_REQUESTS: u32 = 16;
const MAX_ANSWER_BYTES: u64 = 2 << 20;

#[derive(Deserialize)]
struct Request {
    url: String,
    method: String,
    headers: Vec<(String, String)>,
    body: Option<String>,
}

#[derive(Serialize)]
struct Answer {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

pub enum Next {
    Answer(u32, Result<String, String>),
    NothingPending,
    TimedOut,
}

pub struct Requests {
    allowed: bool,
    deadline: Instant,
    ids: crate::Ids,
    pending: Cell<u32>,
    send: Sender<(u32, Result<String, String>)>,
    receive: Receiver<(u32, Result<String, String>)>,
}

impl Requests {
    pub fn new(allowed: bool, deadline: Instant) -> Self {
        let (send, receive) = channel();
        Self {
            allowed,
            deadline,
            ids: crate::Ids::default(),
            pending: Cell::new(0),
            send,
            receive,
        }
    }

    /// Starts one request and returns its id, or says why it can't.
    pub fn start(&self, request: &str) -> Result<u32, String> {
        if !self.allowed {
            return Err("fetch: this script isn't allowed to use the network".into());
        }
        let request: Request = serde_json::from_str(request).map_err(|e| e.to_string())?;
        let id = self.ids.next();
        if id > MAX_REQUESTS {
            return Err(format!("fetch: a script can make {MAX_REQUESTS} requests"));
        }
        let (send, deadline) = (self.send.clone(), self.deadline);
        std::thread::Builder::new()
            .name("dictation-script-fetch".into())
            .spawn(move || {
                let _ = send.send((id, perform(request, deadline)));
            })
            .map_err(|error| error.to_string())?;
        self.pending.set(self.pending.get() + 1);
        Ok(id)
    }

    /// The next request to finish, waiting for it until the deadline.
    pub fn next(&self) -> Next {
        if self.pending.get() == 0 {
            return Next::NothingPending;
        }
        let left = self.deadline.saturating_duration_since(Instant::now());
        match self.receive.recv_timeout(left) {
            Ok((id, answer)) => {
                self.pending.set(self.pending.get() - 1);
                Next::Answer(id, answer)
            }
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => Next::TimedOut,
        }
    }
}

fn perform(request: Request, deadline: Instant) -> Result<String, String> {
    let url = url::Url::parse(&request.url).map_err(|error| error.to_string())?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("only http and https addresses work".into());
    }
    let describe = |error: reqwest::Error| {
        // Without its address, which may hold a key.
        let error = error.without_url();
        let mut text = error.to_string();
        let mut source = std::error::Error::source(&error);
        while let Some(cause) = source {
            text = format!("{text}: {cause}");
            source = cause.source();
        }
        text
    };
    // A redirect could reach a host the person was never shown.
    let host = url.host_str().map(str::to_owned);
    let client = reqwest::blocking::Client::builder()
        .timeout(deadline.saturating_duration_since(Instant::now()))
        .redirect(reqwest::redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() > 5 || attempt.url().host_str() != host.as_deref() {
                attempt.error("redirected to another host")
            } else {
                attempt.follow()
            }
        }))
        .build()
        .map_err(describe)?;
    let method = reqwest::Method::from_bytes(request.method.as_bytes())
        .map_err(|_| "the method isn't valid".to_string())?;
    let mut call = client.request(method, url);
    for (name, value) in request.headers {
        call = call.header(name, value);
    }
    if let Some(body) = request.body {
        call = call.body(body);
    }
    let response = call.send().map_err(describe)?;
    let status = response.status().as_u16();
    let headers = response
        .headers()
        .iter()
        .filter_map(|(name, value)| Some((name.to_string(), value.to_str().ok()?.to_owned())))
        .collect();
    let mut body = Vec::new();
    response
        .take(MAX_ANSWER_BYTES + 1)
        .read_to_end(&mut body)
        .map_err(|error| error.to_string())?;
    if body.len() as u64 > MAX_ANSWER_BYTES {
        return Err("the answer is larger than 2 MB".into());
    }
    serde_json::to_string(&Answer {
        status,
        headers,
        body: String::from_utf8_lossy(&body).into_owned(),
    })
    .map_err(|error| error.to_string())
}
