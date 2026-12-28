//! Annotate without its app: record the screen while drawing over it in red
//! and talking, then turn it into a bundle a coding agent reads
//! (`anlg_annotate_core`). This crate owns the recording session and the
//! narration; the app drives it and transcribes the narration in between
//! [`Annotate::stop`] and [`Annotate::finalize`]. The native layer is
//! `anlg_annotate_macos` on macOS, which draws the ink and the capsule itself,
//! and `overlay` on Linux and Windows, where the app draws them.

mod audio;
#[cfg(target_os = "macos")]
mod awake;
mod bundle;
#[cfg(target_os = "linux")]
pub mod capture;
mod error;
mod events;
mod native;
#[cfg(any(target_os = "linux", target_os = "windows"))]
pub mod overlay;
mod session;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anlg_annotate_core::retention::Preset;
pub use anlg_annotate_macos::AnnotateError;
pub use audio::Microphone;
pub use bundle::{Finalized, Listed, TranscriptInput, WordInput};
pub use error::*;
pub use events::*;
use serde::{Deserialize, Serialize};
pub use session::{
    CapsuleLabels, ImportedClick, Phase, StartOptions, Started, Status, Target, VideoImport,
};

use session::{Session, blocking};

const RETENTION_EVERY: Duration = Duration::from_secs(60 * 60);
/// How long quitting waits for a recording to be discarded.
const SHUTDOWN_WITHIN: Duration = Duration::from_secs(5);

/// What the app does for its annotations.
pub trait Host: Send + Sync + 'static {
    /// What the recording did by itself or through its capsule.
    fn emit(&self, event: AnnotateEvent);

    /// Takes Escape from other apps while ink is on, and gives it back. Calls
    /// arrive in order, under the session's lock: hand each one over and
    /// return, without calling [`Annotate`] back.
    fn hold_escape(&self, on: bool);

    /// Holds the pen shortcut, as [`Host::hold_escape`] does Escape, from the
    /// moment something records until it stops or is discarded.
    fn hold_pen(&self, recording: bool);

    /// Asked once, as [`Annotate::new`] runs.
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    fn windows(&self) -> Arc<dyn overlay::Windows>;

    /// What records the screen, asked once, as [`Annotate::new`] runs.
    /// `token_file` is where it keeps the desktop's leave to record the chosen
    /// screen again.
    #[cfg(target_os = "linux")]
    fn recorder(&self, token_file: &Path) -> std::io::Result<Recorder>;
}

/// Capture's Linux recorder, and what reads its movies back.
#[cfg(target_os = "linux")]
pub struct Recorder {
    pub screen: Arc<dyn overlay::Screen>,
    pub decoder: Arc<dyn overlay::Decoder>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Retention {
    Week,
    Month,
    Forever,
}

/// The app's annotations, one recording at a time. Its clones share the same
/// session. Its async functions need a multi-threaded tokio runtime.
#[derive(Clone)]
pub struct Annotate {
    session: Arc<Session>,
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    overlay: Option<Arc<overlay::Overlay>>,
}

#[cfg(target_os = "macos")]
fn awake() -> Box<dyn Send> {
    Box::new(awake::Activity::begin(
        "Recording and preparing an annotation",
    ))
}

#[cfg(not(target_os = "macos"))]
fn awake() -> Box<dyn Send> {
    Box::new(())
}

impl Annotate {
    /// `root` holds the annotations, one folder each. `runtime` applies the
    /// retention every hour; it needs its time driver.
    pub fn new(host: impl Host, root: PathBuf, runtime: &tokio::runtime::Handle) -> Self {
        let host = Arc::new(host);
        #[cfg(any(target_os = "linux", target_os = "windows"))]
        let overlay = overlay::desktop(host.as_ref(), &root)
            .inspect_err(|error| tracing::warn!(%error, "annotate could not start"))
            .ok()
            .map(Arc::new);
        #[cfg(any(target_os = "linux", target_os = "windows"))]
        let native: Arc<dyn native::Native> = match &overlay {
            Some(overlay) => overlay.clone(),
            None => Arc::new(native::System),
        };
        #[cfg(not(any(target_os = "linux", target_os = "windows")))]
        let native = Arc::new(native::System);

        let (emitter, escape, pen) = (host.clone(), host.clone(), host);
        let session = Arc::new(Session::new(
            native,
            Arc::new(audio::HostClock),
            root,
            Arc::new(move |event| emitter.emit(event)),
            Arc::new(move |on| escape.hold_escape(on)),
            Arc::new(move |recording| pen.hold_pen(recording)),
            Arc::new(awake),
        ));
        let retained = session.clone();
        runtime.spawn(async move {
            let mut every = tokio::time::interval(RETENTION_EVERY);
            every.tick().await;
            loop {
                every.tick().await;
                retained.run_retention().await;
            }
        });
        Self {
            session,
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            overlay,
        }
    }

    /// What the app's two windows report to; None where nothing can record.
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    pub fn overlay(&self) -> Option<&Arc<overlay::Overlay>> {
        self.overlay.as_ref()
    }

    async fn native<T: Send + 'static>(
        &self,
        work: impl FnOnce(&dyn native::Native) -> Result<T, AnnotateError> + Send + 'static,
    ) -> Result<T, Error> {
        let native = self.session.native().clone();
        blocking(move || work(native.as_ref()))
            .await?
            .map_err(Error::from)
    }

    /// `granted`, `denied`, `not_determined` or `needs_restart` (granted, but
    /// only a relaunch lets this process record).
    pub async fn screen_recording(&self) -> Result<String, Error> {
        self.native(|native| native.probe_screen_recording()).await
    }

    /// Shows the system prompt, which macOS shows once.
    pub async fn request_screen_recording(&self) -> Result<bool, Error> {
        self.native(|native| native.request_screen_recording())
            .await
    }

    pub async fn open_screen_recording_settings(&self) -> Result<(), Error> {
        self.native(|native| native.open_screen_recording_settings())
            .await
    }

    /// Starts recording the display under the pointer, or the area or window
    /// the person picks first, and `microphone` with it unless it is None. The
    /// screen records even when the microphone does not open.
    pub async fn start(
        &self,
        microphone: Option<Microphone>,
        labels: Option<CapsuleLabels>,
        options: StartOptions,
    ) -> Result<Started, Error> {
        anlg_managed_policy::check(anlg_managed_policy::Feature::Annotate)?;
        self.session.start(microphone, labels, options).await
    }

    /// Reads a movie recorded elsewhere as a stopped recording, which waits
    /// for [`Annotate::finalize`].
    pub async fn import(&self, video: VideoImport) -> Result<Stopped, Error> {
        anlg_managed_policy::check(anlg_managed_policy::Feature::Annotate)?;
        self.session.import(video).await
    }

    /// Stops the screen and the microphone; the recording waits for
    /// [`Annotate::finalize`].
    pub async fn stop(&self) -> Result<Stopped, Error> {
        self.session.stop().await
    }

    /// Writes the bundle of the stopped recording `id`. `transcript` is None
    /// when transcription failed or found no speech.
    pub async fn finalize(
        &self,
        id: &str,
        transcript: Option<TranscriptInput>,
    ) -> Result<Finalized, Error> {
        self.session.finalize(id, transcript).await
    }

    /// Throws away the recording, or the stopped one waiting for
    /// [`Annotate::finalize`].
    pub async fn cancel(&self) -> Result<(), Error> {
        self.session.cancel().await
    }

    /// Discards whatever records, starts or finishes, for an app that is
    /// quitting; returns at once when nothing does. Await it before exiting,
    /// off the main thread: the windows are closed there.
    pub async fn shutdown(&self) {
        self.session.shutdown(SHUTDOWN_WITHIN).await;
    }

    pub fn set_ink_mode(&self, mode: InkMode) -> Result<(), Error> {
        self.session.set_ink_mode(match mode {
            InkMode::Off => "off",
            InkMode::Hover => "hover",
            InkMode::Drag => "drag",
        })
    }

    /// Drawing on or off, as the capsule's pen: what the pen shortcut does.
    pub fn toggle_pen(&self) -> Result<(), Error> {
        self.session.toggle_pen()
    }

    pub fn status(&self) -> Status {
        self.session.status()
    }

    /// Sets how long annotations are kept and applies it now; it is applied
    /// again every hour, never while recording. Until this is called, nothing
    /// is deleted.
    pub async fn set_retention(&self, retention: Retention) {
        self.session.set_retention(match retention {
            Retention::Week => Preset::Week,
            Retention::Month => Preset::Month,
            Retention::Forever => Preset::Forever,
        });
        self.session.run_retention().await;
    }

    /// The folder that holds the annotations, created when missing.
    pub fn annotations_dir(&self) -> Result<&Path, Error> {
        let root = self.session.root();
        session::ensure_root(root)?;
        Ok(root)
    }

    /// The newest finished annotation.
    pub async fn latest(&self) -> Result<Option<Finalized>, Error> {
        let root = self.session.root().to_path_buf();
        blocking(move || bundle::latest(&root)).await?
    }

    /// Every finished annotation, newest first.
    pub async fn list(&self) -> Result<Vec<Listed>, Error> {
        let root = self.session.root().to_path_buf();
        blocking(move || bundle::list(&root)).await
    }
}
