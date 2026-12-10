use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncWriteExt;
use tokio::process::{Child, Command};

use crate::runner::{HookResult, collect_output, spawn_output_reader};

/// A command line the user typed, run by the system shell.
#[derive(Debug, Clone, Default)]
pub struct ShellCommand {
    pub command: String,
    /// Written to the command's standard input, which is then closed.
    pub stdin: Option<String>,
    pub env: Vec<(String, String)>,
    pub timeout: Duration,
}

fn shell(command: &str) -> Command {
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut shell = Command::new("cmd");
        shell
            .arg("/D")
            .arg("/S")
            .arg("/C")
            .raw_arg(format!("\"{command}\""));
        shell.creation_flags(CREATE_NO_WINDOW);
        shell
    }
    #[cfg(not(windows))]
    {
        let mut shell = Command::new("/bin/sh");
        shell.arg("-c").arg(command);
        // Its own process group, so a timeout also stops what the command started.
        shell.process_group(0);
        shell
    }
}

/// Runs `spec.command`, stopping it and every process it started once
/// `spec.timeout` passes.
pub async fn run_shell_command(spec: &ShellCommand) -> HookResult {
    let failed = |stderr: String| HookResult {
        command: spec.command.clone(),
        success: false,
        exit_code: None,
        stdout: String::new(),
        stderr,
    };
    if spec.command.trim().is_empty() {
        return failed("empty command".to_string());
    }
    let mut command = shell(&spec.command);
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        command.current_dir(home);
    }
    command
        .envs(spec.env.iter().map(|(key, value)| (key, value)))
        .stdin(if spec.stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => return failed(format!("failed to start the command: {error}")),
    };
    let stdout = child.stdout.take().map(spawn_output_reader);
    let stderr = child.stderr.take().map(spawn_output_reader);
    if let (Some(text), Some(mut stdin)) = (spec.stdin.clone(), child.stdin.take()) {
        // A command that never reads its input must not hold up the timeout.
        tokio::spawn(async move {
            let _ = stdin.write_all(text.as_bytes()).await;
            let _ = stdin.shutdown().await;
        });
    }

    match tokio::time::timeout(spec.timeout, child.wait()).await {
        Ok(Ok(status)) => HookResult {
            command: spec.command.clone(),
            success: status.success(),
            exit_code: status.code(),
            stdout: collect_output(stdout).await,
            stderr: collect_output(stderr).await,
        },
        Ok(Err(error)) => {
            stop_tree(&mut child).await;
            failed(format!("failed to wait for the command: {error}"))
        }
        Err(_) => {
            stop_tree(&mut child).await;
            let mut result = failed(format!(
                "timed out after {} seconds; the command and what it started were stopped",
                spec.timeout.as_secs()
            ));
            result.stdout = collect_output(stdout).await;
            result
        }
    }
}

/// Stops `child` and every process it started.
pub(crate) async fn stop_tree(child: &mut Child) {
    if let Some(pid) = child.id() {
        #[cfg(unix)]
        if let Ok(group) = libc::pid_t::try_from(pid) {
            // SAFETY: signals the group `shell` made for the child, which isn't reaped yet, so
            // its id can't have been reused.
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
    let _ = child.wait().await;
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn spec(command: &str, timeout: Duration) -> ShellCommand {
        ShellCommand {
            command: command.to_string(),
            timeout,
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn the_dictation_text_reaches_the_script_on_stdin_with_its_context() {
        let result = run_shell_command(&ShellCommand {
            stdin: Some("hello from dictation".to_string()),
            env: vec![("LIBRELOG_EVENT".to_string(), "after_dictation".to_string())],
            ..spec(
                "printf '%s:' \"$LIBRELOG_EVENT\"; cat",
                Duration::from_secs(5),
            )
        })
        .await;
        assert!(result.success, "{result:?}");
        assert_eq!(result.stdout, "after_dictation:hello from dictation");
    }

    #[tokio::test]
    async fn a_timeout_stops_the_processes_the_command_started() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("survived");
        let command = format!("(sleep 2; touch '{}') & sleep 30", marker.to_string_lossy());
        let started = std::time::Instant::now();
        let result = run_shell_command(&spec(&command, Duration::from_millis(300))).await;
        assert!(!result.success);
        assert!(result.stderr.starts_with("timed out"), "{}", result.stderr);
        assert!(started.elapsed() < Duration::from_secs(5));
        tokio::time::sleep(Duration::from_secs(3)).await;
        assert!(
            !marker.exists(),
            "a child of the command outlived the timeout"
        );
    }
}
