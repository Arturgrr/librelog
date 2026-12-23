//! A PipeWire source that `pw-cat`, which ships with PipeWire, plays the
//! filtered microphone into. Nothing is installed: the source goes when
//! Librelog closes `pw-cat`'s input, also if Librelog crashes.

use std::io::{ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use crate::{Filter, Shared};

/// The low priorities keep the session manager from making it the default
/// input, which Librelog itself would then record.
const PROPERTIES: &str = "{ media.class = Audio/Source node.name = librelog_microphone \
    node.description = \"Librelog Microphone\" application.name = Librelog \
    priority.session = 1 priority.driver = 1 }";
/// 11 ms.
const BLOCK: usize = 512;
const BLOCK_TIME: Duration = Duration::from_millis(11);
/// The smallest pipe Linux has, 21 ms of audio, so little waits in it.
const PIPE_BYTES: libc::c_int = 4096;
const TICK: Duration = Duration::from_millis(250);
/// Blocks taken in one tick when an app is reading; a full pipe takes none.
const READING: usize = 12;
const RETRY: Duration = Duration::from_secs(2);

/// Newer versions of `pw-cat` write a sound file unless told not to; older
/// ones don't know the flag.
fn takes_raw() -> bool {
    Command::new("pw-cat")
        .env("LC_ALL", "C")
        .arg("--help")
        .stdin(Stdio::null())
        .output()
        .is_ok_and(|help| {
            [help.stdout, help.stderr]
                .iter()
                .any(|text| String::from_utf8_lossy(text).contains("--raw"))
        })
}

fn spawn() -> std::io::Result<Child> {
    let mut command = Command::new("pw-cat");
    if takes_raw() {
        command.arg("--raw");
    }
    command
        .args(["--playback", "--format", "f32", "--rate", "48000"])
        .args(["--channels", "1", "--latency", "10ms"])
        .args(["--properties", PROPERTIES, "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
}

/// Plays until `pw-cat` goes. A write waits while no app reads the source.
fn feed(shared: &Shared, mut input: ChildStdin, taken: &AtomicUsize) {
    let mut filter = Filter::new(0);
    let mut block = [0.0_f32; BLOCK];
    let mut bytes = [[0_u8; 4]; BLOCK];
    loop {
        let deadline = Instant::now() + BLOCK_TIME;
        while shared.ring.waiting() < BLOCK && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        shared.render(&mut filter, &mut block);
        for (out, sample) in bytes.iter_mut().zip(block) {
            *out = sample.to_le_bytes();
        }
        if input.write_all(bytes.as_flattened()).is_err() {
            return;
        }
        taken.fetch_add(1, Ordering::Relaxed);
    }
}

fn wait_while_enabled(shared: &Shared, time: Duration) {
    let deadline = Instant::now() + time;
    while shared.enabled() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
}

pub(crate) fn supervise(shared: &Arc<Shared>) {
    while shared.enabled() {
        match serve(shared) {
            Ok(()) => return,
            Err(problem) => {
                tracing::warn!(%problem, "virtual_microphone_stopped");
                shared.set_problem(Some(problem));
                wait_while_enabled(shared, RETRY);
            }
        }
    }
}

/// Runs one source until the feature is turned off, or says why it ended.
fn serve(shared: &Arc<Shared>) -> Result<(), String> {
    let mut child = spawn().map_err(|error| match error.kind() {
        ErrorKind::NotFound => "pw-cat was not found. It comes with PipeWire.".to_owned(),
        _ => error.to_string(),
    })?;
    let (Some(input), Some(mut stderr)) = (child.stdin.take(), child.stderr.take()) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("pw-cat gave no input".into());
    };
    // SAFETY: `input` is this process's open end of the pipe.
    unsafe { libc::fcntl(input.as_raw_fd(), libc::F_SETPIPE_SZ, PIPE_BYTES) };
    let said = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = stderr.read_to_string(&mut text);
        text
    });
    let taken = Arc::new(AtomicUsize::new(0));
    let feeder = std::thread::spawn({
        let (shared, taken) = (shared.clone(), taken.clone());
        move || feed(&shared, input, &taken)
    });
    let mut before = 0;
    let mut ticks = 0;
    let ended = loop {
        std::thread::sleep(TICK);
        if let Ok(Some(status)) = child.try_wait() {
            break Some(status);
        }
        if !shared.enabled() {
            break None;
        }
        ticks += 1;
        if ticks == 4 {
            shared.set_problem(None);
        }
        let now = taken.load(Ordering::Relaxed);
        shared
            .wanted
            .store(now - before >= READING, Ordering::Release);
        before = now;
    };
    shared.wanted.store(false, Ordering::Release);
    if ended.is_none() {
        let _ = child.kill();
    }
    let _ = child.wait();
    let _ = feeder.join();
    let said = said.join().unwrap_or_default();
    match ended {
        None => Ok(()),
        Some(status) => Err(said
            .lines()
            .map(str::trim)
            .rfind(|line| !line.is_empty())
            .map(|line| line.chars().take(140).collect())
            .unwrap_or_else(|| format!("pw-cat ended ({status})"))),
    }
}
