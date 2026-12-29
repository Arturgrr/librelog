//! Downloads a model into Ollama, without a terminal.

use std::collections::HashMap;

use futures::{
    StreamExt as _,
    channel::mpsc::{UnboundedSender, unbounded},
};
use gpui::{Context, SharedString, Task};
use serde::Deserialize;
use tokio::task::AbortHandle;

use super::{Kind, Providers, list::reason_in, provider};
use crate::i18n::tr;

/// The longest line of the progress.
const LONGEST: usize = 64 * 1024;

/// How far the last download is.
pub struct Pull {
    pub model: String,
    /// What Ollama says it does.
    pub status: Option<SharedString>,
    /// Of all that was announced so far.
    pub percent: u8,
    /// None while it goes on.
    pub ended: Option<Result<(), SharedString>>,
    stop: AbortHandle,
    _progress: Task<()>,
}

impl Drop for Pull {
    fn drop(&mut self) {
        self.stop.abort();
    }
}

struct Step {
    status: String,
    percent: u8,
}

#[derive(Deserialize)]
struct Line {
    #[serde(default)]
    status: String,
    digest: Option<String>,
    #[serde(default)]
    total: u64,
    #[serde(default)]
    completed: u64,
    error: Option<String>,
}

async fn pull(
    http: &reqwest::Client,
    base: &str,
    model: &str,
    steps: &UnboundedSender<Step>,
) -> Result<(), SharedString> {
    let base = base.trim_end_matches('/');
    let host = base.strip_suffix("/v1").unwrap_or(base);
    let lost = |error: reqwest::Error| {
        tracing::info!(%error, "a model was not downloaded into Ollama");
        tr("Unknown error")
    };
    let body = serde_json::json!({ "model": model, "stream": true }).to_string();
    let request = http.post(format!("{host}/api/pull")).body(body);
    let mut answer = request.send().await.map_err(lost)?;
    let status = answer.status();
    if !status.is_success() {
        let body = answer.bytes().await.map_err(lost)?;
        let reason = reason_in(&String::from_utf8_lossy(&body));
        return Err(match reason.is_empty() {
            true => format!("HTTP {}", status.as_u16()).into(),
            false => reason.into(),
        });
    }
    let mut layers: HashMap<String, (u64, u64)> = HashMap::new();
    let mut rest = Vec::new();
    let mut last = String::new();
    while let Some(piece) = answer.chunk().await.map_err(lost)? {
        rest.extend_from_slice(&piece);
        while let Some(end) = rest.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = rest.drain(..=end).collect();
            let Ok(line) = serde_json::from_slice::<Line>(&line) else {
                continue;
            };
            if let Some(error) = line.error {
                return Err(error.into());
            }
            if let Some(digest) = line.digest.filter(|_| line.total > 0) {
                layers.insert(digest, (line.completed.min(line.total), line.total));
            }
            let (done, total) = layers
                .values()
                .fold((0, 0), |sum, it| (sum.0 + it.0, sum.1 + it.1));
            last.clone_from(&line.status);
            let _ = steps.unbounded_send(Step {
                status: line.status,
                percent: (done * 100).checked_div(total).unwrap_or(0) as u8,
            });
        }
        if rest.len() > LONGEST {
            return Err(tr("Unknown error"));
        }
    }
    // Ollama ends with "success", or else it stopped on the way.
    if last == "success" {
        Ok(())
    } else {
        Err(tr("Unknown error"))
    }
}

impl Providers {
    pub fn pulled(&self) -> Option<&Pull> {
        self.pull.as_ref()
    }

    /// Goes on while other pages are open.
    pub fn pull(&mut self, model: String, cx: &mut Context<Self>) {
        let Some(ollama) = provider(Kind::Text, "ollama") else {
            return;
        };
        let connection = self.connections.entry((Kind::Text, ollama.id)).or_default();
        let address = connection.address_or(ollama, Kind::Text).to_owned();
        let http = self.http(&address, cx);
        let (steps, mut heard) = unbounded();
        let wanted = model.clone();
        let work = self.runtime.spawn(async move {
            let http = http.map_err(|error| SharedString::from(error.to_string()))?;
            pull(&http, &address, &wanted, &steps).await
        });
        let stop = work.abort_handle();
        let progress = cx.spawn(async move |this, cx| {
            while let Some(step) = heard.next().await {
                let _ = this.update(cx, |this, cx| {
                    if let Some(pull) = &mut this.pull {
                        pull.percent = step.percent;
                        pull.status = Some(step.status)
                            .filter(|it| !it.is_empty())
                            .map(Into::into);
                        cx.notify();
                    }
                });
            }
            let ended = work.await.unwrap_or_else(|_| Err(tr("Unknown error")));
            let _ = this.update(cx, |this, cx| {
                if let Some(pull) = &mut this.pull {
                    pull.ended = Some(ended);
                }
                this.list(Kind::Text, ollama, cx);
                cx.notify();
            });
        });
        self.pull = Some(Pull {
            model,
            status: None,
            percent: 0,
            ended: None,
            stop,
            _progress: progress,
        });
        cx.notify();
    }

    pub fn stop_pull(&mut self, cx: &mut Context<Self>) {
        self.pull = None;
        cx.notify();
    }
}
