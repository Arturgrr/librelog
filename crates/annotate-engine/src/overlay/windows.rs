//! The ink overlay and the capsule over the recorded monitor. The app makes
//! and draws the windows ([`Windows`]); what must hold whatever draws them is
//! here: they show only once they have something to show, the overlay is used
//! only if the window system confirms that it lets the pointer through, and
//! when the app's main thread doesn't answer, the window system is asked to
//! let the pointer go directly.

use std::collections::HashSet;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use super::Stream;
use super::shape::{self, Shape};
use crate::events::AnnotateSurface;

/// The capsule's window, in logical pixels: the dictation HUD's 26 px plate
/// at its widest, with room for its shadow, the plate 6 px under the panels
/// as the HUD's is.
pub const CAPSULE: (f64, f64) = (216.0, 38.0);
const CAPSULE_TOP: f64 = 0.0;
/// Around the capsule, the overlay never takes the pointer.
const CAPSULE_MARGIN: f64 = 4.0;
/// How long a window may take to have something to show before it is given up.
const READY_WITHIN: Duration = Duration::from_secs(10);
const LATE: &str = "the app's windows did not answer in time";

/// A monitor as the windowing layer reports it, in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Monitor {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale: f64,
    /// Without the desktop's panels: `(x, y, width, height)`.
    pub work: (i32, i32, u32, u32),
}

impl Monitor {
    pub fn scale(&self) -> f64 {
        if self.scale > 0.0 { self.scale } else { 1.0 }
    }

    /// Its size in points, where strokes are measured.
    pub fn points(&self) -> (f64, f64) {
        (
            f64::from(self.width) / self.scale(),
            f64::from(self.height) / self.scale(),
        )
    }

    /// The part of this monitor a crop of its `frame`-sized picture keeps
    /// (`(x, y, width, height)` in the picture's pixels), as a monitor of
    /// its own: the overlay covers only it, and the capsule stays under the
    /// whole monitor's panels.
    pub fn within(&self, frame: (u32, u32), rect: (u32, u32, u32, u32)) -> Monitor {
        let across = f64::from(self.width) / f64::from(frame.0.max(1));
        let down = f64::from(self.height) / f64::from(frame.1.max(1));
        let (x, y, width, height) = rect;
        let scaled = |value: u32, by: f64| (f64::from(value) * by).round();
        Monitor {
            x: self.x + scaled(x, across) as i32,
            y: self.y + scaled(y, down) as i32,
            width: (scaled(width, across) as u32).max(1),
            height: (scaled(height, down) as u32).max(1),
            scale: self.scale,
            work: self.work,
        }
    }

    /// The capsule's top-left corner, physical: centred, under the panels.
    fn capsule(&self) -> (i32, i32) {
        let (x, y, width, _) = self.work;
        (
            (f64::from(x) + (f64::from(width) - CAPSULE.0 * self.scale()) / 2.0).round() as i32,
            (f64::from(y) + CAPSULE_TOP * self.scale()).round() as i32,
        )
    }

    /// The overlay's size, physical: a pixel short of the monitor, so the
    /// desktop never takes it for a full-screen window.
    pub fn overlay(&self) -> (u32, u32) {
        (self.width, self.height.saturating_sub(1).max(1))
    }

    /// Where the overlay takes the pointer, in its logical pixels: all of
    /// it but the capsule, which stays clickable whatever the stacking.
    fn taking(&self) -> Taking {
        let scale = self.scale();
        let (width, height) = self.overlay();
        let (x, y) = self.capsule();
        let logical = |value: f64| (value / scale).round() as i32;
        (
            (logical(f64::from(width)), logical(f64::from(height))),
            (
                logical(f64::from(x - self.x)) - CAPSULE_MARGIN as i32,
                logical(f64::from(y - self.y)) - CAPSULE_MARGIN as i32,
                (CAPSULE.0 + 2.0 * CAPSULE_MARGIN) as i32,
                (CAPSULE.1 + 2.0 * CAPSULE_MARGIN) as i32,
            ),
        )
    }
}

/// The overlay's logical size, and the capsule's hole in it:
/// `((width, height), (x, y, width, height))`.
pub type Taking = ((i32, i32), (i32, i32, i32, i32));

/// One of the two windows of a recording.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pane {
    Ink,
    Capsule,
}

/// Told where the overlay's top-left corner is, in physical pixels.
pub type Moved = Box<dyn Fn(i32, i32) + Send + Sync>;

/// The two windows the app draws over the recorded monitor: frameless,
/// transparent, on top, out of the taskbar and never focused.
///
/// Calls come from worker threads. Each one that answers an `Option` does all
/// of its work on the app's main thread and waits for it a few seconds at
/// most: None says that it did not run in time, and the pointer is then given
/// back through the window system. Called on the main thread, they would wait
/// for themselves.
pub trait Windows: Send + Sync + 'static {
    /// Whether windows can be placed and kept on top: not on Wayland itself,
    /// only through XWayland.
    fn placeable(&self) -> bool {
        true
    }

    fn monitors(&self) -> Vec<Monitor>;

    /// Closes what is left of the two windows and makes new ones, hidden, the
    /// overlay over `monitor` ([`Monitor::overlay`]) and already letting the
    /// pointer through. Call [`super::Overlay::loaded`] as each has something
    /// to show, which may be before this returns.
    fn build(&self, monitor: &Monitor) -> Option<Built>;

    /// Shows the overlay over its monitor, still letting the pointer through,
    /// and the capsule above it with its top-left corner at the given physical
    /// pixels. One that is None did not load, and is closed.
    fn show(&self, ink: Option<(Monitor, Moved)>, capsule: Option<(i32, i32)>) -> Option<Opened>;

    /// The overlay takes the pointer where `taking` says, or nowhere. Where a
    /// window takes it whole or not at all, as on Windows, the hole does not
    /// matter: the capsule is above.
    fn takes_pointer(&self, taking: Option<Taking>) -> Option<Result<(), String>>;

    /// Closes those of `panes` that are open.
    fn close(&self, panes: &'static [Pane]) -> Option<()>;

    /// What the two windows show now.
    fn publish(&self, surface: &AnnotateSurface);

    /// The narration's level on the capsule's meter, 0 to 1, about 25 times a
    /// second while the microphone hears.
    fn level(&self, level: f32);
}

/// What [`Windows::build`] made: the overlay's X11 window or `HWND`, of which
/// Windows only uses 32 bits.
pub struct Built {
    pub ink: Result<u32, String>,
    pub capsule: Result<(), String>,
}

pub struct Opened {
    pub ink: Result<(), String>,
    pub capsule: Result<(), String>,
}

/// The recording's windows as [`super::Overlay`] uses them, behind a trait for
/// tests.
pub trait Surfaces: Send + Sync {
    fn monitors(&self) -> Vec<Monitor>;
    /// The capsule, and the overlay over `monitor` only if the window
    /// system shows that it lets the pointer through.
    fn open(&self, monitor: &Monitor) -> Opened;
    /// A window has something to show.
    fn loaded(&self, pane: Pane);
    /// The overlay's top-left corner on its monitor, in points.
    fn ink_origin(&self) -> (f64, f64);
    /// Ok only once the window system shows the change.
    fn takes_pointer(&self, takes: bool) -> Result<(), String>;
    fn publish(&self, surface: &AnnotateSurface);
    /// The narration's level, for the capsule's meter.
    fn level(&self, level: f32);
    /// Replays one click of wheel `button` to whatever is under the pointer.
    fn scroll(&self, button: u8) -> Result<(), String>;
    /// Whether the ink is in the movie, as whatever is on a Linux screen is.
    fn recorded(&self) -> bool {
        true
    }
    fn close_ink(&self);
    fn close(&self);
}

/// The monitor the portal's stream shows: the only one, else the one at
/// the stream's position (physical or logical) and of its size, else the
/// only one at its position, else the only one of its size.
pub fn pick(stream: Option<&Stream>, monitors: &[Monitor]) -> Option<usize> {
    if monitors.len() == 1 {
        return Some(0);
    }
    let stream = stream?;
    let near = |a: i64, b: i64| (a - b).abs() <= 2;
    let logical = |monitor: &Monitor, value: i64| (value as f64 / monitor.scale).round() as i64;
    let at = |monitor: &Monitor| {
        stream.position.is_some_and(|(x, y)| {
            let (x, y) = (i64::from(x), i64::from(y));
            let (mx, my) = (i64::from(monitor.x), i64::from(monitor.y));
            (near(x, mx) && near(y, my))
                || (near(x, logical(monitor, mx)) && near(y, logical(monitor, my)))
        })
    };
    let sized = |monitor: &Monitor| {
        stream.size.is_some_and(|(w, h)| {
            let (w, h) = (i64::from(w), i64::from(h));
            let (mw, mh) = (i64::from(monitor.width), i64::from(monitor.height));
            (near(w, mw) && near(h, mh))
                || (near(w, logical(monitor, mw)) && near(h, logical(monitor, mh)))
        })
    };
    let only = |test: &dyn Fn(&Monitor) -> bool| {
        let found: Vec<usize> = (0..monitors.len())
            .filter(|&i| test(&monitors[i]))
            .collect();
        (found.len() == 1).then(|| found[0])
    };
    only(&|monitor| at(monitor) && sized(monitor))
        .or_else(|| only(&at))
        .or_else(|| only(&sized))
}

#[derive(Clone, Copy)]
struct Ink {
    xid: u32,
    monitor: Monitor,
}

/// The app's [`Windows`], checked with the window system.
pub struct Checked {
    windows: Arc<dyn Windows>,
    system: Arc<dyn Shape>,
    origin: Arc<Mutex<(f64, f64)>>,
    ink: Mutex<Option<Ink>>,
    ready: Arc<(Mutex<HashSet<Pane>>, Condvar)>,
}

impl Checked {
    pub fn new(windows: Arc<dyn Windows>, system: Arc<dyn Shape>) -> Self {
        Self {
            windows,
            system,
            origin: Arc::default(),
            ink: Mutex::new(None),
            ready: Arc::default(),
        }
    }

    fn ink(&self) -> std::sync::MutexGuard<'_, Option<Ink>> {
        self.ink.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Waits until `deadline` for `pane` to load.
    fn wait_ready(&self, pane: Pane, deadline: Instant) -> bool {
        let (ready, changed) = &*self.ready;
        let mut ready = ready.lock().unwrap_or_else(|e| e.into_inner());
        while !ready.contains(&pane) {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            ready = changed
                .wait_timeout(ready, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        true
    }
}

fn lock(origin: &Mutex<(f64, f64)>) -> std::sync::MutexGuard<'_, (f64, f64)> {
    origin.lock().unwrap_or_else(|e| e.into_inner())
}

fn late() -> Opened {
    Opened {
        ink: Err(LATE.to_owned()),
        capsule: Err(LATE.to_owned()),
    }
}

fn unready<T>() -> Result<T, String> {
    Err("its page did not load in time".to_owned())
}

impl Surfaces for Checked {
    fn monitors(&self) -> Vec<Monitor> {
        self.windows.monitors()
    }

    fn open(&self, at: &Monitor) -> Opened {
        let at = *at;
        *lock(&self.origin) = (0.0, 0.0);
        *self.ink() = None;
        self.ready
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        let Some(Built { ink, capsule }) = self.windows.build(&at) else {
            self.close();
            return late();
        };
        let deadline = Instant::now() + READY_WITHIN;
        let ink_ready = ink.is_ok() && self.wait_ready(Pane::Ink, deadline);
        let capsule_ready = capsule.is_ok() && self.wait_ready(Pane::Capsule, deadline);
        let origin = self.origin.clone();
        // The desktop may keep the overlay off its panels.
        let moved: Moved = Box::new(move |x, y| {
            *lock(&origin) = (
                f64::from(x - at.x) / at.scale(),
                f64::from(y - at.y) / at.scale(),
            );
        });
        let shown = self.windows.show(
            ink_ready.then_some((at, moved)),
            capsule_ready.then(|| at.capsule()),
        );
        let Some(shown) = shown else {
            self.close();
            return late();
        };
        let ink = match ink {
            Ok(xid) if ink_ready => shown.ink.map(|()| xid),
            Ok(_) => unready(),
            Err(error) => Err(error),
        };
        let capsule = match capsule {
            Ok(()) if capsule_ready => shown.capsule,
            Ok(()) => unready(),
            Err(error) => Err(error),
        };
        let ink = ink.and_then(|xid| {
            let verified = match self.system.passes_pointer(xid) {
                Ok(true) => Ok(xid),
                Ok(false) => Err("the overlay would catch the pointer".to_owned()),
                Err(error) => Err(error),
            };
            if verified.is_err() {
                let answer = self.windows.close(&[Pane::Ink]);
                shape::closed(answer, Some(xid), self.system.as_ref());
            }
            verified
        });
        if let Ok(xid) = ink {
            *self.ink() = Some(Ink { xid, monitor: at });
        }
        Opened {
            ink: ink.map(drop),
            capsule,
        }
    }

    fn loaded(&self, pane: Pane) {
        let (ready, changed) = &*self.ready;
        ready.lock().unwrap_or_else(|e| e.into_inner()).insert(pane);
        changed.notify_all();
    }

    fn ink_origin(&self) -> (f64, f64) {
        *lock(&self.origin)
    }

    fn takes_pointer(&self, takes: bool) -> Result<(), String> {
        let Some(ink) = *self.ink() else {
            return Err("the ink overlay is gone".into());
        };
        let answer = self
            .windows
            .takes_pointer(takes.then(|| ink.monitor.taking()));
        shape::settle(answer, takes, ink.xid, self.system.as_ref())
    }

    fn publish(&self, surface: &AnnotateSurface) {
        self.windows.publish(surface);
    }

    fn level(&self, level: f32) {
        self.windows.level(level);
    }

    fn scroll(&self, button: u8) -> Result<(), String> {
        self.system.scroll(button)
    }

    fn recorded(&self) -> bool {
        self.ink()
            .is_none_or(|ink| !self.system.left_out_of_movies(ink.xid))
    }

    fn close_ink(&self) {
        let xid = self.ink().take().map(|ink| ink.xid);
        let answer = self.windows.close(&[Pane::Ink]);
        shape::closed(answer, xid, self.system.as_ref());
    }

    fn close(&self) {
        let xid = self.ink().take().map(|ink| ink.xid);
        let answer = self.windows.close(&[Pane::Ink, Pane::Capsule]);
        shape::closed(answer, xid, self.system.as_ref());
    }
}
