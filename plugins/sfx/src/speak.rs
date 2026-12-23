//! Reads text aloud with the desktop's own voices on Linux, whose webview has
//! none: through Speech Dispatcher, or eSpeak NG where it isn't installed.
//! macOS and Windows speak from the webview.

#[cfg(target_os = "linux")]
mod linux {
    use std::path::PathBuf;
    use std::process::Stdio;
    use std::sync::Mutex;

    use tokio::io::AsyncWriteExt;
    use tokio::process::Command;
    use tokio::sync::oneshot;

    static STOP: Mutex<Option<oneshot::Sender<()>>> = Mutex::new(None);

    enum Voice {
        SpeechDispatcher(PathBuf),
        Espeak(PathBuf),
    }

    fn find(program: &str) -> Option<PathBuf> {
        std::env::split_paths(&std::env::var_os("PATH")?)
            .map(|folder| folder.join(program))
            .find(|path| path.is_file())
    }

    fn voice() -> Option<Voice> {
        find("spd-say")
            .map(Voice::SpeechDispatcher)
            .or_else(|| find("espeak-ng").map(Voice::Espeak))
    }

    pub fn can_speak() -> bool {
        voice().is_some()
    }

    pub fn stop() {
        if let Some(stop) = STOP.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = stop.send(());
        }
    }

    pub async fn speak(text: &str, language: &str) -> Result<(), String> {
        stop();
        let voice = voice().ok_or("Install speech-dispatcher to have answers read aloud.")?;
        let (sender, stopped) = oneshot::channel();
        *STOP.lock().unwrap_or_else(|e| e.into_inner()) = Some(sender);

        let mut command = match &voice {
            Voice::SpeechDispatcher(program) => {
                let mut command = Command::new(program);
                command.args(["--wait", "--language", language, "--", text]);
                command.stdin(Stdio::null());
                command
            }
            Voice::Espeak(program) => {
                let mut command = Command::new(program);
                command.args(["-v", language, "--stdin"]);
                command.stdin(Stdio::piped());
                command
            }
        };
        let mut child = command
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|error| error.to_string())?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(text.as_bytes()).await;
        }
        tokio::select! {
            status = child.wait() => match status {
                Ok(status) if status.success() => Ok(()),
                Ok(status) => Err(format!("The voice stopped: {status}")),
                Err(error) => Err(error.to_string()),
            },
            _ = stopped => {
                let _ = child.kill().await;
                // The daemon speaks on after the program that asked is gone.
                if let Voice::SpeechDispatcher(program) = &voice {
                    let _ = Command::new(program).arg("--cancel").status().await;
                }
                Ok(())
            }
        }
    }
}

/// Whether [`speak`] has a voice here.
pub fn can_speak() -> bool {
    #[cfg(target_os = "linux")]
    return linux::can_speak();
    #[cfg(not(target_os = "linux"))]
    false
}

/// Reads `text` aloud in `language` (such as `pt` or `en`), instead of
/// anything being read; returns once it ends or is stopped.
pub async fn speak(text: &str, language: &str) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    return linux::speak(text, language).await;
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (text, language);
        Err("The app window reads aloud here.".into())
    }
}

pub fn stop() {
    #[cfg(target_os = "linux")]
    linux::stop();
}
