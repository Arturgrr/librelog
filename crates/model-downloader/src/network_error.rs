//! Turns a failed model download into a message that says what most likely
//! stood in the way (no connection, DNS, a proxy, TLS inspection, a firewall)
//! and what to try, instead of the HTTP client's own error text.

use std::error::Error as StdError;
use std::io::ErrorKind;

use anlg_file::ProxyMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NetworkProblem {
    /// No network route at all: offline, or the network is down.
    Offline,
    /// The download server's name could not be looked up.
    Dns,
    /// The secure connection failed, usually because something on the network
    /// inspects TLS with its own certificate.
    Tls,
    /// The proxy refused or could not reach the server.
    Proxy,
    /// The proxy wants a user name and password.
    ProxyAuth,
    Timeout,
    /// Nothing accepted the connection, or it was cut: often a firewall.
    Refused,
    /// The server or something on the way answered 401, 403 or 451.
    Blocked(u16),
    NotFound(u16),
    RateLimited,
    ServerError(u16),
}

pub(crate) fn classify(error: &anlg_file::Error) -> Option<NetworkProblem> {
    match error {
        anlg_file::Error::HttpStatus { status, .. } => classify_status(*status),
        anlg_file::Error::ReqwestError(error) => {
            classify_chain(error).or(error.is_timeout().then_some(NetworkProblem::Timeout))
        }
        _ => None,
    }
}

fn classify_status(status: u16) -> Option<NetworkProblem> {
    Some(match status {
        407 => NetworkProblem::ProxyAuth,
        401 | 403 | 451 => NetworkProblem::Blocked(status),
        404 | 410 => NetworkProblem::NotFound(status),
        429 => NetworkProblem::RateLimited,
        500..=599 => NetworkProblem::ServerError(status),
        _ => return None,
    })
}

/// Looks through the error and everything it wraps: the cause that matters,
/// such as an I/O error or a resolver message, sits several layers down.
pub(crate) fn classify_chain(error: &(dyn StdError + 'static)) -> Option<NetworkProblem> {
    let mut text = String::new();
    let mut kinds = Vec::new();
    let mut current: Option<&(dyn StdError + 'static)> = Some(error);
    while let Some(error) = current {
        text.push_str(&error.to_string().to_ascii_lowercase());
        text.push('\n');
        if let Some(io) = error.downcast_ref::<std::io::Error>() {
            kinds.push(io.kind());
        }
        current = error.source();
    }

    let has = |needles: &[&str]| needles.iter().any(|needle| text.contains(needle));
    let has_kind = |wanted: &[ErrorKind]| kinds.iter().any(|kind| wanted.contains(kind));

    if has(&["proxy authentication required", "407"]) && has(&["proxy", "tunnel"]) {
        return Some(NetworkProblem::ProxyAuth);
    }
    if has(&["tunnel", "proxy"]) {
        return Some(NetworkProblem::Proxy);
    }
    if has(&[
        "certificate",
        "unknownissuer",
        "unknown issuer",
        "tls handshake",
        "handshake failure",
        "self signed",
        "self-signed",
    ]) {
        return Some(NetworkProblem::Tls);
    }
    if has(&[
        "dns error",
        "failed to lookup address",
        "name or service not known",
        "nodename nor servname",
        "no such host",
        "temporary failure in name resolution",
    ]) {
        return Some(NetworkProblem::Dns);
    }
    if has_kind(&[
        ErrorKind::NetworkUnreachable,
        ErrorKind::HostUnreachable,
        ErrorKind::NetworkDown,
    ]) || has(&["network is unreachable", "no route to host"])
    {
        return Some(NetworkProblem::Offline);
    }
    if has_kind(&[ErrorKind::TimedOut]) || has(&["timed out"]) {
        return Some(NetworkProblem::Timeout);
    }
    if has_kind(&[
        ErrorKind::ConnectionRefused,
        ErrorKind::ConnectionReset,
        ErrorKind::ConnectionAborted,
    ]) || has(&["connection refused", "connection reset"])
    {
        return Some(NetworkProblem::Refused);
    }
    None
}

/// What to tell the person: the problem, then what to try. The proxy advice
/// depends on how Settings has the app connect.
pub(crate) fn describe(problem: NetworkProblem, mode: &ProxyMode) -> String {
    let proxy_hint = match mode {
        ProxyMode::System => {
            "If your network needs a proxy, set it in Settings > General > Network, or choose Direct there to skip the system proxy."
        }
        ProxyMode::Direct => {
            "Librelog is set to connect directly; if your network needs a proxy, choose System or Custom in Settings > General > Network."
        }
        ProxyMode::Custom(_) => {
            "Check the proxy address in Settings > General > Network, or choose System or Direct there."
        }
    };
    match problem {
        NetworkProblem::Offline => {
            "No network connection. Connect to the internet and try again.".to_string()
        }
        NetworkProblem::Dns => format!(
            "Could not find the download server (DNS lookup failed). Check that you are online; a VPN or a network that blocks the download site can also cause this. {proxy_hint}"
        ),
        NetworkProblem::Tls => format!(
            "The secure connection to the download server failed. A firewall, VPN or antivirus that inspects encrypted traffic is the usual cause: allow the download site, or try another network. {proxy_hint}"
        ),
        NetworkProblem::Proxy => format!(
            "The proxy could not connect to the download server, or did not answer. {proxy_hint}"
        ),
        NetworkProblem::ProxyAuth => format!(
            "The proxy asks for a user name and password. Add them to the proxy address (http://user:password@host:port). {proxy_hint}"
        ),
        NetworkProblem::Timeout => format!(
            "The download server took too long to answer. Check your connection and try again; the download resumes where it stopped. {proxy_hint}"
        ),
        NetworkProblem::Refused => format!(
            "The connection to the download server was refused or cut off, often by a firewall or VPN. Try again, or on another network. {proxy_hint}"
        ),
        NetworkProblem::Blocked(status) => format!(
            "The download was refused (HTTP {status}). A firewall or proxy may block the download site. {proxy_hint}"
        ),
        NetworkProblem::NotFound(status) => format!(
            "The model file is no longer at its download address (HTTP {status}). Update Librelog to get the current address."
        ),
        NetworkProblem::RateLimited => {
            "The download server is limiting requests (HTTP 429). Wait a few minutes and try again."
                .to_string()
        }
        NetworkProblem::ServerError(status) => {
            format!("The download server had a problem (HTTP {status}). Try again later.")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug)]
    struct Layer {
        message: &'static str,
        source: Option<Box<dyn StdError + Send + Sync + 'static>>,
    }

    impl std::fmt::Display for Layer {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(self.message)
        }
    }

    impl StdError for Layer {
        fn source(&self) -> Option<&(dyn StdError + 'static)> {
            self.source
                .as_deref()
                .map(|source| source as &(dyn StdError + 'static))
        }
    }

    fn wrapped(inner: impl StdError + Send + Sync + 'static) -> Layer {
        Layer {
            message: "error sending request for url (https://huggingface.co/model.gguf)",
            source: Some(Box::new(Layer {
                message: "client error (Connect)",
                source: Some(Box::new(inner)),
            })),
        }
    }

    fn leaf(message: &'static str) -> Layer {
        Layer {
            message,
            source: None,
        }
    }

    #[test]
    fn the_cause_deep_in_the_chain_decides() {
        let cases = [
            (
                wrapped(leaf("dns error: failed to lookup address information")),
                NetworkProblem::Dns,
            ),
            (
                wrapped(leaf("invalid peer certificate: UnknownIssuer")),
                NetworkProblem::Tls,
            ),
            (
                wrapped(leaf(
                    "unsuccessful tunnel (407 Proxy Authentication Required)",
                )),
                NetworkProblem::ProxyAuth,
            ),
            (wrapped(leaf("unsuccessful tunnel")), NetworkProblem::Proxy),
        ];
        for (error, expected) in cases {
            assert_eq!(classify_chain(&error), Some(expected), "{error:?}");
        }
    }

    #[test]
    fn io_error_kinds_are_read_from_the_chain() {
        let cases = [
            (ErrorKind::NetworkUnreachable, NetworkProblem::Offline),
            (ErrorKind::TimedOut, NetworkProblem::Timeout),
            (ErrorKind::ConnectionRefused, NetworkProblem::Refused),
            (ErrorKind::ConnectionReset, NetworkProblem::Refused),
        ];
        for (kind, expected) in cases {
            let error = wrapped(std::io::Error::new(kind, "os error"));
            assert_eq!(classify_chain(&error), Some(expected), "{kind:?}");
        }
        assert_eq!(classify_chain(&wrapped(leaf("something else"))), None);
    }

    #[test]
    fn statuses_say_who_refused() {
        let status = |status| {
            classify(&anlg_file::Error::HttpStatus {
                status,
                url: "https://huggingface.co/x".into(),
            })
        };
        assert_eq!(status(407), Some(NetworkProblem::ProxyAuth));
        assert_eq!(status(403), Some(NetworkProblem::Blocked(403)));
        assert_eq!(status(404), Some(NetworkProblem::NotFound(404)));
        assert_eq!(status(429), Some(NetworkProblem::RateLimited));
        assert_eq!(status(503), Some(NetworkProblem::ServerError(503)));
        assert_eq!(status(418), None);
    }

    #[test]
    fn the_proxy_advice_follows_the_setting() {
        let direct = describe(NetworkProblem::Blocked(403), &ProxyMode::Direct);
        assert!(direct.contains("HTTP 403") && direct.contains("connect directly"));
        let custom = describe(
            NetworkProblem::Proxy,
            &ProxyMode::Custom("http://p:1".into()),
        );
        assert!(custom.contains("Check the proxy address"));
    }

    #[tokio::test]
    async fn a_closed_port_reads_as_a_refused_connection() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let error = anlg_file::download_file_with_callback(
            format!("http://127.0.0.1:{port}/model.gguf"),
            tempfile::tempdir().unwrap().path().join("model.gguf"),
            |_| {},
        )
        .await
        .unwrap_err();
        assert_eq!(classify(&error), Some(NetworkProblem::Refused));
    }
}
