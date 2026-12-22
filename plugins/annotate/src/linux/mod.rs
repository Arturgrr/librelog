//! Annotate's native layer on Linux, answering with the macOS layer's JSON
//! so the session and the bundle stay shared. Capture's recorder records
//! the monitor the desktop's screen-sharing dialog picks (remembered with
//! the portal's restore token), an area of it drawn first on Capture's
//! frozen-screen selector, or a window the dialog picks; two Tauri windows
//! show the ink (over the area only) and the capsule over it, and GStreamer
//! children read the movie back. A window's place is never known, so it
//! records without ink.
//!
//! Failing safe comes first: the overlay ignores the pointer unless ink is
//! on, and never covers the capsule. A scroll that reaches it while ink is
//! on lets the pointer through for `SCROLL_QUIET_MS` after the last one it
//! caught, and is replayed through XTest, so the wheel keeps scrolling the
//! app underneath; X can't let the wheel alone through, nor tell when a
//! scroll that went through ends. Under XWayland the replay reaches only X
//! apps; a native Wayland app under the pen gets the rest of the scroll,
//! not the event the overlay caught. Ink goes off with a right click on the
//! overlay, a click while the held shortcut inks, the shortcut's release,
//! the capsule's pen, 8 s after the shortcut last said it is held, and 30 s
//! after the pen's last stroke. The overlay closes on stop, cancel, the
//! stream ending by itself and before every start; the capsule stays after a
//! stop to show the annotation being prepared, then ready or failed for a
//! moment, as the dictation HUD does, and closes on cancel and before every
//! start. An overlay the X server doesn't show ignoring the pointer is
//! closed, and the recording goes on without ink.

mod frames;
mod ink;
mod pointer;
mod windows;
mod x11;

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, TryLockError};
use std::time::Duration;

use anlg_annotate_macos::{AnnotateError, codes};
use serde::Deserialize;
use serde_json::{Value, json};
use tauri_plugin_capture::recorder::{
    AreaPicker, Cancel, Desktop, Events, Gst, Leftovers, Parts, Picked, Recorder, Stream, Tools,
};

use crate::audio::{Clock, HostClock};
use crate::bundle::CANDIDATES_DIR;
use crate::commands::InkMode;
use crate::events::{AnnotateSurface, CapsuleStage};
use crate::native::{CANCELLED, Native};
use crate::session::CapsuleLabels;

use frames::{Decoder, Gstreamer, Movie};
use ink::{Machine, Press, Strokes};
use pointer::Mouse;
use windows::{Surfaces, Windows};

const FPS: u32 = 30;
const TOKEN_FILE: &str = "screencast-token";
/// A recording stops by itself after 20 minutes, as on macOS.
const MAX_DURATION_S: u32 = 20 * 60;
/// How long the capsule shows ready, a failure, and at most the annotation
/// being prepared (when the session never says how it came out), as on
/// macOS.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Lingers {
    pub ready: Duration,
    pub failed: Duration,
    pub processing: Duration,
}

impl Default for Lingers {
    fn default() -> Self {
        Self {
            ready: Duration::from_millis(900),
            failed: Duration::from_millis(2_500),
            processing: Duration::from_secs(10 * 60),
        }
    }
}
/// The pointer goes back to the pen this long after the overlay last caught
/// a scroll: a scroll still going then reaches it again and goes through
/// again.
const SCROLL_QUIET_MS: u64 = 600;
/// The most wheel clicks one scroll event replays.
const MAX_REPLAYED: f64 = 3.0;

const NO_PLACING: &str = "Librelog runs as a native Wayland app here, where it can't keep a window over the screen, so this annotation has no ink and no capsule. Start Librelog without LIBRELOG_WAYLAND=1 to draw.";
const NO_MONITOR: &str = "Librelog could not tell which screen the desktop shared, so this annotation has no ink and no capsule.";
const NO_INK: &str = "The drawing layer could not be shown, so this annotation has no ink.";
const NO_WINDOW_INK: &str = "This annotation recorded a window, whose place on the screen Linux doesn't tell Librelog, so it has no ink.";
const NO_POINTER: &str =
    "Clicks and pointing were not recorded: Wayland doesn't tell Librelog where the pointer is.";
const NO_POINTER_PLACE: &str = "Clicks and pointing were not recorded: Librelog could not tell where on the screen the recording was.";
const INK_LOST: &str =
    "The drawing layer stopped responding and was closed, so ink stopped part way.";

pub(crate) fn fail(code: &str, message: impl std::fmt::Display) -> AnnotateError {
    AnnotateError {
        code: code.to_owned(),
        message: message.to_string(),
    }
}

fn parse<T: serde::de::DeserializeOwned>(json: &str) -> Result<T, AnnotateError> {
    serde_json::from_str(json).map_err(|error| fail(codes::INVALID_ARGUMENT, error))
}

/// Capture's recorder, behind a trait for tests.
pub trait Screen: Send + Sync {
    fn start(&self, request: &str) -> Result<String, AnnotateError>;
    fn stop(&self) -> Result<String, AnnotateError>;
    fn cancel(&self) -> Result<(), AnnotateError>;
    /// How long the movie that records has been recording.
    fn elapsed_ms(&self) -> u64;
    fn stream(&self) -> Option<Stream>;
    fn events(&self) -> Vec<Value>;
}

struct Capture {
    recorder: Recorder,
    events: Arc<Events>,
}

impl Screen for Capture {
    fn start(&self, request: &str) -> Result<String, AnnotateError> {
        self.recorder.start(request)
    }

    fn stop(&self) -> Result<String, AnnotateError> {
        self.recorder.stop()
    }

    fn cancel(&self) -> Result<(), AnnotateError> {
        self.recorder.cancel()
    }

    fn elapsed_ms(&self) -> u64 {
        serde_json::from_str::<Value>(&self.recorder.status())
            .ok()
            .and_then(|status| status["elapsed_ms"].as_u64())
            .unwrap_or(0)
    }

    fn stream(&self) -> Option<Stream> {
        self.recorder.stream()
    }

    fn events(&self) -> Vec<Value> {
        self.events.drain()
    }
}

/// Capture's frozen-screen selector, for an annotation of an area: a drag
/// makes the area, Space picks a window in the desktop's dialog instead,
/// Return records the whole screen. Without Capture on this desktop, the
/// whole screen.
struct CaptureArea(tauri::AppHandle<tauri::Wry>);

impl AreaPicker for CaptureArea {
    fn pick(
        &self,
        frame: &image::DynamicImage,
        hint: &str,
        cancel: &Cancel,
    ) -> Result<Picked, AnnotateError> {
        match tauri_plugin_capture::recorder::area_picker(&self.0) {
            Some(picker) => picker.pick(frame, hint, cancel),
            None => Ok(Picked::Whole),
        }
    }
}

/// The part of the recorded monitor's picture an area records, from the
/// recorder's reply: `(frame, (x, y, width, height))` in the frame's pixels.
type Crop = ((u32, u32), (u32, u32, u32, u32));

fn crop_of(reply: &Value) -> Option<Crop> {
    let crop = &reply["crop"];
    let number = |value: &Value| value.as_u64().and_then(|value| u32::try_from(value).ok());
    Some((
        (number(&crop["frame"][0])?, number(&crop["frame"][1])?),
        (
            number(&crop["x"])?,
            number(&crop["y"])?,
            number(&crop["width"])?,
            number(&crop["height"])?,
        ),
    ))
}

/// Whether windows can be placed and kept on top: X11, or XWayland.
fn placeable() -> bool {
    let set = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    match std::env::var("GDK_BACKEND") {
        Ok(backend) if !backend.is_empty() => backend.split(',').next() == Some("x11"),
        _ => !set("WAYLAND_DISPLAY") && set("DISPLAY"),
    }
}

fn wall_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as i64)
}

#[derive(Default, Deserialize)]
struct LabelsRequest {
    discard_question: Option<String>,
    discard: Option<String>,
    keep: Option<String>,
    draw: Option<String>,
    stop: Option<String>,
    unheard: Option<String>,
    area_hint: Option<String>,
}

#[derive(Deserialize)]
struct StartRequest {
    dir: PathBuf,
    /// `screen`, `area` or `window`.
    #[serde(default)]
    target: Option<String>,
    #[serde(default)]
    labels: Option<LabelsRequest>,
    #[serde(default)]
    pointer: Option<anlg_annotate_macos::Pointer>,
    /// `#rrggbb`.
    #[serde(default)]
    ink_color: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct StopReply {
    video_path: PathBuf,
    duration_ms: u64,
    ended_by: String,
    warnings: Vec<String>,
}

struct Current {
    dir: PathBuf,
    /// The movie's start on the host clock.
    zero_ns: u64,
    wall_ms: i64,
    /// `(width_pt, height_pt, scale)`.
    display: (f64, f64, f64),
    machine: Machine,
    strokes: Strokes,
    /// Follows the pointer, in an X session.
    watch: Option<pointer::Watch>,
    ink_color: Option<String>,
    /// The overlay is up, ignoring the pointer while ink is off.
    ink: bool,
    labels: CapsuleLabels,
    warnings: Vec<String>,
    /// The narration's microphone isn't recording.
    unheard: bool,
    /// The recorder stopped by itself; `stop` collects it.
    ended: bool,
    /// When the overlay last let a scroll through, while it does.
    scrolled: Option<u64>,
}

enum State {
    Idle,
    Starting { cancelled: bool },
    Recording(Box<Current>),
}

/// The capsule after its recording stopped, and which one it shows: a close
/// that comes late never takes a newer recording's windows.
#[derive(Default)]
struct After {
    generation: u64,
    surface: Option<AnnotateSurface>,
}

pub struct Linux {
    screen: Arc<dyn Screen>,
    decoder: Arc<dyn Decoder>,
    surfaces: Arc<dyn Surfaces>,
    clock: Arc<dyn Clock>,
    placeable: bool,
    /// Where the pointer is; None where X can't tell.
    mouse: Mutex<Option<Arc<dyn Mouse>>>,
    /// The portal's token for the screen shared last.
    token_file: PathBuf,
    state: Mutex<State>,
    after: Arc<Mutex<After>>,
    lingers: Lingers,
    /// The last stopped movie, for its key frames.
    movie: Mutex<Option<Movie>>,
}

impl Linux {
    /// The real one; `root` is the annotations folder, where the portal's
    /// token for the chosen screen is kept.
    pub fn desktop(app: tauri::AppHandle<tauri::Wry>, root: &Path) -> std::io::Result<Self> {
        let desktop = Arc::new(Desktop::new()?);
        let gst: Arc<dyn Gst> = Arc::new(Tools::default());
        let events = Arc::new(Events::default());
        let recorder = Recorder::new(Parts {
            shots: desktop.clone(),
            leftovers: Leftovers::default(),
            cast: desktop,
            gst: gst.clone(),
            picker: Arc::new(CaptureArea(app.clone())),
            events: events.clone(),
            token_file: root.join(TOKEN_FILE),
            // As Capture's: the longest wait for an encoder's first bytes.
            probe: Duration::from_secs(5),
            tick: Duration::from_millis(100),
        });
        let linux = Self::new(
            Arc::new(Capture { recorder, events }),
            Arc::new(Gstreamer(gst)),
            Arc::new(Windows::new(app)),
            Arc::new(HostClock),
            placeable(),
            root.join(TOKEN_FILE),
        );
        if pointer::followed() {
            match pointer::Server::connect() {
                Ok(server) => *linux.mouse() = Some(Arc::new(server)),
                Err(error) => tracing::warn!(%error, "annotate: following the pointer"),
            }
        }
        Ok(linux)
    }

    fn new(
        screen: Arc<dyn Screen>,
        decoder: Arc<dyn Decoder>,
        surfaces: Arc<dyn Surfaces>,
        clock: Arc<dyn Clock>,
        placeable: bool,
        token_file: PathBuf,
    ) -> Self {
        Self {
            screen,
            decoder,
            surfaces,
            clock,
            placeable,
            mouse: Mutex::new(None),
            token_file,
            state: Mutex::new(State::Idle),
            after: Arc::default(),
            lingers: Lingers::default(),
            movie: Mutex::new(None),
        }
    }

    fn after(&self) -> std::sync::MutexGuard<'_, After> {
        self.after.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Both windows go, a stopped recording's capsule included.
    fn close_all(&self) {
        let mut after = self.after();
        after.generation += 1;
        after.surface = None;
        self.surfaces.close();
    }

    /// The recording stopped: the overlay goes, and the capsule shows the
    /// annotation being prepared until the session says how it came out.
    fn processing(&self, current: &Current) {
        self.surfaces.close_ink();
        let mut surface = Self::surface_of(current);
        surface.stage = CapsuleStage::Processing;
        surface.asking = false;
        surface.pen_on = false;
        surface.ink = InkMode::Off;
        self.surfaces.publish(&surface);
        let generation = {
            let mut after = self.after();
            after.generation += 1;
            after.surface = Some(surface);
            after.generation
        };
        self.close_after(generation, self.lingers.processing);
    }

    /// Closes the stopped recording's capsule after `linger`, unless a newer
    /// one, a start or a close came meanwhile.
    fn close_after(&self, generation: u64, linger: Duration) {
        let (after, surfaces) = (self.after.clone(), self.surfaces.clone());
        std::thread::spawn(move || {
            std::thread::sleep(linger);
            // Held while closing, so a start waits for it.
            let mut after = after.lock().unwrap_or_else(|e| e.into_inner());
            if after.generation == generation && after.surface.take().is_some() {
                after.generation += 1;
                surfaces.close();
            }
        });
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn movie(&self) -> std::sync::MutexGuard<'_, Option<Movie>> {
        self.movie.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn mouse(&self) -> std::sync::MutexGuard<'_, Option<Arc<dyn Mouse>>> {
        self.mouse.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn now(&self, current: &Current) -> u64 {
        self.clock.now_ns().saturating_sub(current.zero_ns) / 1_000_000
    }

    fn surface_of(current: &Current) -> AnnotateSurface {
        let ink = current.machine.ink();
        AnnotateSurface {
            stage: CapsuleStage::Recording,
            ink,
            pen_on: ink == InkMode::Drag,
            drawable: current.ink,
            asking: current.machine.asking(),
            started_wall_ms: current.wall_ms,
            unheard: current.unheard,
            ink_color: current.ink_color.clone(),
            labels: current.labels.clone(),
        }
    }

    /// What the overlay and the capsule show while recording.
    pub fn surface(&self) -> Option<AnnotateSurface> {
        match &*self.lock() {
            State::Recording(current) if !current.ended => Some(Self::surface_of(current)),
            _ => None,
        }
    }

    /// The live stroke ends, the overlay takes or gives back the pointer,
    /// and the windows show the new mode. An overlay that can't take the
    /// pointer leaves ink off; one that can't give it back is closed.
    fn ink_changed(&self, current: &mut Current) {
        current.strokes.end();
        current.scrolled = None;
        if current.ink {
            let takes = current.machine.ink() != InkMode::Off;
            if let Err(error) = self.surfaces.takes_pointer(takes) {
                tracing::warn!(%error, takes, "annotate ink overlay");
                current.machine.escape();
                if !takes || self.surfaces.takes_pointer(false).is_err() {
                    self.surfaces.close_ink();
                    current.ink = false;
                    current.warnings.push(INK_LOST.into());
                }
            }
        }
        if let Some(watch) = &current.watch {
            watch.inking(current.machine.ink() != InkMode::Off);
        }
        self.surfaces.publish(&Self::surface_of(current));
    }

    /// Follows the pointer over `recorded`, unless nothing of it is wanted or
    /// it can't be told, which goes in `warnings`.
    fn watch(
        &self,
        wanted: Option<anlg_annotate_macos::Pointer>,
        recorded: Option<windows::Monitor>,
        zero_ns: u64,
        warnings: &mut Vec<String>,
    ) -> Option<pointer::Watch> {
        let wanted = wanted.filter(|wanted| wanted.clicks || wanted.pointing)?;
        let Some(mouse) = self.mouse().clone() else {
            warnings.push(NO_POINTER.to_owned());
            return None;
        };
        let Some(recorded) = recorded else {
            warnings.push(NO_POINTER_PLACE.to_owned());
            return None;
        };
        Some(pointer::Watch::start(
            mouse,
            self.clock.clone(),
            zero_ns,
            pointer::Recorder::new(recorded, wanted.clicks, wanted.pointing),
        ))
    }

    fn begin(&self, request: &StartRequest) -> Result<String, AnnotateError> {
        self.close_all();
        *self.movie() = None;
        let video = request.dir.join(anlg_annotate_core::VIDEO_FILE);
        if video.exists() {
            return Err(fail(
                codes::INVALID_ARGUMENT,
                format!("{} already exists", video.display()),
            ));
        }
        let mode = match request.target.as_deref() {
            Some("area") => "area",
            Some("window") => "window",
            _ => "fullscreen",
        };
        let area_hint = request
            .labels
            .as_ref()
            .and_then(|labels| labels.area_hint.clone())
            .unwrap_or_default();
        let recording = json!({
            "mode": mode, "out_path": video, "fps": FPS, "show_cursor": true,
            "microphone": false, "system_audio": false, "countdown_s": 0,
            "max_duration_s": MAX_DURATION_S, "labels": { "area_hint": area_hint },
        });
        let reply = self.screen.start(&recording.to_string())?;
        let reply: Value = match serde_json::from_str(&reply) {
            Ok(reply) => reply,
            Err(error) => {
                // It may be recording.
                let _ = self.screen.cancel();
                return Err(fail(codes::INTERNAL, error));
            }
        };
        if reply["status"] != "recording" {
            return Err(fail(CANCELLED, "the screen-sharing dialog was cancelled"));
        }
        let elapsed = self.screen.elapsed_ms();
        let zero_ns = self
            .clock
            .now_ns()
            .saturating_sub(elapsed.saturating_mul(1_000_000));
        let wall_ms = wall_ms() - elapsed as i64;
        let stream = self.screen.stream();
        let monitors = if self.placeable {
            self.surfaces.monitors()
        } else {
            Vec::new()
        };
        let window = reply["kind"] == "window";
        // A window's stream names no monitor: the capsule goes on the first.
        let monitor = match windows::pick(stream.as_ref(), &monitors) {
            Some(i) if !window => Some(monitors[i]),
            _ if window => monitors.first().copied(),
            _ => None,
        };
        // The ink covers what records: the area, or the whole monitor.
        let crop = crop_of(&reply);
        let recorded = match (monitor, crop) {
            _ if window => None,
            (Some(monitor), Some((frame, rect))) => Some(monitor.within(frame, rect)),
            (monitor, _) => monitor,
        };
        let display = match recorded {
            Some(monitor) => {
                let (width, height) = monitor.points();
                (width, height, monitor.scale)
            }
            None => {
                let movie = (
                    reply["width_px"].as_f64().unwrap_or(0.0),
                    reply["height_px"].as_f64().unwrap_or(0.0),
                );
                // A window's or an area's movie is the recorder's size.
                let size = match stream.and_then(|stream| stream.size) {
                    Some((width, height)) if !window && crop.is_none() => {
                        (f64::from(width), f64::from(height))
                    }
                    _ => movie,
                };
                (size.0, size.1, 1.0)
            }
        };
        let mut warnings = Vec::new();
        let mut ink = false;
        match monitor {
            _ if !self.placeable => warnings.push(NO_PLACING.to_owned()),
            None => warnings.push(NO_MONITOR.to_owned()),
            Some(monitor) => {
                let opened = self.surfaces.open(&recorded.unwrap_or(monitor));
                if let Err(error) = &opened.capsule {
                    tracing::warn!(%error, "annotate capsule");
                }
                match opened.ink {
                    Ok(()) if window => {
                        self.surfaces.close_ink();
                        warnings.push(NO_WINDOW_INK.to_owned());
                    }
                    Ok(()) => ink = true,
                    Err(error) => {
                        tracing::warn!(%error, "annotate ink overlay");
                        warnings.push(NO_INK.to_owned());
                    }
                }
            }
        }
        let watch = self.watch(request.pointer, recorded, zero_ns, &mut warnings);
        let labels = request
            .labels
            .as_ref()
            .map_or_else(CapsuleLabels::default, |labels| CapsuleLabels {
                discard_question: labels.discard_question.clone(),
                discard: labels.discard.clone(),
                keep: labels.keep.clone(),
                draw: labels.draw.clone(),
                stop: labels.stop.clone(),
                unheard: labels.unheard.clone(),
                ..CapsuleLabels::default()
            });
        let current = Current {
            dir: request.dir.clone(),
            zero_ns,
            wall_ms,
            display,
            machine: Machine::new(0),
            strokes: Strokes::new((display.0, display.1)),
            watch,
            ink_color: request.ink_color.clone(),
            ink,
            labels,
            warnings,
            unheard: false,
            ended: false,
            scrolled: None,
        };
        let mut state = self.lock();
        if matches!(*state, State::Starting { cancelled: true }) {
            drop(state);
            self.close_all();
            let _ = self.screen.cancel();
            return Err(fail(
                CANCELLED,
                "the recording was cancelled while starting",
            ));
        }
        self.surfaces.publish(&Self::surface_of(&current));
        *state = State::Recording(Box::new(current));
        Ok(json!({
            "started_host_ns": zero_ns,
            "started_wall_ms": wall_ms,
            "display": { "width_pt": display.0, "height_pt": display.1, "scale": display.2 },
        })
        .to_string())
    }

    /// The overlay's pointer, in its own points: `move`, `down`, `up` or
    /// `leave`.
    pub fn pointer(&self, kind: &str, x: f64, y: f64) {
        let mut state = self.lock();
        let State::Recording(current) = &mut *state else {
            return;
        };
        if !current.ink || current.ended {
            return;
        }
        let now = self.now(current);
        if current.machine.ink() == InkMode::Hover && kind == "down" {
            // A click while the held shortcut inks: the pointer goes back.
            if current.machine.escape() {
                self.ink_changed(current);
            }
            return;
        }
        if current.machine.ink() == InkMode::Drag && (kind != "move" || current.strokes.live()) {
            current.machine.stroked(now);
        }
        let (left, top) = self.surfaces.ink_origin();
        let (x, y) = (x + left, y + top);
        let strokes = &mut current.strokes;
        match (current.machine.ink(), kind) {
            (InkMode::Hover, "leave") => strokes.end(),
            (InkMode::Hover, _) if strokes.live() => strokes.add(x, y, now),
            (InkMode::Hover, _) => strokes.begin(InkMode::Hover, x, y, now),
            (InkMode::Drag, "down") => strokes.begin(InkMode::Drag, x, y, now),
            (InkMode::Drag, "move") => strokes.add(x, y, now),
            (InkMode::Drag, "up") => {
                strokes.add(x, y, now);
                strokes.end();
            }
            _ => {}
        }
    }

    /// A scroll reached the overlay while ink is on: the pointer goes
    /// through to the app underneath, and `(dx, dy)` whole wheel clicks
    /// (what the overlay gathered of it, at most `MAX_REPLAYED` along its
    /// longer axis) are replayed there. A stroke being drawn keeps the
    /// pointer.
    pub fn scroll(&self, dx: f64, dy: f64) {
        let mut state = self.lock();
        let State::Recording(current) = &mut *state else {
            return;
        };
        let ink = current.machine.ink();
        let drawing = ink == InkMode::Drag && current.strokes.live();
        if !current.ink || current.ended || ink == InkMode::Off || drawing {
            return;
        }
        let now = self.now(current);
        current.machine.stroked(now);
        if current.scrolled.is_none()
            && let Err(error) = self.surfaces.takes_pointer(false)
        {
            // It may still hold the pointer: nothing to replay through.
            tracing::warn!(%error, "annotate: letting a scroll through");
            return;
        }
        current.scrolled = Some(now);
        let Some(button) = x11::wheel_button(dx, dy) else {
            return;
        };
        let clicks = dx.abs().max(dy.abs()).round().clamp(1.0, MAX_REPLAYED);
        for _ in 0..clicks as u32 {
            if let Err(error) = self.surfaces.scroll(button) {
                tracing::warn!(%error, "annotate: replaying a scroll");
                return;
            }
        }
    }

    /// A right click on the overlay: ink off.
    pub fn escape(&self) {
        let mut state = self.lock();
        if let State::Recording(current) = &mut *state
            && !current.ended
            && current.machine.escape()
        {
            self.ink_changed(current);
        }
    }

    /// The overlay's or the capsule's page mounted.
    pub fn loaded(&self, label: &str) {
        self.surfaces.loaded(label);
    }

    /// The next annotation asks which screen to share.
    pub fn forget_screen(&self) -> std::io::Result<()> {
        match std::fs::remove_file(&self.token_file) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    pub fn press(&self, target: &str) {
        let Some(press) = Press::parse(target) else {
            return;
        };
        let mut state = self.lock();
        let State::Recording(current) = &mut *state else {
            return;
        };
        if current.ended {
            return;
        }
        // No pen without an overlay to draw on.
        if press == Press::Pen && !current.ink && current.machine.ink() == InkMode::Off {
            return;
        }
        let now = self.now(current);
        if let Some(watch) = &current.watch {
            watch.forget_click(now);
        }
        if current.machine.press(press, now) {
            self.ink_changed(current);
        } else {
            self.surfaces.publish(&Self::surface_of(current));
        }
    }
}

impl Native for Linux {
    /// Nothing to grant ahead: the desktop asks when a recording starts.
    fn probe_screen_recording(&self) -> Result<String, AnnotateError> {
        Ok("granted".into())
    }

    fn request_screen_recording(&self) -> Result<bool, AnnotateError> {
        Ok(true)
    }

    fn open_screen_recording_settings(&self) -> Result<(), AnnotateError> {
        Err(fail(
            codes::INVALID_ARGUMENT,
            "Linux has no Screen Recording setting: the desktop asks when a recording starts",
        ))
    }

    fn start(&self, request: &str) -> Result<String, AnnotateError> {
        let request: StartRequest = parse(request)?;
        if !request.dir.is_absolute() {
            return Err(fail(
                codes::INVALID_ARGUMENT,
                "dir must be an absolute path",
            ));
        }
        {
            let mut state = self.lock();
            if !matches!(*state, State::Idle) {
                return Err(fail(codes::BUSY, "an annotation is already recording"));
            }
            *state = State::Starting { cancelled: false };
        }
        let started = self.begin(&request);
        if started.is_err() {
            *self.lock() = State::Idle;
            self.close_all();
        }
        started
    }

    fn stop(&self) -> Result<String, AnnotateError> {
        let current = {
            let mut state = self.lock();
            match std::mem::replace(&mut *state, State::Idle) {
                State::Recording(current) => current,
                other => {
                    *state = other;
                    return Err(fail(codes::NOT_RECORDING, "nothing is recording"));
                }
            }
        };
        if !current.ended {
            self.processing(&current);
        }
        let Current {
            dir,
            zero_ns,
            wall_ms,
            display,
            strokes,
            watch,
            mut warnings,
            ..
        } = *current;
        let pointer = watch.map(pointer::Watch::finish);
        let strokes = strokes.finish();
        let reply: StopReply = serde_json::from_str(&self.screen.stop()?)
            .map_err(|error| fail(codes::INTERNAL, error))?;
        warnings.extend(reply.warnings);
        let ended_by = match reply.ended_by.as_str() {
            "cap" => "max_duration",
            "" => "stop",
            other => other,
        };
        let duration_ms = reply.duration_ms as i64;
        let spans: Vec<(u64, u64)> = strokes.iter().map(|s| (s.t0(), s.t1())).collect();
        let sampled = frames::sample(
            self.decoder.as_ref(),
            &reply.video_path,
            &dir.join(CANDIDATES_DIR),
            duration_ms,
            frames::episodes(&spans),
        );
        let candidates = match sampled {
            Ok(sampled) => {
                *self.movie() = Some(sampled.movie);
                sampled.candidates
            }
            Err(error) => {
                warnings.push(format!(
                    "No key frames could be read from the screen recording: {error}"
                ));
                Vec::new()
            }
        };
        Ok(json!({
            "video_path": reply.video_path,
            "started_host_ns": zero_ns,
            "started_wall_ms": wall_ms,
            "duration_ms": duration_ms,
            // The movie starts at the recording clock's zero.
            "video_offset_ms": 0,
            "display": { "width_pt": display.0, "height_pt": display.1, "scale": display.2 },
            "front_app": {},
            "candidates": candidates
                .iter()
                .map(|(t, path)| json!({ "t_ms": t, "path": path }))
                .collect::<Vec<_>>(),
            "strokes": strokes.iter().map(ink::Stroke::to_json).collect::<Vec<_>>(),
            "pointer": pointer,
            "ended_by": ended_by,
            "warnings": warnings,
        })
        .to_string())
    }

    fn cancel(&self) -> Result<(), AnnotateError> {
        let dir = {
            let mut state = self.lock();
            match std::mem::replace(&mut *state, State::Idle) {
                State::Starting { .. } => {
                    *state = State::Starting { cancelled: true };
                    None
                }
                State::Recording(current) => Some(current.dir),
                State::Idle => None,
            }
        };
        self.close_all();
        // Also takes down the desktop's dialog while it is up.
        let cancelled = self.screen.cancel();
        if let Some(dir) = dir {
            let _ = std::fs::remove_dir_all(dir.join(CANDIDATES_DIR));
        }
        *self.movie() = None;
        cancelled
    }

    fn set_ink_mode(&self, mode: &str) -> Result<(), AnnotateError> {
        let mode = match mode {
            "off" => InkMode::Off,
            "hover" => InkMode::Hover,
            "drag" => InkMode::Drag,
            other => {
                return Err(fail(
                    codes::INVALID_ARGUMENT,
                    format!("no ink mode {other}"),
                ));
            }
        };
        let mut state = self.lock();
        let State::Recording(current) = &mut *state else {
            return Err(fail(codes::NOT_RECORDING, "nothing is recording"));
        };
        if current.ended {
            return Err(fail(codes::NOT_RECORDING, "the recording ended"));
        }
        let now = self.now(current);
        if current.machine.set_ink(mode, now) {
            self.ink_changed(current);
        }
        Ok(())
    }

    /// Also where the safety timers run: the session polls every 100 ms
    /// while it records.
    fn poll_events(&self) -> Result<String, AnnotateError> {
        let mut state = self.lock();
        let State::Recording(current) = &mut *state else {
            return Ok("[]".into());
        };
        for event in self.screen.events() {
            if event["type"] == "record_stopped" && !current.ended {
                current.ended = true;
                current.strokes.end();
                current.ink = false;
                self.processing(current);
                current.machine.stopped(match event["reason"].as_str() {
                    Some("cap") => "max_duration",
                    _ => "stream_error",
                });
            }
        }
        if !current.ended {
            let now = self.now(current);
            if let Some(at) = current.scrolled
                && now.saturating_sub(at) >= SCROLL_QUIET_MS
            {
                current.scrolled = None;
                if current.machine.ink() != InkMode::Off
                    && let Err(error) = self.surfaces.takes_pointer(true)
                {
                    tracing::warn!(%error, "annotate: taking the pointer back after a scroll");
                    current.machine.escape();
                    self.ink_changed(current);
                }
            }
            let effects = current
                .machine
                .tick(now, anlg_desktop_portal::shortcut_releases_reported());
            if effects.ink_off {
                self.ink_changed(current);
            } else if effects.question_closed {
                self.surfaces.publish(&Self::surface_of(current));
            }
        }
        Ok(Value::Array(current.machine.drain()).to_string())
    }

    fn toggle_pen(&self) -> Result<(), AnnotateError> {
        self.press("pen");
        Ok(())
    }

    fn capsule(&self, stage: &str) -> Result<(), AnnotateError> {
        let (stage, linger) = match stage {
            "processing" => (CapsuleStage::Processing, None),
            "ready" => (CapsuleStage::Ready, Some(self.lingers.ready)),
            "failed" => (CapsuleStage::Failed, Some(self.lingers.failed)),
            "hidden" => {
                let mut after = self.after();
                if after.surface.take().is_some() {
                    after.generation += 1;
                    self.surfaces.close();
                }
                return Ok(());
            }
            other => {
                return Err(fail(
                    codes::INVALID_ARGUMENT,
                    format!("no capsule stage {other}"),
                ));
            }
        };
        let (generation, surface) = {
            let mut after = self.after();
            let generation = after.generation;
            let Some(surface) = after.surface.as_mut() else {
                return Ok(());
            };
            surface.stage = stage;
            (generation, surface.clone())
        };
        self.surfaces.publish(&surface);
        if let Some(linger) = linger {
            // Ready or failed replaces the processing limit's close.
            let generation = {
                let mut after = self.after();
                if after.generation != generation {
                    return Ok(());
                }
                after.generation += 1;
                after.generation
            };
            self.close_after(generation, linger);
        }
        Ok(())
    }

    fn narration(&self, heard: bool, level: f32) -> Result<(), AnnotateError> {
        // Levels arrive many times a second from the recording task, so one
        // that finds the state busy is skipped; the next one applies a
        // microphone coming back. A lost microphone is rare and must show.
        let mut state = if heard {
            match self.state.try_lock() {
                Ok(state) => state,
                Err(TryLockError::Poisoned(error)) => error.into_inner(),
                Err(TryLockError::WouldBlock) => return Ok(()),
            }
        } else {
            self.lock()
        };
        let State::Recording(current) = &mut *state else {
            return Ok(());
        };
        if current.ended {
            return Ok(());
        }
        if current.unheard == heard {
            current.unheard = !heard;
            self.surfaces.publish(&Self::surface_of(current));
        }
        drop(state);
        if heard {
            self.surfaces.level(level);
        }
        Ok(())
    }

    fn sample_movie(&self, request: &str) -> Result<String, AnnotateError> {
        frames::sample_movie(self.decoder.as_ref(), request)
    }

    fn extract_frames(&self, request: &str) -> Result<String, AnnotateError> {
        let movie = self.movie().clone();
        frames::extract(self.decoder.as_ref(), request, movie.as_ref())
    }
}
