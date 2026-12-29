//! Reads text aloud with the voices of the system, on this computer: through
//! Speech Dispatcher on Linux, or eSpeak NG where it isn't installed, and `say`
//! on macOS. Nothing is sent anywhere.

#[cfg(any(target_os = "macos", test))]
mod voices;

use std::{
    path::PathBuf,
    process::Stdio,
    sync::{Mutex, PoisonError},
};

use tokio::{io::AsyncWriteExt, process::Command, sync::oneshot};

static STOP: Mutex<Option<oneshot::Sender<()>>> = Mutex::new(None);

enum Voice {
    SpeechDispatcher(PathBuf),
    Espeak(PathBuf),
    Say(PathBuf),
}

fn find(program: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|folder| folder.join(program))
        .find(|path| path.is_file())
}

fn voice() -> Option<Voice> {
    if cfg!(target_os = "macos") {
        let say = PathBuf::from("/usr/bin/say");
        return say.is_file().then_some(Voice::Say(say));
    }
    if !cfg!(target_os = "linux") {
        return None;
    }
    find("spd-say")
        .map(Voice::SpeechDispatcher)
        .or_else(|| find("espeak-ng").map(Voice::Espeak))
}

/// Whether [`speak`] has a voice here.
pub fn can_speak() -> bool {
    voice().is_some()
}

/// Stops what is being read.
pub fn stop() {
    let reading = STOP.lock().unwrap_or_else(PoisonError::into_inner).take();
    if let Some(stop) = reading {
        let _ = stop.send(());
    }
}

/// Reads `text` aloud in `language` (such as `pt` or `en`), instead of
/// anything being read; returns once it ends or is stopped.
pub async fn speak(text: &str, language: &str) -> Result<(), String> {
    stop();
    let voice = voice().ok_or("Install speech-dispatcher to have answers read aloud.")?;
    let (sender, mut stopped) = oneshot::channel();
    *STOP.lock().unwrap_or_else(PoisonError::into_inner) = Some(sender);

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
        Voice::Say(program) => {
            let mut command = Command::new(program);
            #[cfg(target_os = "macos")]
            if let Some(name) = voices::for_language(program, language).await {
                command.args(["-v", &name]);
            }
            command.args(["-f", "-"]);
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
        _ = &mut stopped => {
            let _ = child.kill().await;
            // The daemon speaks on after the program that asked is gone.
            if let Voice::SpeechDispatcher(program) = &voice {
                let _ = Command::new(program).arg("--cancel").status().await;
            }
            Ok(())
        }
    }
}
