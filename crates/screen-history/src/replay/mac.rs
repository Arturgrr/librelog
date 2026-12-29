//! The replay on macOS: ScreenCaptureKit and AVFoundation, in
//! `anlg_annotate_macos::replay`. ScreenCaptureKit leaves the excluded apps
//! out of the pictures itself, wherever their windows are.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anlg_annotate_macos::replay::{self, Picture};
use anlg_dictation_core::context::{ContextExclusions, PASSWORD_MANAGERS};
use tokio_util::sync::CancellationToken;

use super::ring::Ring;
use super::{FPS, KEEP, LONGEST, Recorder};

/// How often apps opened since are looked for, to leave them out too.
const EXCLUDE_EVERY: Duration = Duration::from_secs(5);

/// Counts the captures started. There is one capture in the process, so a
/// replay turned off lets go only of its own, never of the next one's.
static STARTED: Mutex<u64> = Mutex::new(0);

struct Shared {
    ring: Mutex<Ring>,
    since: Instant,
    apps: Mutex<Vec<String>>,
    /// The excluded apps are out of the pictures; nothing is kept before.
    ready: AtomicBool,
    ended: Mutex<Option<String>>,
    stop: AtomicBool,
}

struct Kept {
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
    /// Which of [`STARTED`] it is.
    capture: u64,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) fn start(_dir: &Path, _run: &CancellationToken) -> Result<Arc<dyn Recorder>, String> {
    let mut started = lock(&STARTED);
    *started += 1;
    let capture = *started;
    replay::start(FPS, LONGEST).map_err(|error| match error.code.as_str() {
        anlg_annotate_macos::codes::PERMISSION => {
            "Librelog isn't allowed to record the screen.".to_owned()
        }
        _ => error.message,
    })?;
    drop(started);
    let shared = Arc::new(Shared {
        ring: Mutex::new(Ring::new(KEEP)),
        since: Instant::now(),
        apps: Mutex::default(),
        ready: AtomicBool::new(false),
        ended: Mutex::default(),
        stop: AtomicBool::new(false),
    });
    let every = |every: Duration, work: fn(&Shared)| {
        let shared = shared.clone();
        std::thread::spawn(move || {
            while !shared.stop.load(Ordering::SeqCst) {
                work(&shared);
                std::thread::park_timeout(every);
            }
        })
    };
    let threads = vec![
        every(Duration::from_millis(1000 / u64::from(FPS)), |shared| {
            let at = shared.since.elapsed();
            let jpeg = replay::take();
            if !jpeg.is_empty() && shared.ready.load(Ordering::SeqCst) {
                lock(&shared.ring).push(at, &jpeg);
            }
            if let Some(why) = replay::ended() {
                *lock(&shared.ended) = Some(why);
            }
        }),
        every(EXCLUDE_EVERY, |shared| {
            let apps = lock(&shared.apps).clone();
            // Not told yet which.
            if apps.is_empty() {
                return;
            }
            match replay::exclude(&apps) {
                Ok(()) => {
                    // More may have been excluded meanwhile.
                    let now = lock(&shared.apps);
                    shared.ready.store(*now == apps, Ordering::SeqCst);
                }
                Err(error) => {
                    shared.ready.store(false, Ordering::SeqCst);
                    tracing::warn!(%error, "replay exclusions");
                }
            }
        }),
    ];
    Ok(Arc::new(Kept {
        shared,
        threads,
        capture,
    }))
}

impl Recorder for Kept {
    fn looked(&self, ago: Duration, clear: bool) {
        lock(&self.shared.ring).looked(self.shared.since.elapsed().saturating_sub(ago), clear);
    }

    fn exclude(&self, exclusions: &ContextExclusions) {
        {
            let mut apps = lock(&self.shared.apps);
            self.shared.ready.store(false, Ordering::SeqCst);
            *apps = PASSWORD_MANAGERS
                .iter()
                .map(|app| (*app).to_owned())
                .chain(exclusions.apps.iter().map(|app| app.trim().to_owned()))
                .collect();
        }
        for thread in &self.threads {
            thread.thread().unpark();
        }
    }

    fn save(&self, out: &Path) -> Result<Option<PathBuf>, String> {
        let clip = lock(&self.shared.ring).clip(self.shared.since.elapsed());
        let Some((shots, length)) = clip else {
            return Ok(None);
        };
        // The writer reads files: a folder only this person can open, gone
        // as soon as the movie is written.
        let dir = out.with_extension("pictures");
        let written = crate::private_dir(&dir)
            .and_then(|()| {
                shots
                    .iter()
                    .enumerate()
                    .map(|(index, shot)| {
                        let path = dir.join(format!("{index:04}.jpg"));
                        crate::write_private(&path, &shot.jpeg)?;
                        Ok(Picture {
                            path: path.to_string_lossy().into_owned(),
                            at_ms: shot.at.as_millis() as u64,
                        })
                    })
                    .collect::<std::io::Result<Vec<_>>>()
            })
            .map_err(|error| error.to_string())
            .and_then(|pictures| {
                replay::write(&pictures, length.as_millis() as u64, &out.to_string_lossy())
                    .map_err(|error| error.message)
            });
        let _ = std::fs::remove_dir_all(&dir);
        if let Err(error) = written {
            let _ = std::fs::remove_file(out);
            return Err(error);
        }
        Ok(Some(out.to_owned()))
    }

    fn ended(&self) -> Option<String> {
        lock(&self.shared.ended).clone()
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        for thread in self.threads.drain(..) {
            thread.thread().unpark();
            let _ = thread.join();
        }
        if *lock(&STARTED) == self.capture {
            replay::stop();
        }
    }
}
