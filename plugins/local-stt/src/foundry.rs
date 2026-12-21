//! Microsoft Foundry Local runs models on Windows behind an OpenAI-compatible
//! server on a port it picks itself, so the endpoint is read from its CLI.

use std::time::Duration;

const STATUS_TIMEOUT: Duration = Duration::from_secs(8);

/// The OpenAI-compatible base URL (`…/v1`) of a running Foundry Local
/// service, or None when it isn't installed or running.
pub async fn endpoint() -> Option<String> {
    if !cfg!(target_os = "windows") {
        return None;
    }
    let mut command = tokio::process::Command::new("foundry");
    command.args(["service", "status"]).kill_on_drop(true);
    #[cfg(windows)]
    {
        // No console window flashing up for a background check.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let output = tokio::time::timeout(STATUS_TIMEOUT, command.output())
        .await
        .ok()?
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    parse_status(&text)
}

/// Reads the service URL from `foundry service status`, which prints a line
/// such as "🟢 Model management service is running on http://127.0.0.1:5273/openai/status".
/// Only a loopback address is accepted: this is a service on this computer.
fn parse_status(text: &str) -> Option<String> {
    text.split_whitespace()
        .filter_map(|word| url::Url::parse(word.trim_end_matches(['.', ','])).ok())
        .find(|url| {
            url.scheme() == "http"
                && matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"))
        })
        .map(|url| {
            let port = url
                .port()
                .map(|port| format!(":{port}"))
                .unwrap_or_default();
            format!("http://{}{port}/v1", url.host_str().unwrap_or("127.0.0.1"))
        })
}

#[cfg(test)]
mod tests {
    use super::parse_status;

    #[test]
    fn reads_the_loopback_endpoint_from_the_status_line() {
        assert_eq!(
            parse_status(
                "🟢 Model management service is running on http://127.0.0.1:5273/openai/status\n"
            ),
            Some("http://127.0.0.1:5273/v1".into())
        );
        assert_eq!(
            parse_status("Service is running on http://localhost:61234."),
            Some("http://localhost:61234/v1".into())
        );
    }

    #[test]
    fn ignores_a_stopped_service_and_remote_addresses() {
        assert_eq!(
            parse_status("🔴 Model management service is not running!"),
            None
        );
        assert_eq!(
            parse_status("running on http://192.168.1.20:5273/openai/status"),
            None
        );
    }
}
