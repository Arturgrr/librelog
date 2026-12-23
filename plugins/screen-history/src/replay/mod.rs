//! The replay: the last seconds of the screen, held in memory while it is on
//! and written only when asked. Nothing excluded is ever in it (see
//! [`crate::watch`]).

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod mac;
mod ring;
#[cfg(target_os = "windows")]
mod win;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use anlg_dictation_core::context::ContextExclusions;
use tokio_util::sync::CancellationToken;

use crate::Error;
use crate::watch::{self, Hold};

/// What the replay keeps.
pub const KEEP: Duration = Duration::from_secs(15);
const FPS: u32 = 8;
/// The longest side of the pictures.
const LONGEST: u32 = 1920;
/// How often the window in front is looked at.
const LOOK_EVERY: Duration = Duration::from_millis(400);

/// The screen being kept, by this system's own means.
trait Recorder: Send + Sync {
    /// A look at the window in front, which began `ago`, found it `clear` of
    /// anything excluded, or not.
    fn looked(&self, ago: Duration, clear: bool);
    /// What to leave out of the pictures even behind the window in front,
    /// where this system can.
    fn exclude(&self, _exclusions: &ContextExclusions) {}
    /// Writes what is held beside `out`, whose extension it may change.
    /// Blocks. `Ok(None)` when nothing is held.
    fn save(&self, out: &Path) -> Result<Option<PathBuf>, String>;
    /// Why the capture ended by itself.
    fn ended(&self) -> Option<String>;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ReplayPhase {
    #[default]
    Off,
    /// The desktop may be asking which screen to share.
    Starting,
    On,
    /// Nothing is kept for now; `hold` says why.
    Held,
    /// It ended by itself; `error` says why.
    Failed,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ReplayStatus {
    pub phase: ReplayPhase,
    pub hold: Option<Hold>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ReplaySettings {
    pub enabled: bool,
    pub exclusions: ContextExclusions,
}

#[derive(Default)]
struct State {
    status: ReplayStatus,
    exclusions: ContextExclusions,
    run: Option<(CancellationToken, Option<Arc<dyn Recorder>>)>,
}

pub struct Replay {
    dir: PathBuf,
    state: Mutex<State>,
    changed: Box<dyn Fn() + Send + Sync>,
}

impl Replay {
    pub fn new(dir: PathBuf, changed: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            dir,
            state: Mutex::default(),
            changed: Box::new(changed),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn status(&self) -> ReplayStatus {
        self.state().status.clone()
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Changes the status unless `run` is over.
    fn say(&self, run: &CancellationToken, status: ReplayStatus) {
        let mut state = self.state();
        if run.is_cancelled() || state.status == status {
            return;
        }
        state.status = status;
        drop(state);
        (self.changed)();
    }

    /// Follows the settings: starts, stops, or goes on with new exclusions.
    /// One that failed starts again when it is turned off and on.
    pub fn configure(self: &Arc<Self>, settings: ReplaySettings) {
        let mut state = self.state();
        state.exclusions = settings.exclusions;
        if settings.enabled == state.run.is_some() {
            return;
        }
        if let Some((run, recorder)) = state.run.take() {
            run.cancel();
            state.status = ReplayStatus::default();
            drop(state);
            // The last reference stops the capture, which may block.
            tauri::async_runtime::spawn_blocking(move || drop(recorder));
        } else {
            let run = CancellationToken::new();
            state.run = Some((run.clone(), None));
            state.status = ReplayStatus {
                phase: ReplayPhase::Starting,
                ..Default::default()
            };
            drop(state);
            tauri::async_runtime::spawn(self.clone().keep(run));
        }
        (self.changed)();
    }

    async fn keep(self: Arc<Self>, run: CancellationToken) {
        let (dir, cancel) = (self.dir.clone(), run.clone());
        let started = tauri::async_runtime::spawn_blocking(move || start(&dir, &cancel))
            .await
            .map_err(|error| error.to_string())
            .and_then(|started| started);
        let failed = |error| ReplayStatus {
            phase: ReplayPhase::Failed,
            hold: None,
            error: Some(error),
        };
        let recorder = match started {
            Ok(recorder) => recorder,
            Err(error) => return self.say(&run, failed(error)),
        };
        {
            let mut state = self.state();
            match &mut state.run {
                Some((current, held)) if !run.is_cancelled() && !current.is_cancelled() => {
                    *held = Some(recorder.clone());
                }
                // Turned off while the desktop asked.
                _ => return,
            }
        }
        let mut told = None;
        while !run.is_cancelled() {
            if let Some(error) = recorder.ended() {
                tracing::warn!(error, "the replay ended");
                if let Some((_, held)) = &mut self.state().run {
                    *held = None;
                }
                return self.say(&run, failed(error));
            }
            let began = std::time::Instant::now();
            let exclusions = self.state().exclusions.clone();
            if told.as_ref() != Some(&exclusions) {
                recorder.exclude(&exclusions);
                told = Some(exclusions.clone());
            }
            let seen = match watch::unlocked().await {
                // Where nothing tells, the window in front still has to be
                // known, and a lock screen's isn't.
                Ok(()) | Err(Hold::LockUnknown) => watch::look().await.for_replay(&exclusions),
                Err(hold) => Err(hold),
            };
            // Exclusions that changed meanwhile weren't looked for.
            let same = self.state().exclusions == exclusions;
            recorder.looked(began.elapsed(), seen.is_ok() && same);
            self.say(
                &run,
                match seen {
                    Ok(()) => ReplayStatus {
                        phase: ReplayPhase::On,
                        ..Default::default()
                    },
                    Err(hold) => ReplayStatus {
                        phase: ReplayPhase::Held,
                        hold: Some(hold),
                        error: None,
                    },
                },
            );
            tokio::select! {
                () = run.cancelled() => return,
                () = tokio::time::sleep(LOOK_EVERY) => {}
            }
        }
    }

    /// Writes the last seconds as a movie and returns where.
    pub async fn save(&self) -> Result<PathBuf, Error> {
        let recorder = {
            let state = self.state();
            match &state.run {
                None => return Err(Error::ReplayOff),
                Some((_, None)) => return Err(Error::ReplayNotReady),
                Some((_, Some(recorder))) => recorder.clone(),
            }
        };
        let dir = self.dir.clone();
        tauri::async_runtime::spawn_blocking(move || {
            crate::private_dir(&dir)?;
            let name = chrono::Local::now().format("replay-%Y-%m-%d-%H-%M-%S");
            recorder
                .save(&dir.join(format!("{name}.mp4")))
                .map_err(Error::Replay)?
                .ok_or(Error::NothingHeld)
        })
        .await
        .map_err(|error| Error::Replay(error.to_string()))?
    }

    /// Ends the capture, for an app that is quitting. What is held is gone.
    pub fn stop(&self) {
        let run = self.state().run.take();
        if let Some((run, recorder)) = run {
            run.cancel();
            drop(recorder);
        }
    }
}

#[cfg(target_os = "linux")]
use linux::start;
#[cfg(target_os = "macos")]
use mac::start;
#[cfg(target_os = "windows")]
use win::start;

#[cfg(any(target_os = "linux", target_os = "windows"))]
fn decode(jpeg: &[u8]) -> Result<image::RgbaImage, String> {
    image::load_from_memory_with_format(jpeg, image::ImageFormat::Jpeg)
        .map(|picture| picture.into_rgba8())
        .map_err(|error| error.to_string())
}
