//! How the app's own downloads reach the internet: through the proxy the
//! system is set up with, straight out, or through a proxy the person names
//! in Settings. Servers on this computer (Ollama, LM Studio, the built-in
//! model server) are always reached directly, since a proxy elsewhere can't
//! see them.

use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ProxyMode {
    /// The proxy in the system's network settings or the usual environment
    /// variables, when there is one.
    #[default]
    System,
    /// Never a proxy.
    Direct,
    /// This proxy URL, such as `http://proxy.example:3128`.
    Custom(String),
}

static MODE: RwLock<ProxyMode> = RwLock::new(ProxyMode::System);
static CLIENT: RwLock<Option<(ProxyMode, reqwest::Client)>> = RwLock::new(None);
/// Set once a request through the system proxy failed to connect and the same
/// request went through directly: later requests go direct too, until the
/// mode changes, instead of waiting on the dead proxy each time.
static SYSTEM_PROXY_BYPASSED: AtomicBool = AtomicBool::new(false);

/// Applies a mode chosen in Settings to every request made after it.
/// A custom URL that isn't one is refused and the mode stays as it was.
pub fn set_proxy_mode(mode: ProxyMode) -> Result<(), crate::Error> {
    if let ProxyMode::Custom(url) = &mode {
        reqwest::Proxy::all(url.as_str()).map_err(|error| {
            crate::Error::OtherError(format!("The proxy address {url} is not valid: {error}"))
        })?;
    }
    let mut current = MODE
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if *current != mode {
        *current = mode;
        SYSTEM_PROXY_BYPASSED.store(false, Ordering::Release);
    }
    Ok(())
}

pub fn proxy_mode() -> ProxyMode {
    MODE.read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

/// Whether the URL names this computer, which no proxy should see.
pub fn is_loopback(url: &reqwest::Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(domain)) => domain.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

/// A client builder that reaches the network the way `mode` says.
pub fn client_builder(mode: &ProxyMode) -> reqwest::ClientBuilder {
    let builder = reqwest::Client::builder();
    match mode {
        ProxyMode::System => builder,
        ProxyMode::Direct => builder.no_proxy(),
        ProxyMode::Custom(url) => match reqwest::Proxy::all(url.as_str()) {
            Ok(proxy) => builder
                .proxy(proxy.no_proxy(reqwest::NoProxy::from_string("localhost,127.0.0.1,::1"))),
            // `set_proxy_mode` refuses such a URL; going direct beats
            // failing every download if one gets here anyway.
            Err(_) => builder.no_proxy(),
        },
    }
}

/// The client downloads use now, built again when the mode changes.
pub(crate) fn client() -> reqwest::Client {
    let mode = effective_mode();
    if let Some((built_for, client)) = CLIENT
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_ref()
        && *built_for == mode
    {
        return client.clone();
    }
    let client = client_builder(&mode).build().unwrap_or_default();
    *CLIENT
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some((mode, client.clone()));
    client
}

fn effective_mode() -> ProxyMode {
    match proxy_mode() {
        ProxyMode::System if SYSTEM_PROXY_BYPASSED.load(Ordering::Acquire) => ProxyMode::Direct,
        mode => mode,
    }
}

/// Sends the request `build` makes with the current client. When the system
/// proxy doesn't answer, the request is tried once more without it, and
/// later ones skip it. With no system proxy the second try is a plain retry.
pub(crate) async fn send(
    url: &reqwest::Url,
    build: impl Fn(&reqwest::Client) -> reqwest::RequestBuilder,
) -> Result<reqwest::Response, reqwest::Error> {
    let mode = effective_mode();
    let client = client();
    let first = build(&client).send().await;
    let Err(error) = first else {
        return first;
    };
    if mode != ProxyMode::System || !error.is_connect() || is_loopback(url) {
        return Err(error);
    }
    let direct = client_builder(&ProxyMode::Direct)
        .build()
        .unwrap_or_default();
    match build(&direct).send().await {
        Ok(response) => {
            tracing::warn!(%error, "system_proxy_unreachable_using_direct");
            SYSTEM_PROXY_BYPASSED.store(true, Ordering::Release);
            Ok(response)
        }
        // Both failed: the first error says more about the network.
        Err(_) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_urls_are_recognised() {
        for url in [
            "http://localhost:11434/v1",
            "http://LOCALHOST:1234",
            "http://127.0.0.1:8080",
            "http://127.1.2.3",
            "http://[::1]:8000",
        ] {
            assert!(is_loopback(&url.parse().unwrap()), "{url}");
        }
        for url in [
            "https://huggingface.co/x",
            "http://localhost.example.com",
            "http://10.0.0.1",
        ] {
            assert!(!is_loopback(&url.parse().unwrap()), "{url}");
        }
    }

    #[test]
    fn an_invalid_custom_proxy_is_refused_and_the_mode_kept() {
        let before = proxy_mode();
        assert!(set_proxy_mode(ProxyMode::Custom("not a url".into())).is_err());
        assert_eq!(proxy_mode(), before);
    }
}
