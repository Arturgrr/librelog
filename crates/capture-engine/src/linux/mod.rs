//! Capture's native layer on Linux, answering the same JSON as the macOS
//! one (`anlg_annotate_macos::capture`), so the session runs unchanged
//! on top of it: the desktop's portals for screenshots and screen sharing,
//! GStreamer children for movies, GIFs and video thumbnails, the X11
//! clipboard (bridged to Wayland by the desktop) and the app's own windows
//! for the cards and the area selector.

mod area;
mod cards;
mod clipboard;
mod gif;
mod gst;
mod media;
mod portal;
mod record;
mod screenshot;
mod selector;
mod trash;

/// The screen recorder and GStreamer runner, which Annotate records with
/// on Linux.
pub mod recorder {
    pub use super::Events;
    pub use super::area::{Monitor, Stream};
    pub use super::gst::{
        Encoder, Gst, INSTALL_BASE, LAUNCH, Process, Tools, encoders, finish, first_frame_args,
        pipe, run, wait,
    };
    pub use super::portal::Desktop;
    pub use super::record::{
        AreaPicker, Cancel, Cast, CastRequest, CastSession, Parts, Picked, Recorder, Source,
    };
    pub use super::screenshot::{Leftovers, Shots};
}

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anlg_annotate_macos::{AnnotateError, codes};
use serde::Deserialize;

use crate::Host;
use crate::native::Native;
use crate::types::{AreaChoice, AreaFrame, CaptureCard, CaptureCards, CardLabels};

pub(crate) fn fail(code: &str, message: impl std::fmt::Display) -> AnnotateError {
    AnnotateError {
        code: code.to_owned(),
        message: message.to_string(),
    }
}

fn parse<T: serde::de::DeserializeOwned>(json: &str) -> Result<T, AnnotateError> {
    serde_json::from_str(json).map_err(|error| fail(codes::INVALID_ARGUMENT, error))
}

/// See [`crate::stop_pipelines`].
pub fn stop_pipelines(within: Duration) {
    gst::stop_all(within);
}

/// What `poll_events` hands the session next.
#[derive(Default)]
pub struct Events(Mutex<Vec<serde_json::Value>>);

impl Events {
    pub fn push(&self, event: serde_json::Value) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).push(event);
    }

    pub fn drain(&self) -> Vec<serde_json::Value> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

pub struct Linux {
    host: Arc<dyn Host>,
    shots: Arc<dyn screenshot::Shots>,
    leftovers: screenshot::Leftovers,
    gst: Arc<dyn gst::Gst>,
    recorder: record::Recorder,
    clipboard: Arc<dyn clipboard::Clipboard>,
    cards: Arc<cards::Cards>,
    events: Arc<Events>,
}

struct CardWindow(Arc<dyn Host>);

impl cards::CardView for CardWindow {
    fn show(&self, cards: &CaptureCards) {
        self.0.show_cards(cards);
    }

    fn settle(&self) {
        self.0.settle_cards();
    }
}

/// What the windows the app draws ask and answer.
pub struct Overlays {
    cards: Arc<cards::Cards>,
    area: Arc<selector::Selector>,
    token_file: PathBuf,
}

impl Overlays {
    /// The cards up, newest first.
    pub fn cards(&self) -> CaptureCards {
        self.cards.current()
    }

    /// A button on a card: `copy`, `save`, `edit`, `open`, `attach` or
    /// `close`. False when that card is gone.
    pub fn press(&self, id: &str, action: &str) -> bool {
        self.cards.press(id, action)
    }

    /// The pointer entered (or left) a card, which then stays.
    pub fn hover(&self, id: &str, hovered: bool) {
        self.cards.hover(id, hovered, Instant::now());
    }

    /// What the area selector shows; none when no selector is up.
    pub fn area_frame(&self) -> Option<AreaFrame> {
        self.area.frame()
    }

    /// The area selector's answer.
    pub fn choose_area(&self, choice: AreaChoice) {
        self.area.choose(choice);
    }

    /// Capture's frozen-screen area selector, for another recorder.
    pub fn area_picker(&self) -> Arc<dyn record::AreaPicker> {
        self.area.clone()
    }

    /// Forgets the screen the sharing dialog remembers, so the next
    /// recording asks which one again.
    pub fn forget_screen(&self) -> std::io::Result<()> {
        record::forget_screen(&self.token_file)
    }
}

impl Linux {
    /// The real one. `root` is the captures folder: the screen-sharing
    /// token and the selector's frozen picture live there.
    pub fn desktop(
        host: Arc<dyn Host>,
        root: &Path,
        pictures: Option<PathBuf>,
    ) -> std::io::Result<(Arc<Self>, Overlays)> {
        let desktop = Arc::new(portal::Desktop::new()?);
        let events = Arc::new(Events::default());
        let cards = Arc::new(cards::Cards::new(
            Box::new(CardWindow(host.clone())),
            events.clone(),
        ));
        let area = Arc::new(selector::Selector::new(host.clone(), root.join("thumbs")));
        let leftovers = screenshot::Leftovers {
            temp: Some(std::env::temp_dir()),
            pictures,
        };
        let gst: Arc<dyn gst::Gst> = Arc::new(gst::Tools::default());
        let recorder = record::Recorder::new(record::Parts {
            shots: desktop.clone(),
            leftovers: leftovers.clone(),
            cast: desktop.clone(),
            gst: gst.clone(),
            picker: area.clone(),
            events: events.clone(),
            token_file: root.join("screencast-token"),
            probe: Duration::from_millis(1500),
            tick: Duration::from_millis(100),
        });
        let linux = Arc::new(Self {
            host,
            shots: desktop,
            leftovers,
            gst,
            recorder,
            clipboard: Arc::new(clipboard::Desktop),
            cards: cards.clone(),
            events,
        });
        Ok((
            linux,
            Overlays {
                cards,
                area,
                token_file: root.join("screencast-token"),
            },
        ))
    }
}

#[derive(Deserialize)]
struct CardRequest {
    id: String,
    kind: String,
    #[serde(default)]
    thumbnail_path: String,
    #[serde(default)]
    duration_ms: u64,
    #[serde(default)]
    saved: bool,
    #[serde(default)]
    annotation: bool,
    #[serde(default)]
    attach: bool,
    #[serde(default)]
    attached: bool,
    #[serde(default)]
    labels: CardLabels,
}

#[derive(Deserialize)]
struct CloseRequest {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    all: bool,
}

#[derive(Deserialize)]
struct CopyRequest {
    path: PathBuf,
    kind: String,
}

impl Native for Linux {
    fn available(&self) -> bool {
        true
    }

    fn screenshot(&self, request: &str) -> Result<String, AnnotateError> {
        // Our own cards are not in the picture.
        self.cards.clear_screen();
        screenshot::take(self.shots.as_ref(), &self.leftovers, request)
    }

    fn record_start(&self, request: &str) -> Result<String, AnnotateError> {
        // Nor in the movie (or the still an area is drawn on): nothing of
        // ours can be left out of it.
        self.cards.clear_screen();
        self.recorder.start(request)
    }

    fn record_stop(&self) -> Result<String, AnnotateError> {
        self.recorder.stop()
    }

    fn record_cancel(&self) -> Result<(), AnnotateError> {
        self.recorder.cancel()
    }

    fn record_status(&self) -> Result<String, AnnotateError> {
        Ok(self.recorder.status())
    }

    fn poll_events(&self) -> Result<String, AnnotateError> {
        self.cards.expire(Instant::now());
        Ok(serde_json::Value::Array(self.events.drain()).to_string())
    }

    fn make_gif(&self, request: &str) -> Result<String, AnnotateError> {
        let video = serde_json::from_str::<serde_json::Value>(request)
            .ok()
            .and_then(|request| request["video"].as_str().map(PathBuf::from));
        let duration = video.and_then(|video| self.recorder.duration_of(&video));
        media::make_gif(self.gst.as_ref(), request, duration)
    }

    fn thumbnail(&self, request: &str) -> Result<String, AnnotateError> {
        media::thumbnail(self.gst.as_ref(), request)
    }

    fn copy(&self, request: &str) -> Result<(), AnnotateError> {
        let request: CopyRequest = parse(request)?;
        self.clipboard
            .set(clipboard::formats(&request.path, &request.kind)?)
    }

    fn card_show(&self, request: &str) -> Result<(), AnnotateError> {
        let request: CardRequest = parse(request)?;
        self.cards.show(
            CaptureCard {
                id: request.id,
                kind: if request.annotation {
                    "annotation".into()
                } else {
                    request.kind
                },
                thumbnail_path: request.thumbnail_path,
                saved: request.saved,
                duration_ms: request.duration_ms,
                attach: request.attach,
                attached: request.attached,
            },
            request.labels,
            Instant::now(),
        );
        Ok(())
    }

    fn card_close(&self, request: &str) -> Result<(), AnnotateError> {
        let request: CloseRequest = parse(request)?;
        match (request.all, request.id) {
            (true, _) => {
                self.cards.close(None);
            }
            (false, Some(id)) => {
                self.cards.close(Some(&id));
            }
            (false, None) => {}
        }
        Ok(())
    }

    fn reveal(&self, path: &Path) -> Result<(), AnnotateError> {
        self.host
            .reveal(path)
            .map_err(|error| fail(codes::IO, error))
    }

    /// Through GIO's Trash where `gio` is installed (GNOME, and most KDE
    /// systems through glib2), KIO's on KDE, else straight into the home
    /// trash as the FreeDesktop spec lays it out.
    fn trash(&self, path: &Path) -> Result<(), AnnotateError> {
        let shown = path.to_string_lossy();
        let within = Duration::from_secs(20);
        if gst::installed("gio") {
            return crate::process::run("gio", &["trash", "--", &shown], None, within)
                .map(drop)
                .map_err(|error| fail(codes::IO, error));
        }
        if let Some(kioclient) = ["kioclient", "kioclient6", "kioclient5"]
            .into_iter()
            .find(|program| gst::installed(program))
        {
            match crate::process::run(
                kioclient,
                &["--noninteractive", "move", &shown, "trash:/"],
                None,
                within,
            ) {
                Ok(_) => return Ok(()),
                Err(error) => tracing::warn!(%error, "kioclient_trash_failed"),
            }
        }
        let trash = trash::home_trash()
            .ok_or_else(|| fail(codes::UNSUPPORTED, "no home folder for the Trash"))?;
        trash::move_to(&trash, path, &trash::now())
            .map(drop)
            .map_err(|error| fail(codes::IO, error))
    }
}

#[cfg(test)]
mod tests;
