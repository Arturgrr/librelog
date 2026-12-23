//! JSON over HTTPS with the person's key, within the service's limits.

use std::time::Duration;

use reqwest::{RequestBuilder, StatusCode, header::RETRY_AFTER};
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::{Error, Result, Stop};

const TIMEOUT: Duration = Duration::from_secs(90);
const TRIES: u32 = 5;
/// Longer waits, such as a day's quota used up, are left to the person.
const LONGEST_WAIT: Duration = Duration::from_secs(90);
/// Granola allows 5 requests a second, and Fireflies one on paid plans.
const PAUSE: Duration = Duration::from_millis(220);

pub(crate) struct Api {
    pub name: &'static str,
    base: String,
    key: String,
    client: reqwest::Client,
    stop: Stop,
}

impl Api {
    pub fn new(name: &'static str, base: &str, key: &str, stop: Stop) -> Result<Self> {
        let key = key.trim();
        if key.is_empty() || !key.chars().all(|c| c.is_ascii_graphic()) {
            return Err(Error::Key(name));
        }
        Ok(Self {
            name,
            base: base.to_owned(),
            key: key.to_owned(),
            client: reqwest::Client::builder()
                .timeout(TIMEOUT)
                .build()
                .map_err(|error| network(name, error))?,
            stop,
        })
    }

    pub async fn get<T: DeserializeOwned>(&self, path: &str, query: &[(&str, &str)]) -> Result<T> {
        let url = format!("{}{path}", self.base);
        self.send(|| self.client.get(&url).query(query)).await
    }

    pub async fn post<T: DeserializeOwned>(&self, body: &Value) -> Result<T> {
        self.send(|| self.client.post(&self.base).json(body)).await
    }

    async fn send<T: DeserializeOwned>(&self, request: impl Fn() -> RequestBuilder) -> Result<T> {
        let mut last = Error::Limit(self.name);
        for attempt in 0..TRIES {
            self.pause(PAUSE).await?;
            let response = match request().bearer_auth(&self.key).send().await {
                Ok(response) => response,
                Err(error) => {
                    last = network(self.name, error);
                    self.pause(Duration::from_secs(1 << attempt)).await?;
                    continue;
                }
            };
            let status = response.status();
            if status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error() {
                let wait = response
                    .headers()
                    .get(RETRY_AFTER)
                    .and_then(|value| value.to_str().ok()?.parse().ok())
                    .map_or(Duration::from_secs(2 << attempt), Duration::from_secs);
                last = if status == StatusCode::TOO_MANY_REQUESTS {
                    Error::Limit(self.name)
                } else {
                    self.answered(&status.to_string())
                };
                if wait > LONGEST_WAIT {
                    return Err(last);
                }
                self.pause(wait).await?;
                continue;
            }
            if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
                return Err(Error::Key(self.name));
            }
            let body = response
                .bytes()
                .await
                .map_err(|error| network(self.name, error))?;
            if status == StatusCode::PAYLOAD_TOO_LARGE {
                return Err(Error::TooLarge);
            }
            if !status.is_success() {
                let told = serde_json::from_slice::<Value>(&body)
                    .ok()
                    .and_then(|body| message(&body))
                    .unwrap_or_else(|| status.to_string());
                return Err(self.answered(&told));
            }
            return serde_json::from_slice(&body)
                .map_err(|error| self.answered(&format!("unexpected answer ({error})")));
        }
        Err(last)
    }

    pub fn answered(&self, reason: &str) -> Error {
        Error::Service {
            service: self.name,
            reason: reason.chars().take(300).collect(),
        }
    }

    async fn pause(&self, wait: Duration) -> Result<()> {
        const STEP: Duration = Duration::from_millis(200);
        let mut left = wait;
        loop {
            self.stop.check()?;
            if left.is_zero() {
                return Ok(());
            }
            let step = left.min(STEP);
            tokio::time::sleep(step).await;
            left -= step;
        }
    }
}

fn message(body: &Value) -> Option<String> {
    [&body["message"], &body["error"]["message"], &body["error"]]
        .into_iter()
        .find_map(|value| value.as_str().map(str::to_owned))
}

fn network(service: &'static str, error: reqwest::Error) -> Error {
    // Its own text can carry the address with what was asked.
    Error::Network {
        service,
        reason: error.without_url().to_string(),
    }
}
