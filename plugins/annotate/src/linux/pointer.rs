//! What the pointer does while ink is off, as the macOS layer's
//! `AnnotatePointerRecorder` keeps it: clicks, its way, and Control held
//! alone to point. An X session answers where the pointer is wherever it
//! is; under Wayland X knows only of its own windows, so nothing is kept
//! there. Read by polling: nothing is grabbed, and no key is told apart,
//! only whether one beside the modifiers is down.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde_json::{Value, json};
use x11rb::protocol::xproto::{ConnectionExt as _, KeyButMask};
use x11rb::rust_connection::RustConnection;

use super::windows::Monitor;
use crate::audio::Clock;

const EVERY: Duration = Duration::from_millis(16);
const SAMPLE_EVERY_MS: u64 = 100;
/// Control shorter than this is a shortcut starting.
const GRACE_MS: u64 = 120;
const MAX_SAMPLES: usize = 20_000;
const MAX_CLICKS: usize = 2_000;
/// A capsule button's own click is this fresh when the button answers.
const CAPSULE_CLICK_MS: u64 = 1_500;

/// The pointer and what is held, at one moment.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reading {
    /// Physical pixels on the X screen.
    pub x: i32,
    pub y: i32,
    pub primary: bool,
    pub secondary: bool,
    pub control: bool,
    /// Another modifier or a key is held too.
    pub others: bool,
}

/// The X server, behind a trait for tests.
pub trait Mouse: Send + Sync {
    fn read(&self) -> Option<Reading>;
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Control {
    Up,
    Held(u64),
    /// Something else came with it; until it is let go.
    Shortcut,
}

pub struct Recorder {
    monitor: Monitor,
    clicks_on: bool,
    pointing_on: bool,
    control: Control,
    last: Reading,
    live: Vec<(f64, f64, u64)>,
    samples: Vec<(f64, f64, u64)>,
    clicks: Vec<(f64, f64, u64, bool)>,
    holds: Vec<Vec<(f64, f64, u64)>>,
}

impl Recorder {
    /// `monitor` is what records: the whole one, or the area of it.
    pub fn new(monitor: Monitor, clicks: bool, pointing: bool) -> Self {
        Self {
            monitor,
            clicks_on: clicks,
            pointing_on: pointing,
            control: Control::Up,
            last: Reading::default(),
            live: Vec::new(),
            samples: Vec::new(),
            clicks: Vec::new(),
            holds: Vec::new(),
        }
    }

    fn local(&self, reading: &Reading) -> Option<(f64, f64)> {
        let (width, height) = self.monitor.points();
        let scale = f64::from(self.monitor.width) / width;
        let x = f64::from(reading.x - self.monitor.x) / scale;
        let y = f64::from(reading.y - self.monitor.y) / scale;
        ((0.0..width).contains(&x) && (0.0..height).contains(&y)).then_some((x, y))
    }

    /// `inking`: the pointer belongs to the ink.
    pub fn tick(&mut self, reading: Reading, inking: bool, now: u64) {
        let before = std::mem::replace(&mut self.last, reading);
        if inking {
            self.end();
            return;
        }
        let at = self.local(&reading);
        if self.clicks_on {
            self.moved(at.unwrap_or((-1.0, -1.0)), now);
            let primary = reading.primary && !before.primary;
            let secondary = reading.secondary && !before.secondary;
            if let Some((x, y)) = at
                && (primary || secondary)
                && self.clicks.len() < MAX_CLICKS
            {
                self.clicks.push((x, y, now, secondary));
            }
        }
        if self.pointing_on {
            self.point(&reading, at, now);
        }
    }

    fn moved(&mut self, (x, y): (f64, f64), now: u64) {
        let due = self.samples.last().is_none_or(|&(lx, ly, t)| {
            (lx, ly) != (x, y) && now.saturating_sub(t) >= SAMPLE_EVERY_MS
        });
        if due && self.samples.len() < MAX_SAMPLES {
            self.samples.push((x, y, now));
        }
    }

    fn point(&mut self, reading: &Reading, at: Option<(f64, f64)>, now: u64) {
        if !reading.control {
            self.end();
            self.control = Control::Up;
            return;
        }
        match self.control {
            Control::Shortcut => {}
            _ if reading.others => {
                self.control = Control::Shortcut;
                self.live.clear();
            }
            Control::Up => self.control = Control::Held(now),
            Control::Held(since) => {
                let Some((x, y)) = at.filter(|_| now.saturating_sub(since) >= GRACE_MS) else {
                    return;
                };
                let still = self.live.len() > 1;
                match self.live.last_mut() {
                    // Its time says how long it was shown.
                    Some(last) if still && (last.0, last.1) == (x, y) => last.2 = now,
                    _ => self.live.push((x, y, now)),
                }
            }
        }
    }

    /// Ends a hold under way; Control still down starts no other.
    fn end(&mut self) {
        let hold = std::mem::take(&mut self.live);
        if hold.len() > 1 {
            self.holds.push(hold);
        }
        if self.control != Control::Up {
            self.control = Control::Shortcut;
        }
    }

    /// The click that pressed a button of Annotate's own capsule says
    /// nothing about the screen.
    fn forget_click(&mut self, now: u64) {
        if let Some(&(_, _, t, _)) = self.clicks.last()
            && now.saturating_sub(t) <= CAPSULE_CLICK_MS
        {
            self.clicks.pop();
        }
    }

    fn to_json(&self) -> Value {
        let points = |list: &[(f64, f64, u64)]| -> Vec<Value> {
            list.iter()
                .map(|&(x, y, t)| json!({ "x": x, "y": y, "t_ms": t }))
                .collect()
        };
        json!({
            "samples": points(&self.samples),
            "clicks": self.clicks.iter().map(|&(x, y, t, secondary)| json!({
                "x": x, "y": y, "t_ms": t, "secondary": secondary,
            })).collect::<Vec<_>>(),
            "holds": self.holds.iter().map(|hold| json!({ "points": points(hold) }))
                .collect::<Vec<_>>(),
        })
    }
}

struct Shared {
    recorder: Mutex<Recorder>,
    inking: AtomicBool,
    done: AtomicBool,
}

impl Shared {
    fn recorder(&self) -> MutexGuard<'_, Recorder> {
        self.recorder.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Follows the pointer from its start until it is dropped.
pub struct Watch {
    shared: Arc<Shared>,
}

impl Watch {
    pub fn start(
        mouse: Arc<dyn Mouse>,
        clock: Arc<dyn Clock>,
        zero_ns: u64,
        recorder: Recorder,
    ) -> Self {
        let shared = Arc::new(Shared {
            recorder: Mutex::new(recorder),
            inking: AtomicBool::new(false),
            done: AtomicBool::new(false),
        });
        let watched = shared.clone();
        std::thread::spawn(move || {
            while !watched.done.load(Ordering::Relaxed) {
                let Some(reading) = mouse.read() else {
                    tracing::warn!("annotate: the X server stopped telling where the pointer is");
                    return;
                };
                let now = clock.now_ns().saturating_sub(zero_ns) / 1_000_000;
                let inking = watched.inking.load(Ordering::Relaxed);
                watched.recorder().tick(reading, inking, now);
                std::thread::sleep(EVERY);
            }
        });
        Self { shared }
    }

    pub fn inking(&self, on: bool) {
        self.shared.inking.store(on, Ordering::Relaxed);
    }

    pub fn forget_click(&self, now: u64) {
        self.shared.recorder().forget_click(now);
    }

    pub fn finish(self) -> Value {
        self.shared.done.store(true, Ordering::Relaxed);
        let mut recorder = self.shared.recorder();
        recorder.end();
        recorder.to_json()
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.shared.done.store(true, Ordering::Relaxed);
    }
}

/// Whether this is an X session: XWayland's pointer is not the desktop's.
pub fn followed() -> bool {
    match std::env::var("XDG_SESSION_TYPE").as_deref() {
        Ok("x11") => true,
        Ok("wayland") => false,
        _ => std::env::var_os("WAYLAND_DISPLAY").is_none_or(|display| display.is_empty()),
    }
}

/// One connection for the recording: it is asked 60 times a second.
pub struct Server {
    connection: RustConnection,
    root: u32,
    /// Every key that is not a modifier, as `query_keymap` numbers them.
    keys: [u8; 32],
}

impl Server {
    pub fn connect() -> Result<Self, String> {
        let text = |error: &dyn std::fmt::Display| error.to_string();
        let (connection, screen) = x11rb::connect(None).map_err(|error| text(&error))?;
        let root = x11rb::connection::Connection::setup(&connection).roots[screen].root;
        let modifiers = connection
            .get_modifier_mapping()
            .map_err(|error| text(&error))?
            .reply()
            .map_err(|error| text(&error))?;
        let mut keys = [0xff_u8; 32];
        for code in modifiers.keycodes {
            keys[usize::from(code / 8)] &= !(1 << (code % 8));
        }
        Ok(Self {
            connection,
            root,
            keys,
        })
    }
}

impl Mouse for Server {
    fn read(&self) -> Option<Reading> {
        let pointer = self
            .connection
            .query_pointer(self.root)
            .ok()?
            .reply()
            .ok()?;
        let has = |mask: KeyButMask| pointer.mask.contains(mask);
        let control = has(KeyButMask::CONTROL);
        let mut others = has(KeyButMask::SHIFT) || has(KeyButMask::MOD1) || has(KeyButMask::MOD4);
        if control && !others {
            let held = self.connection.query_keymap().ok()?.reply().ok()?;
            others = held
                .keys
                .iter()
                .zip(&self.keys)
                .any(|(held, key)| held & key != 0);
        }
        Some(Reading {
            x: i32::from(pointer.root_x),
            y: i32::from(pointer.root_y),
            primary: has(KeyButMask::BUTTON1),
            secondary: has(KeyButMask::BUTTON3),
            control,
            others,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recorder() -> Recorder {
        // The right half of a 2x monitor that starts at 1000 px.
        let monitor = Monitor {
            x: 1_000,
            y: 0,
            width: 800,
            height: 600,
            scale: 2.0,
            work: (0, 0, 800, 600),
        };
        Recorder::new(monitor, true, true)
    }

    fn at(x: i32, y: i32) -> Reading {
        Reading {
            x,
            y,
            ..Reading::default()
        }
    }

    #[test]
    fn a_press_is_one_click_in_the_areas_points_and_one_on_the_capsule_is_taken_back() {
        let mut recorder = recorder();
        let down = Reading {
            primary: true,
            ..at(1_200, 100)
        };
        recorder.tick(at(1_200, 100), false, 0);
        recorder.tick(down, false, 16);
        recorder.tick(down, false, 32);
        recorder.tick(at(1_200, 100), false, 48);
        // Outside the area.
        recorder.tick(
            Reading {
                primary: true,
                ..at(10, 10)
            },
            false,
            64,
        );
        recorder.tick(at(1_200, 100), false, 80);
        recorder.tick(
            Reading {
                secondary: true,
                ..at(1_400, 100)
            },
            false,
            5_000,
        );
        assert_eq!(
            recorder.clicks,
            [(100.0, 50.0, 16, false), (200.0, 50.0, 5_000, true)]
        );
        recorder.forget_click(5_100);
        recorder.forget_click(5_100);
        assert_eq!(recorder.clicks.len(), 1);
    }

    #[test]
    fn control_alone_points_and_a_shortcut_does_not() {
        let mut recorder = recorder();
        let control = |x: i32| Reading {
            control: true,
            ..at(x, 100)
        };
        for t in 0..40 {
            recorder.tick(control(1_200 + t), false, t as u64 * 16);
        }
        recorder.tick(at(1_240, 100), false, 700);
        assert_eq!(recorder.holds.len(), 1);
        let hold = &recorder.holds[0];
        assert_eq!((hold[0].2, hold[hold.len() - 1].2), (128, 624));

        // Control-C, held on.
        for t in 50..100 {
            let others = t == 60;
            recorder.tick(
                Reading {
                    others,
                    ..control(1_200 + t)
                },
                false,
                t as u64 * 16,
            );
        }
        recorder.tick(at(1_240, 100), false, 1_700);
        assert_eq!(recorder.holds.len(), 1);

        // Drawing takes over.
        for t in 110..150 {
            recorder.tick(control(1_200 + t), t > 130, t as u64 * 16);
        }
        assert_eq!(recorder.holds.len(), 2);
    }

    #[test]
    fn the_way_is_sampled_as_it_moves() {
        let mut recorder = recorder();
        for (t, x) in [
            (0, 1_200),
            (16, 1_210),
            (120, 1_220),
            (400, 1_220),
            (500, 10),
            (900, 20),
        ] {
            recorder.tick(at(x, 100), false, t);
        }
        assert_eq!(
            recorder.samples,
            [(100.0, 50.0, 0), (110.0, 50.0, 120), (-1.0, -1.0, 500)]
        );
    }
}
