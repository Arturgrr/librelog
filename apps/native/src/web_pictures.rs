//! The pictures of a note that are only links on the web, asked for when they
//! are shown, as the current app does. Nothing is sent with the question: no
//! cookies, no sign-in and no page they are in.

use std::{rc::Rc, time::Duration};

use anyhow::{Context as _, bail, ensure};
use futures::{FutureExt as _, StreamExt as _, future::BoxFuture};
use gpui::{App, Global};
use reqwest::header::LOCATION;
use url::Url;

use crate::store::{Settings, Store, http_client};

const LARGEST: usize = 20 * 1024 * 1024;
const WITHIN: Duration = Duration::from_secs(30);
const MOST_JUMPS: usize = 5;

type Fetch = dyn Fn(Url, &App) -> BoxFuture<'static, anyhow::Result<Vec<u8>>>;

/// Brings a file of the web. Without it, the pictures of the web are cards.
#[derive(Clone)]
pub struct WebPictures(pub Rc<Fetch>);

impl Global for WebPictures {}

/// For [`crate::launch`].
pub fn install(cx: &mut App) {
    cx.set_global(WebPictures(Rc::new(|address, cx| {
        let fetched = cx.global::<Store>().spawn(move |db| async move {
            let settings = Settings::load(&db).await?;
            tokio::time::timeout(WITHIN, fetch(address, &settings)).await?
        });
        async move { fetched.await? }.boxed()
    })));
}

/// The address of a picture of the web, if it is one that is asked for.
pub fn address(src: &str) -> Option<Url> {
    let address = Url::parse(src.trim()).ok()?;
    let plain = address.username().is_empty() && address.password().is_none();
    (address.scheme() == "https" && address.has_host() && plain).then_some(address)
}

async fn fetch(mut at: Url, settings: &Settings) -> anyhow::Result<Vec<u8>> {
    for _ in 0..=MOST_JUMPS {
        let http = http_client(settings, std::iter::once(at.as_str()))?;
        let answer = http.get(at.clone()).send().await?;
        if answer.status().is_redirection() {
            let to = answer.headers().get(LOCATION).context("go nowhere")?;
            let to = at.join(to.to_str()?)?;
            at = address(to.as_str()).context("go somewhere that is not asked")?;
            continue;
        }
        let mut chunks = answer.error_for_status()?.bytes_stream();
        let mut bytes = Vec::new();
        while let Some(chunk) = chunks.next().await {
            bytes.extend_from_slice(&chunk?);
            ensure!(bytes.len() <= LARGEST, "the picture is too large");
        }
        return Ok(bytes);
    }
    bail!("too many jumps")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_asks_for_what_is_on_the_web_and_says_nothing_of_the_person() {
        let asked = [
            "https://example.com/a.png",
            "http://example.com/a.png",
            "https://me:secret@example.com/a.png",
            "file:///private.png",
            "attachment://1",
            "a.png",
        ];
        let asked = asked.map(|src| address(src).is_some());
        assert_eq!(asked, [true, false, false, false, false, false]);
    }
}
