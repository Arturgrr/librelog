//! The address of this computer that ChatGPT sends the browser back to with the
//! code of a sign-in.

use std::time::Duration;

use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::{TcpListener, TcpStream},
};
use url::Url;

use super::ByCode;
use crate::{
    i18n::tr,
    identity::{NAME, SCHEME},
};

const LONGEST: usize = 16 * 1024;
/// As long as the current app waits.
const OPEN: Duration = Duration::from_secs(600);
const PATIENCE: Duration = Duration::from_secs(5);

/// Closes once it is dropped.
pub struct Callback {
    listener: TcpListener,
}

impl Callback {
    /// Fails when another program is at the port.
    pub async fn open(port: u16) -> std::io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", port)).await?;
        Ok(Self { listener })
    }

    #[cfg(test)]
    pub fn port(&self) -> u16 {
        self.listener.local_addr().unwrap().port()
    }

    /// The code of a sign-in with its state, once the browser brings them. None
    /// when nothing came for a long time.
    pub async fn code(self, session: &ByCode) -> Option<String> {
        let wait = async {
            loop {
                let Ok((stream, _)) = self.listener.accept().await else {
                    continue;
                };
                let read = tokio::time::timeout(PATIENCE, answer(stream, session)).await;
                if let Ok(Ok(Some(code))) = read {
                    return code;
                }
            }
        };
        tokio::time::timeout(OPEN, wait).await.ok()
    }
}

async fn answer(mut stream: TcpStream, session: &ByCode) -> std::io::Result<Option<String>> {
    let mut asked = Vec::new();
    let mut buffer = [0; 1024];
    while asked.len() < LONGEST && !asked.windows(4).any(|end| end == b"\r\n\r\n") {
        let read = stream.read(&mut buffer).await?;
        if read == 0 {
            break;
        }
        asked.extend_from_slice(&buffer[..read]);
    }
    let asked = String::from_utf8_lossy(&asked);
    let code = asked.strip_prefix("GET ").and_then(|rest| {
        let path = rest.split_whitespace().next()?;
        code_in(path).filter(|code| session.is_ended_by(code))
    });
    let page = page(code.is_some());
    let status = if code.is_some() {
        "200 OK"
    } else {
        "404 Not Found"
    };
    let head = format!(
        "HTTP/1.1 {status}\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\n\
         cache-control: no-store\r\nreferrer-policy: no-referrer\r\nconnection: close\r\n\r\n",
        page.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(page.as_bytes()).await?;
    stream.shutdown().await?;
    Ok(code)
}

fn code_in(path: &str) -> Option<String> {
    let url = Url::parse("http://localhost").ok()?.join(path).ok()?;
    let field = |name| {
        let found = url.query_pairs().find(|(key, _)| key == name);
        let value = found.map(|(_, value)| value.trim().to_owned());
        value.filter(|value| !value.is_empty())
    };
    if url.path() != "/auth/callback" {
        return None;
    }
    let code = field("code")?;
    Some(match field("state") {
        Some(state) => format!("{code}#{state}"),
        None => code,
    })
}

fn page(done: bool) -> String {
    let (title, text) = if done {
        (
            tr("Connected successfully"),
            tr("Returning to Librelog to finish connecting."),
        )
    } else {
        (
            tr("Something went wrong"),
            tr("Please close this window and try again."),
        )
    };
    let open = if done {
        format!("<script>location.href = \"{SCHEME}://focus\"</script>")
    } else {
        String::new()
    };
    format!(
        "<!doctype html><meta charset=\"utf-8\"><title>{NAME}</title>\
         <style>:root{{color-scheme:light dark}}body{{font:16px system-ui;text-align:center;\
         margin:30vh 24px}}h1{{font-size:28px;font-weight:500}}</style>\
         <h1>{title}</h1><p>{text}</p>{open}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_browser_brings_the_code() {
        let callback = Callback::open(0).await.unwrap();
        let address = format!("http://127.0.0.1:{}", callback.port());
        let code = tokio::spawn(async move { callback.code(&ByCode::waiting_for("a b")).await });
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        for wrong in [
            "/favicon.ico",
            "/auth/callback?error=access_denied",
            "/auth/callback?code=ac_2&state=other",
        ] {
            let answer = http.get(format!("{address}{wrong}")).send().await.unwrap();
            assert_eq!(answer.status(), 404);
        }
        let right = format!("{address}/auth/callback?code=ac_1&state=a%20b");
        let page = http.get(right).send().await.unwrap().text().await.unwrap();
        assert!(page.contains("://focus") && !page.contains("ac_1"));
        assert_eq!(code.await.unwrap().as_deref(), Some("ac_1#a b"));
    }
}
