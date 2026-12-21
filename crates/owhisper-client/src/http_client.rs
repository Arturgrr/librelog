use reqwest_middleware::{ClientBuilder, ClientWithMiddleware};
use reqwest_tracing::TracingMiddleware;

pub fn create_client() -> ClientWithMiddleware {
    ClientBuilder::new(reqwest::Client::new())
        .with(TracingMiddleware::default())
        .build()
}

/// Like [`create_client`], but a server on this computer is reached
/// directly: a system proxy (Windows sends even localhost to it) can't see it.
pub fn create_client_for(api_base: &str) -> ClientWithMiddleware {
    ClientBuilder::new(plain_client_for(api_base))
        .with(TracingMiddleware::default())
        .build()
}

pub fn plain_client_for(api_base: &str) -> reqwest::Client {
    if is_local_api_base(api_base) {
        reqwest::Client::builder()
            .no_proxy()
            .build()
            .unwrap_or_default()
    } else {
        reqwest::Client::new()
    }
}

fn is_local_api_base(api_base: &str) -> bool {
    url::Url::parse(api_base)
        .ok()
        .and_then(|url| url.host_str().map(str::to_string))
        .is_some_and(|host| {
            crate::adapter::is_local_host(host.trim_start_matches('[').trim_end_matches(']'))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_servers_on_this_computer_skip_the_proxy() {
        for base in [
            "http://localhost:8080/v1",
            "http://127.0.0.1:8000/v1",
            "http://[::1]:9000",
        ] {
            assert!(is_local_api_base(base), "{base}");
        }
        for base in [
            "https://api.openai.com/v1",
            "http://192.168.1.5:8080",
            "not a url",
        ] {
            assert!(!is_local_api_base(base), "{base}");
        }
    }
}
