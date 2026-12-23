//! Google's Antigravity command-line tool, `agy`, as a way to use a Google AI plan. Librelog runs
//! the tool and reads what it prints; the sign-in stays inside it and is never read here. See
//! <https://antigravity.google/docs/cli/headless.md>.

use std::process::Stdio;

use serde::{Deserialize, Serialize};
use tokio::process::Command;

use crate::prompt::{find, run, search_path};

const TIMEOUT_MS: u32 = 20_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum AntigravityStatus {
    NotInstalled,
    SignedOut,
    Ready,
}

/// Whether `agy` is installed and, by its own account, signed in.
pub async fn antigravity_status() -> AntigravityStatus {
    let Some(command) = command(&["login", "--status"]) else {
        return AntigravityStatus::NotInstalled;
    };
    match run(command, String::new(), TIMEOUT_MS, std::future::pending()).await {
        Ok(_) => AntigravityStatus::Ready,
        Err(_) => AntigravityStatus::SignedOut,
    }
}

/// The models `agy models` offers this account, as `--model` takes them.
pub async fn antigravity_models() -> Result<Vec<String>, String> {
    let command = command(&["models"]).ok_or("`agy` was not found.")?;
    let listed = run(command, String::new(), TIMEOUT_MS, std::future::pending()).await?;
    Ok(model_ids(&listed))
}

fn command(args: &[&str]) -> Option<Command> {
    let search = search_path(std::env::var_os("PATH"), dirs::home_dir().as_deref());
    let mut command = Command::new(find("agy", &search)?);
    command
        .args(args)
        .current_dir(std::env::temp_dir())
        .env("PATH", std::env::join_paths(&search).unwrap_or_default())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    Some(command)
}

/// The words of the list shaped like a model id (`gemini-3.1-pro-high`): Google documents the
/// ids, not the list's layout, so titles, marks and notes around them are passed over.
fn model_ids(listed: &str) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for word in listed.split_whitespace() {
        let word = word.trim_matches(|c: char| !c.is_ascii_alphanumeric());
        let id = word.starts_with(|c: char| c.is_ascii_lowercase())
            && word.contains('-')
            && word.contains(|c: char| c.is_ascii_digit())
            && word
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "-.".contains(c));
        if id && !ids.iter().any(|known| known == word) {
            ids.push(word.to_owned());
        }
    }
    ids
}

/// The one line `--input-format stream-json` reads for a prompt.
pub(crate) fn user_event(text: &str) -> String {
    let event = serde_json::json!({ "event": "user", "message": { "content": text } });
    format!("{event}\n")
}

#[derive(Deserialize)]
struct Event {
    event: String,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    response: Option<String>,
    #[serde(default)]
    error: Option<serde_json::Value>,
}

/// The reply in the `result` event that ends a turn of `--output-format stream-json`.
pub(crate) fn answer(stdout: &str) -> Result<String, String> {
    let result = stdout
        .lines()
        .filter_map(|line| serde_json::from_str::<Event>(line).ok())
        .rfind(|event| event.event == "result")
        .ok_or("`agy` gave no answer.")?;
    if result.status.as_deref() == Some("SUCCESS") {
        return Ok(result.response.unwrap_or_default());
    }
    Err(match result.error {
        Some(serde_json::Value::String(error)) => error,
        Some(error) if !error.is_null() => error.to_string(),
        _ => "`agy` could not answer.".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_ids_are_found_whatever_surrounds_them() {
        let listed = "Available models:\n* gemini-3.1-pro-high  Gemini 3.1 Pro (High)\n  gemini-3.1-pro-low\n- claude-sonnet-4-6 (default)\ngemini-3.1-pro-low\nUpdated 2026-12-01\n";
        assert_eq!(
            model_ids(listed),
            [
                "gemini-3.1-pro-high",
                "gemini-3.1-pro-low",
                "claude-sonnet-4-6"
            ]
        );
    }
}
