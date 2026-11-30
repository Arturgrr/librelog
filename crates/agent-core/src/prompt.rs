//! One prompt answered by a coding agent's command-line tool, signed in with the person's own
//! subscription: `claude -p` or `codex exec`. The prompt goes in on standard input and the answer
//! comes back as text; the tool runs in an empty temporary folder, with no tools allowed to write,
//! and is stopped at the deadline.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

use crate::ProviderKind;

/// The longest a prompt may run, whatever the caller asks.
const MAX_TIMEOUT_MS: u32 = 60_000;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct PromptRequest {
    pub provider: ProviderKind,
    /// The tool's own model name ("haiku"); `None` for the tool's default.
    pub model: Option<String>,
    pub system: String,
    pub prompt: String,
    pub timeout_ms: u32,
}

/// The tool's answer to `request`, trimmed, or why there is none.
pub async fn run_prompt(request: PromptRequest) -> Result<String, String> {
    run_prompt_with(request, None).await
}

pub(crate) async fn run_prompt_with(
    request: PromptRequest,
    binary: Option<PathBuf>,
) -> Result<String, String> {
    let name = match request.provider {
        ProviderKind::Claude => "claude",
        ProviderKind::Codex => "codex",
        ProviderKind::Opencode => return Err("OpenCode can't answer a prompt here.".into()),
    };
    let search = search_path(std::env::var_os("PATH"), dirs::home_dir().as_deref());
    let binary = binary.or_else(|| find(name, &search)).ok_or_else(|| {
        format!("`{name}` was not found. Install it and sign in, then try again.")
    })?;
    let folder = std::env::temp_dir().join(format!(
        "librelog-prompt-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos())
    ));
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let answer = folder.join("answer.txt");
    let (args, input) = arguments(&request, &answer);
    let mut command = Command::new(&binary);
    command
        .args(args)
        .current_dir(&folder)
        .env("PATH", std::env::join_paths(&search).unwrap_or_default())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let result = run(command, input, request.timeout_ms.min(MAX_TIMEOUT_MS)).await;
    let written = std::fs::read_to_string(&answer).ok();
    let _ = std::fs::remove_dir_all(&folder);
    let stdout = result?;
    let text = written.unwrap_or(stdout);
    let text = text.trim();
    if text.is_empty() {
        return Err(format!("`{name}` gave no answer."));
    }
    Ok(text.to_owned())
}

/// The tool's arguments and what goes in on standard input.
fn arguments(request: &PromptRequest, answer: &Path) -> (Vec<OsString>, String) {
    let model = request
        .model
        .as_deref()
        .map(str::trim)
        .filter(|model| !model.is_empty());
    match request.provider {
        ProviderKind::Codex => {
            let mut args: Vec<OsString> = [
                "exec",
                "--skip-git-repo-check",
                "--sandbox",
                "read-only",
                "--color",
                "never",
                "--output-last-message",
            ]
            .map(OsString::from)
            .into();
            args.push(answer.as_os_str().to_owned());
            if let Some(model) = model {
                args.extend(["--model".into(), model.into()]);
            }
            args.push("-".into());
            (
                args,
                format!(
                    "{}\n\nThe user message follows. Reply to it as the instructions above say.\n<user_message>\n{}\n</user_message>",
                    request.system, request.prompt
                ),
            )
        }
        _ => {
            let mut args: Vec<OsString> = [
                "-p",
                "--output-format",
                "text",
                "--max-turns",
                "1",
                "--system-prompt",
            ]
            .map(OsString::from)
            .into();
            args.push(request.system.clone().into());
            if let Some(model) = model {
                args.extend(["--model".into(), model.into()]);
            }
            (args, request.prompt.clone())
        }
    }
}

async fn run(mut command: Command, input: String, timeout_ms: u32) -> Result<String, String> {
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    let mut stdin = child.stdin.take().ok_or("No standard input")?;
    let feed = async move {
        let _ = stdin.write_all(input.as_bytes()).await;
        drop(stdin);
    };
    let wait = async {
        feed.await;
        child.wait_with_output().await
    };
    let output = tokio::time::timeout(Duration::from_millis(timeout_ms.into()), wait)
        .await
        .map_err(|_| "The command didn't answer in time.".to_owned())?
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let last = stderr.lines().rev().find(|line| !line.trim().is_empty());
        return Err(last.unwrap_or("The command failed.").trim().to_owned());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Where command-line tools are looked for: the app's own `PATH`, then the folders installers
/// use, which an app opened from the Dock or Start menu doesn't have on its `PATH`.
fn search_path(path: Option<OsString>, home: Option<&Path>) -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = path
        .map(|path| std::env::split_paths(&path).collect())
        .unwrap_or_default();
    let mut extra: Vec<PathBuf> = vec!["/opt/homebrew/bin".into(), "/usr/local/bin".into()];
    if let Some(home) = home {
        for folder in [
            ".local/bin",
            ".claude/local",
            ".npm-global/bin",
            ".bun/bin",
            ".volta/bin",
            ".cargo/bin",
            "AppData/Roaming/npm",
        ] {
            extra.push(home.join(folder));
        }
    }
    for folder in extra {
        if !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    folders
}

fn find(name: &str, folders: &[PathBuf]) -> Option<PathBuf> {
    let names: &[String] = &if cfg!(windows) {
        vec![format!("{name}.exe"), format!("{name}.cmd")]
    } else {
        vec![name.to_owned()]
    };
    folders
        .iter()
        .flat_map(|folder| names.iter().map(move |name| folder.join(name)))
        .find(|candidate| candidate.is_file())
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn fake(script: &str) -> (tempfile::TempDir, PathBuf) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("claude");
        std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        (folder, path)
    }

    fn request(provider: ProviderKind) -> PromptRequest {
        PromptRequest {
            provider,
            model: Some("haiku".into()),
            system: "Clean it up.".into(),
            prompt: "um hello there".into(),
            timeout_ms: 5_000,
        }
    }

    #[tokio::test]
    async fn the_prompt_goes_in_on_standard_input_and_the_answer_comes_back_trimmed() {
        let (_folder, binary) = fake(r#"printf '%s|' "$@"; cat; echo"#);
        let answer = run_prompt_with(request(ProviderKind::Claude), Some(binary))
            .await
            .unwrap();
        assert_eq!(
            answer,
            "-p|--output-format|text|--max-turns|1|--system-prompt|Clean it up.|--model|haiku|um hello there"
        );
    }

    #[tokio::test]
    async fn a_failure_or_a_slow_tool_gives_why_and_codex_answers_from_its_last_message() {
        let (_folder, binary) = fake("echo 'Not logged in' >&2; exit 1");
        assert_eq!(
            run_prompt_with(request(ProviderKind::Claude), Some(binary)).await,
            Err("Not logged in".into())
        );
        let (_folder, binary) = fake("sleep 5");
        let slow = PromptRequest {
            timeout_ms: 100,
            ..request(ProviderKind::Claude)
        };
        assert!(run_prompt_with(slow, Some(binary)).await.is_err());
        let (_folder, binary) = fake(
            r#"while [ "$1" != "--output-last-message" ]; do shift; done; cat > /dev/null; echo ' Hello there. ' > "$2"; echo progress"#,
        );
        assert_eq!(
            run_prompt_with(request(ProviderKind::Codex), Some(binary)).await,
            Ok("Hello there.".into())
        );
    }
}
