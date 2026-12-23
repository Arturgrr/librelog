//! One prompt answered by a coding agent's command-line tool, signed in with the person's own
//! subscription: `claude -p`, `codex exec` or `agy` (Google Antigravity). The instructions and the prompt go in on standard
//! input, never on the command line, where other programs could read them; the answer comes back
//! as text. The tool runs in a private, empty temporary folder, with no tools allowed to write,
//! and it and everything it started are stopped at the deadline or when the caller cancels.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, Command};
use tokio::sync::oneshot;

/// The longest a prompt may run, whatever the caller asks: a long meeting's summary by a model
/// that thinks first takes minutes.
const MAX_TIMEOUT_MS: u32 = 10 * 60_000;

const CANCELLED: &str = "The prompt was cancelled.";

/// Replaces the tool's own agent instructions; the real ones arrive on standard input.
const CLAUDE_SYSTEM_PROMPT: &str = "Follow the instructions at the start of the input, then reply to the user message after them exactly as those instructions say.";

/// Turns every tool of `agy` off for one session, over whatever the person's own settings allow:
/// it only answers with text, and never reads files, runs commands or opens addresses.
const ANTIGRAVITY_SETTINGS: &str = r#"{"toolPermission":"strict","permissions":{"allow":[],"ask":[],"deny":["read_file(*)","write_file(*)","read_url(*)","execute_url(*)","download_url(*)","command(*)","mcp(*)"]}}"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum PromptTool {
    Codex,
    Claude,
    Antigravity,
}

impl PromptTool {
    fn binary(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Claude => "claude",
            Self::Antigravity => "agy",
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct PromptRequest {
    pub provider: PromptTool,
    /// The tool's own model name ("haiku"); `None` for the tool's default.
    pub model: Option<String>,
    pub system: String,
    pub prompt: String,
    pub timeout_ms: u32,
    /// Names the prompt for `cancel_prompt`.
    #[serde(default)]
    pub request_id: Option<String>,
}

type Running = HashMap<String, Option<oneshot::Sender<()>>>;

/// The prompts running under a request id. `None` marks an id cancelled before its prompt
/// started, since the cancel can arrive first.
fn running() -> MutexGuard<'static, Running> {
    static RUNNING: OnceLock<Mutex<Running>> = OnceLock::new();
    RUNNING
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

/// Stops the prompt started with `request_id`, and the processes its tool started.
pub fn cancel_prompt(request_id: &str) {
    let mut running = running();
    if let Some(Some(stop)) = running.remove(request_id) {
        let _ = stop.send(());
    } else {
        running.insert(request_id.to_owned(), None);
    }
}

struct Registration(Option<String>);

impl Drop for Registration {
    fn drop(&mut self) {
        if let Some(id) = self.0.take() {
            running().remove(&id);
        }
    }
}

/// The tool's answer to `request`, trimmed, or why there is none.
pub async fn run_prompt(request: PromptRequest) -> Result<String, String> {
    run_prompt_with(request, None).await
}

pub(crate) async fn run_prompt_with(
    request: PromptRequest,
    binary: Option<PathBuf>,
) -> Result<String, String> {
    let (stop, stopped) = oneshot::channel();
    let mut keep = None;
    let _registration = match &request.request_id {
        Some(id) => {
            let mut running = running();
            if let Some(None) = running.get(id) {
                running.remove(id);
                return Err(CANCELLED.into());
            }
            running.insert(id.clone(), Some(stop));
            Registration(Some(id.clone()))
        }
        None => {
            keep = Some(stop);
            Registration(None)
        }
    };
    let name = request.provider.binary();
    let search = search_path(std::env::var_os("PATH"), dirs::home_dir().as_deref());
    let binary = binary.or_else(|| find(name, &search)).ok_or_else(|| {
        format!("`{name}` was not found. Install it and sign in, then try again.")
    })?;
    let folder = tempfile::Builder::new()
        .prefix("librelog-prompt-")
        .tempdir()
        .map_err(|error| error.to_string())?;
    let answer = folder.path().join("answer.txt");
    let (args, input) = arguments(&request, &answer);
    let mut command = Command::new(&binary);
    command
        .args(args)
        .current_dir(folder.path())
        .env("PATH", std::env::join_paths(&search).unwrap_or_default())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let cancelled = async move {
        if stopped.await.is_err() {
            std::future::pending::<()>().await;
        }
    };
    let stdout = run(
        command,
        input,
        request.timeout_ms.min(MAX_TIMEOUT_MS),
        cancelled,
    )
    .await;
    drop(keep);
    let stdout = stdout?;
    let text = match request.provider {
        PromptTool::Codex => std::fs::read_to_string(&answer).unwrap_or(stdout),
        PromptTool::Claude => stdout,
        PromptTool::Antigravity => crate::antigravity::answer(&stdout)?,
    };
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
    let input = format!(
        "{}\n\nThe user message follows. Reply to it as the instructions above say.\n<user_message>\n{}\n</user_message>",
        request.system, request.prompt
    );
    if request.provider == PromptTool::Antigravity {
        let mut args: Vec<OsString> = [
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--sandbox",
            "--disable-slash-commands",
            "--settings",
            ANTIGRAVITY_SETTINGS,
        ]
        .map(OsString::from)
        .into();
        if let Some(model) = model {
            args.extend(["--model".into(), model.into()]);
        }
        return (args, crate::antigravity::user_event(&input));
    }
    let codex = request.provider == PromptTool::Codex;
    let mut args: Vec<OsString> = if codex {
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
        args
    } else {
        [
            "-p",
            "--output-format",
            "text",
            "--max-turns",
            "1",
            "--system-prompt",
            CLAUDE_SYSTEM_PROMPT,
        ]
        .map(OsString::from)
        .into()
    };
    if let Some(model) = model {
        args.extend(["--model".into(), model.into()]);
    }
    if codex {
        args.push("-".into());
    }
    (args, input)
}

pub(crate) async fn run(
    mut command: Command,
    input: String,
    timeout_ms: u32,
    cancelled: impl Future<Output = ()>,
) -> Result<String, String> {
    // Its own process group, so a stop also reaches what a wrapper such as npm's started.
    #[cfg(unix)]
    command.process_group(0);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    let mut stdin = child.stdin.take().ok_or("No standard input")?;
    let mut stdout = child.stdout.take().ok_or("No standard output")?;
    let mut stderr = child.stderr.take().ok_or("No standard error")?;
    let finished = async {
        let feed = async move {
            let _ = stdin.write_all(input.as_bytes()).await;
            drop(stdin);
        };
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let ((), status, _, _) = tokio::join!(
            feed,
            child.wait(),
            stdout.read_to_end(&mut out),
            stderr.read_to_end(&mut err)
        );
        status.map(|status| (status, out, err))
    };
    let outcome = tokio::select! {
        result = tokio::time::timeout(Duration::from_millis(timeout_ms.into()), finished) => {
            result.map_err(|_| "The command didn't answer in time.".to_owned())
        }
        () = cancelled => Err(CANCELLED.to_owned()),
    };
    let (status, stdout, stderr) = match outcome {
        Ok(Ok(output)) => output,
        Ok(Err(error)) => {
            stop_tree(&mut child).await;
            return Err(error.to_string());
        }
        Err(why) => {
            stop_tree(&mut child).await;
            return Err(why);
        }
    };
    if !status.success() {
        let stderr = String::from_utf8_lossy(&stderr);
        let last = stderr.lines().rev().find(|line| !line.trim().is_empty());
        return Err(last.unwrap_or("The command failed.").trim().to_owned());
    }
    Ok(String::from_utf8_lossy(&stdout).into_owned())
}

/// Stops `child` and every process it started.
async fn stop_tree(child: &mut Child) {
    if let Some(pid) = child.id() {
        #[cfg(unix)]
        if let Ok(group) = libc::pid_t::try_from(pid) {
            // SAFETY: signals the group `run` made for the child, which isn't reaped yet, so its
            // id can't have been reused.
            unsafe { libc::kill(-group, libc::SIGKILL) };
        }
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            let _ = Command::new("taskkill")
                .args(["/T", "/F", "/PID", &pid.to_string()])
                .creation_flags(CREATE_NO_WINDOW)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .await;
        }
    }
    let _ = child.kill().await;
}

/// Where command-line tools are looked for: the app's own `PATH`, then the folders installers
/// use, which an app opened from the Dock or Start menu doesn't have on its `PATH`.
pub fn search_path(path: Option<OsString>, home: Option<&Path>) -> Vec<PathBuf> {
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
            ".opencode/bin",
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

pub fn find(name: &str, folders: &[PathBuf]) -> Option<PathBuf> {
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

    fn request(provider: PromptTool) -> PromptRequest {
        PromptRequest {
            provider,
            model: Some("haiku".into()),
            system: "Clean it up.".into(),
            prompt: "um hello there".into(),
            timeout_ms: 5_000,
            request_id: None,
        }
    }

    #[tokio::test]
    async fn the_prompt_goes_in_on_standard_input_and_the_answer_comes_back_trimmed() {
        let (_folder, binary) = fake(r#"printf '%s|' "$@"; cat; echo"#);
        let answer = run_prompt_with(request(PromptTool::Claude), Some(binary))
            .await
            .unwrap();
        // The instructions, which can hold copied or on-screen text, stay off the command line.
        assert_eq!(
            answer,
            format!(
                "-p|--output-format|text|--max-turns|1|--system-prompt|{CLAUDE_SYSTEM_PROMPT}|--model|haiku|Clean it up.\n\nThe user message follows. Reply to it as the instructions above say.\n<user_message>\num hello there\n</user_message>"
            )
        );
    }

    #[tokio::test]
    async fn cancelling_stops_the_tool_and_what_it_started() {
        let pids = tempfile::tempdir().unwrap();
        let pid = pids.path().join("pid");
        let (_folder, binary) = fake(&format!("sleep 30 & echo $! > '{}'; wait", pid.display()));
        let slow = PromptRequest {
            timeout_ms: 30_000,
            request_id: Some("slow".into()),
            ..request(PromptTool::Claude)
        };
        let answer = tokio::spawn(run_prompt_with(slow, Some(binary)));
        let started = std::time::Instant::now();
        let grandchild = loop {
            if let Some(read) = std::fs::read_to_string(&pid)
                .ok()
                .filter(|read| read.ends_with('\n'))
            {
                break read.trim().to_owned();
            }
            assert!(started.elapsed() < Duration::from_secs(10));
            tokio::time::sleep(Duration::from_millis(20)).await;
        };
        cancel_prompt("slow");
        assert_eq!(answer.await.unwrap(), Err(CANCELLED.into()));
        let state = std::process::Command::new("ps")
            .args(["-o", "stat=", "-p", &grandchild])
            .output()
            .unwrap();
        let state = String::from_utf8_lossy(&state.stdout);
        assert!(
            state.trim().is_empty() || state.trim().starts_with('Z'),
            "the tool's own child is still running: {state}"
        );
    }

    #[tokio::test]
    async fn a_failure_or_a_slow_tool_gives_why_and_codex_answers_from_its_last_message() {
        let (_folder, binary) = fake("echo 'Not logged in' >&2; exit 1");
        assert_eq!(
            run_prompt_with(request(PromptTool::Claude), Some(binary)).await,
            Err("Not logged in".into())
        );
        let (_folder, binary) = fake("sleep 5");
        let slow = PromptRequest {
            timeout_ms: 100,
            ..request(PromptTool::Claude)
        };
        assert!(run_prompt_with(slow, Some(binary)).await.is_err());
        let (_folder, binary) = fake(
            r#"while [ "$1" != "--output-last-message" ]; do shift; done; cat > /dev/null; echo ' Hello there. ' > "$2"; echo progress"#,
        );
        assert_eq!(
            run_prompt_with(request(PromptTool::Codex), Some(binary)).await,
            Ok("Hello there.".into())
        );
    }

    #[tokio::test]
    async fn antigravity_reads_the_prompt_as_an_event_and_answers_with_every_tool_off() {
        let (folder, binary) = fake(
            r#"d=$(dirname "$0"); printf '%s\n' "$@" > "$d/args"; cat > "$d/input"
echo '{"event":"init","conversation_id":"c"}'
echo '{"event":"step_update","type":"agent_response","state":"ACTIVE","text_delta":"Hel"}'
echo '{"event":"result","status":"SUCCESS","response":" Hello there. "}'"#,
        );
        assert_eq!(
            run_prompt_with(request(PromptTool::Antigravity), Some(binary)).await,
            Ok("Hello there.".into())
        );
        let args = std::fs::read_to_string(folder.path().join("args")).unwrap();
        assert!(
            args.contains(r#""command(*)""#) && !args.contains("um hello"),
            "{args}"
        );
        let input = std::fs::read_to_string(folder.path().join("input")).unwrap();
        let event: serde_json::Value = serde_json::from_str(input.trim_end()).unwrap();
        assert_eq!(event["event"], "user");
        assert!(
            event["message"]["content"]
                .as_str()
                .unwrap()
                .contains("um hello there")
        );

        let (_folder, binary) = fake(
            r#"cat > /dev/null; echo '{"event":"result","status":"ERROR","response":"","error":"quota"}'"#,
        );
        assert_eq!(
            run_prompt_with(request(PromptTool::Antigravity), Some(binary)).await,
            Err("quota".into())
        );
    }
}
