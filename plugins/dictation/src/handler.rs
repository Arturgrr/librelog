use crate::{error::Error, events::HudEvent};

#[cfg(target_os = "macos")]
pub use self::macos::Handler;

#[cfg(not(target_os = "macos"))]
pub use self::webview::Handler;

/// The HUD on macOS: a native panel drawing the scope with Metal
/// (`dictation-ui-macos`), prewarmed so the first press never waits on it.
#[cfg(target_os = "macos")]
mod macos {
    use anlg_dictation_ui_macos as ui;

    use super::{Error, HudEvent};

    pub struct Handler;

    impl Handler {
        pub fn new(_app: tauri::AppHandle) -> Self {
            ui::prewarm_hud();
            Self
        }

        pub async fn hud(&self, event: HudEvent) -> Result<(), Error> {
            let json = serde_json::to_string(&event).map_err(|e| Error::Hud(e.to_string()))?;
            if ui::hud_event(&json) {
                Ok(())
            } else {
                Err(Error::Hud("the dictation indicator could not show".into()))
            }
        }

        pub fn meter(&self, rms: f32) {
            ui::hud_meter(rms);
        }
    }
}

/// The HUD on Windows and Linux: a transparent, click-through, never-focused
/// webview at the top or bottom of the display under the pointer, or beside
/// the pointer itself, or none at all when hidden, drawing the scope with WebGL
/// (`apps/desktop/src/dictation/hud`). The page keeps the HUD's clock and
/// says when it has faded out, so the window hides. Type-checked in macOS
/// tests too.
#[cfg(any(test, not(target_os = "macos")))]
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod webview {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::time::Duration;

    use serde::{Deserialize, Serialize};
    use tauri::{Emitter, Listener, Manager};

    use super::{Error, HudEvent};
    use crate::events::HudPosition;

    pub const LABEL: &str = "dictation-overlay";
    const URL: &str = "dictation-hud.html";
    /// Hex's HUD window off macOS (304 × 80 pt) with room below it for the
    /// live text plate (`hud/page.ts` lays both out).
    const WINDOW: (f64, f64) = (560.0, 100.0);
    /// The window's margin from the top of the work area, as Hex's.
    const TOP_OFFSET: f64 = 12.0;
    /// The window's margin from the bottom of the work area: clear of the
    /// taskbar or a dock, as Hex's bottom position on macOS. The settings may
    /// choose another, up to `BOTTOM_GAP_MAX`.
    const BOTTOM_OFFSET: f64 = 24.0;
    const BOTTOM_GAP_MAX: f64 = 400.0;
    /// The scope's plate in the window: its middle's distance from the
    /// window's top at the top layout and at the bottom one (`.bottom` in
    /// `dictation-hud.html`), and half its height.
    const PLATE_MIDDLE: (f64, f64) = (40.0, 60.0);
    const PLATE_HALF: f64 = 13.0;
    /// Beside the pointer, the gap from its hotspot down to the plate's top,
    /// clear of the arrow below it, and up to the plate's bottom where the
    /// plate flips above the pointer near the work area's bottom, as Hex's.
    const POINTER_BELOW: f64 = 28.0;
    const POINTER_ABOVE: f64 = 12.0;
    /// How often a shown HUD moves to the display under the pointer.
    const FOLLOW_EVERY: Duration = Duration::from_millis(250);
    /// How often a HUD beside the pointer follows it.
    const FOLLOW_POINTER_EVERY: Duration = Duration::from_millis(33);
    /// How long a new HUD page has to load before dictation gives up.
    const READY_TIMEOUT: Duration = Duration::from_secs(5);

    const EVENT: &str = "dictation-hud:event";
    const METER: &str = "dictation-hud:meter";
    const READY: &str = "dictation-hud:ready";
    const SETTLED: &str = "dictation-hud:settled";
    /// Whether the page lays the scope out for the bottom (the live text
    /// above it).
    const LAYOUT: &str = "dictation-hud:layout";

    #[derive(Clone, Serialize)]
    struct Message {
        session: u32,
        event: HudEvent,
    }

    #[derive(Deserialize)]
    struct Settled {
        session: u32,
    }

    struct Shared {
        app: tauri::AppHandle,
        ready: AtomicBool,
        loaded: tokio::sync::Notify,
        shown: AtomicBool,
        session: AtomicU32,
        placed: std::sync::Mutex<Option<Placed>>,
        placing: std::sync::Mutex<Placing>,
        /// The compositor's focused output when the HUD last showed.
        #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
        focused_output: std::sync::Mutex<Option<String>>,
    }

    /// Where the settings put the HUD.
    #[derive(Clone, Copy, Default)]
    pub(super) struct Placing {
        pub position: HudPosition,
        pub follow_pointer: bool,
        pub bottom_gap: Option<u16>,
        pub appearance: Option<crate::events::HudAppearance>,
    }

    /// Where the window went: on which display, its corner, and whether the
    /// page lays it out for the bottom.
    #[derive(Clone, Copy, PartialEq)]
    struct Placed {
        monitor: (i32, i32),
        origin: (f64, f64),
        bottom: bool,
    }

    pub struct Handler {
        shared: Arc<Shared>,
    }

    impl Handler {
        pub fn new(app: tauri::AppHandle) -> Self {
            let shared = Arc::new(Shared {
                app: app.clone(),
                ready: AtomicBool::new(false),
                loaded: tokio::sync::Notify::new(),
                shown: AtomicBool::new(false),
                session: AtomicU32::new(0),
                placed: std::sync::Mutex::new(None),
                placing: std::sync::Mutex::new(Placing::default()),
                focused_output: std::sync::Mutex::new(None),
            });
            let on_ready = shared.clone();
            app.listen_any(READY, move |_| {
                on_ready.ready.store(true, Ordering::SeqCst);
                on_ready.loaded.notify_waiters();
            });
            let on_settled = shared.clone();
            app.listen_any(SETTLED, move |event| {
                let Ok(settled) = serde_json::from_str::<Settled>(event.payload()) else {
                    return;
                };
                if settled.session == on_settled.session.load(Ordering::SeqCst) {
                    on_settled.hide();
                }
            });
            Self { shared }
        }

        pub async fn hud(&self, event: HudEvent) -> Result<(), Error> {
            let shared = &self.shared;
            if let HudEvent::Started {
                position,
                follow_pointer,
                bottom_gap,
                appearance,
            } = event
            {
                return shared
                    .start(Placing {
                        position,
                        follow_pointer,
                        bottom_gap,
                        appearance,
                    })
                    .await;
            }
            if shared.shown.load(Ordering::SeqCst) {
                shared.send(event);
            }
            Ok(())
        }

        pub fn meter(&self, rms: f32) {
            if self.shared.shown.load(Ordering::SeqCst) {
                let _ = self.shared.app.emit_to(LABEL, METER, rms);
            }
        }
    }

    impl Shared {
        fn send(&self, event: HudEvent) {
            let session = self.session.load(Ordering::SeqCst);
            let _ = self.app.emit_to(LABEL, EVENT, Message { session, event });
        }

        async fn start(self: &Arc<Self>, placing: Placing) -> Result<(), Error> {
            if placing.position == HudPosition::Hidden {
                // Nothing to show, so nothing that can fail: the window is
                // neither created nor shown, an earlier dictation's HUD goes,
                // and the rest of this dictation's events find it hidden.
                self.session.fetch_add(1, Ordering::SeqCst);
                self.hide();
                return Ok(());
            }
            *self
                .placing
                .lock()
                .unwrap_or_else(|error| error.into_inner()) = placing;
            let loaded = self.loaded.notified();
            tokio::pin!(loaded);
            loaded.as_mut().enable();
            let app = self.app.clone();
            on_main(&self.app, move || ensure_window(&app))?;
            if !self.ready.load(Ordering::SeqCst) {
                tokio::time::timeout(READY_TIMEOUT, loaded)
                    .await
                    .map_err(|_| Error::Hud("the dictation indicator did not load".into()))?;
            }
            self.session.fetch_add(1, Ordering::SeqCst);
            self.send(HudEvent::Started {
                position: placing.position,
                follow_pointer: placing.follow_pointer,
                bottom_gap: placing.bottom_gap,
                appearance: placing.appearance,
            });
            let this = self.clone();
            on_main(&self.app, move || this.place(true))?;
            if !self.shown.swap(true, Ordering::SeqCst) {
                let this = self.clone();
                tauri::async_runtime::spawn(async move { this.follow_pointer().await });
            }
            Ok(())
        }

        /// While shown, moves the HUD to the display under the pointer when
        /// the pointer moved to another, as Hex does every 250 ms, or with
        /// the pointer itself when the HUD is beside it.
        async fn follow_pointer(self: Arc<Self>) {
            while self.shown.load(Ordering::SeqCst) {
                let beside = self
                    .placing
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .follow_pointer;
                tokio::time::sleep(if beside {
                    FOLLOW_POINTER_EVERY
                } else {
                    FOLLOW_EVERY
                })
                .await;
                if !self.shown.load(Ordering::SeqCst) {
                    break;
                }
                let this = self.clone();
                let _ = on_main(&self.app, move || this.place(false));
            }
        }

        /// The display with focus where the pointer can't be read (Wayland), asked of the
        /// compositor when the HUD shows and kept while it stays.
        #[cfg(target_os = "linux")]
        fn focused_monitor(&self, show: bool) -> Option<tauri::Monitor> {
            let mut focused = self
                .focused_output
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if show {
                *focused = crate::focused_output::focused_output_name();
            }
            let name = focused.clone()?;
            self.app
                .available_monitors()
                .ok()?
                .into_iter()
                .find(|monitor| monitor.name().is_some_and(|own| *own == name))
        }

        #[cfg(not(target_os = "linux"))]
        fn focused_monitor(&self, _show: bool) -> Option<tauri::Monitor> {
            None
        }

        /// Top- or bottom-centre of the work area of the display under the
        /// pointer, or beside the pointer; `show` also orders the window in.
        fn place(&self, show: bool) -> Result<(), Error> {
            let Some(window) = self.app.get_webview_window(LABEL) else {
                return Ok(());
            };
            let cursor = self.app.cursor_position().ok();
            let monitor = cursor
                .and_then(|cursor| {
                    self.app
                        .monitor_from_point(cursor.x, cursor.y)
                        .ok()
                        .flatten()
                })
                .or_else(|| self.focused_monitor(show))
                .or_else(|| self.app.primary_monitor().ok().flatten());
            if let Some(monitor) = monitor {
                let key = (monitor.position().x, monitor.position().y);
                let placing = *self
                    .placing
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                let mut placed = self
                    .placed
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                if show
                    || placing.follow_pointer
                    || placed.map(|placed| placed.monitor) != Some(key)
                {
                    let scale = monitor.scale_factor();
                    let work = monitor.work_area();
                    let origin = work.position.to_logical::<f64>(scale);
                    let size = work.size.to_logical::<f64>(scale);
                    let pointer = cursor
                        .filter(|_| placing.follow_pointer)
                        .map(|cursor| (cursor.x / scale, cursor.y / scale));
                    let (origin, bottom) = window_origin(
                        (origin.x, origin.y),
                        (size.width, size.height),
                        placing,
                        pointer,
                    );
                    let next = Placed {
                        monitor: key,
                        origin,
                        bottom,
                    };
                    if show || placed.map(|placed| placed.origin) != Some(origin) {
                        window.set_position(tauri::LogicalPosition::new(origin.0, origin.1))?;
                    }
                    if show || placed.map(|placed| placed.bottom) != Some(bottom) {
                        let _ = self.app.emit_to(LABEL, LAYOUT, bottom);
                    }
                    *placed = Some(next);
                }
            }
            if show {
                window.show()?;
                window.set_ignore_cursor_events(true)?;
            }
            Ok(())
        }

        fn hide(&self) {
            if !self.shown.swap(false, Ordering::SeqCst) {
                return;
            }
            *self
                .placed
                .lock()
                .unwrap_or_else(|error| error.into_inner()) = None;
            let app = self.app.clone();
            let _ = self.app.run_on_main_thread(move || {
                if let Some(window) = app.get_webview_window(LABEL) {
                    let _ = window.hide();
                }
            });
        }
    }

    /// The window's top-left corner in a work area (logical, y down), and
    /// whether the page lays it out for the bottom: centred, at the top or
    /// the chosen gap above the bottom, or with its plate just below the
    /// `pointer` (above it near the bottom), inside the work area. A notch is
    /// macOS's; here it is the top.
    pub(super) fn window_origin(
        origin: (f64, f64),
        size: (f64, f64),
        placing: Placing,
        pointer: Option<(f64, f64)>,
    ) -> ((f64, f64), bool) {
        let clamp = |value: f64, low: f64, high: f64| value.min(high).max(low);
        if let Some(pointer) = pointer {
            let x = clamp(
                pointer.0 - WINDOW.0 / 2.0,
                origin.0,
                origin.0 + size.0 - WINDOW.0,
            );
            let below = pointer.1 + POINTER_BELOW + PLATE_HALF;
            let bottom = below + PLATE_HALF > origin.1 + size.1;
            let y = if bottom {
                pointer.1 - POINTER_ABOVE - PLATE_HALF - PLATE_MIDDLE.1
            } else {
                below - PLATE_MIDDLE.0
            };
            let y = clamp(y, origin.1, origin.1 + size.1 - WINDOW.1);
            return ((x, y), bottom);
        }
        let x = origin.0 + (size.0 - WINDOW.0) / 2.0;
        match placing.position {
            HudPosition::Bottom => {
                let gap = placing
                    .bottom_gap
                    .map_or(BOTTOM_OFFSET, |gap| f64::from(gap).min(BOTTOM_GAP_MAX));
                // Never above the work area's middle, whatever the gap.
                let y =
                    (origin.1 + size.1 - WINDOW.1 - gap).max(origin.1 + (size.1 - WINDOW.1) / 2.0);
                ((x, y), true)
            }
            HudPosition::Top | HudPosition::Hidden | HudPosition::Notch => {
                ((x, origin.1 + TOP_OFFSET), false)
            }
        }
    }

    fn ensure_window(app: &tauri::AppHandle) -> Result<(), Error> {
        if app.get_webview_window(LABEL).is_some() {
            return Ok(());
        }
        let window =
            tauri::WebviewWindowBuilder::new(app, LABEL, tauri::WebviewUrl::App(URL.into()))
                .title("Dictation")
                .inner_size(WINDOW.0, WINDOW.1)
                .decorations(false)
                .shadow(false)
                .background_color(tauri::window::Color(0, 0, 0, 0))
                .focused(false)
                .focusable(false)
                .visible(false)
                .always_on_top(true)
                .visible_on_all_workspaces(true)
                .skip_taskbar(true)
                .content_protected(true)
                .resizable(false)
                .maximizable(false)
                .minimizable(false)
                .closable(false)
                .disable_drag_drop_handler();
        #[cfg(not(target_os = "macos"))]
        let window = window.transparent(true);
        let window = window.build()?;
        // On Linux only once shown (`place`): asked of a hidden window, tao
        // finds no GDK window to shape and panics on the main thread.
        #[cfg(not(target_os = "linux"))]
        window.set_ignore_cursor_events(true)?;
        #[cfg(target_os = "linux")]
        let _ = window;
        Ok(())
    }

    /// Runs `work` on the main thread, where windowing calls belong (GTK on
    /// Linux), and returns its result.
    fn on_main<T: Send + 'static>(
        app: &tauri::AppHandle,
        work: impl FnOnce() -> Result<T, Error> + Send + 'static,
    ) -> Result<T, Error> {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        app.run_on_main_thread(move || {
            let _ = tx.send(work());
        })?;
        rx.recv()
            .map_err(|_| Error::Hud("main thread reply lost".into()))?
    }
}

#[cfg(test)]
mod tests {
    use super::webview::{Placing, window_origin};
    use crate::events::HudPosition;

    fn at(position: HudPosition, bottom_gap: Option<u16>) -> Placing {
        Placing {
            position,
            follow_pointer: false,
            bottom_gap,
            appearance: None,
        }
    }

    /// A 1920 × 1080 display right of the primary one, its taskbar 48 px
    /// tall at the bottom: Bottom must clear the taskbar, not cover it.
    #[test]
    fn the_web_hud_sits_at_the_top_or_above_the_taskbar() {
        let origin = (1920.0, 0.0);
        let size = (1920.0, 1032.0);
        let place = |placing| window_origin(origin, size, placing, None);
        assert_eq!(
            place(at(HudPosition::Top, None)),
            ((1920.0 + 680.0, 12.0), false)
        );
        assert_eq!(
            place(at(HudPosition::Notch, None)),
            place(at(HudPosition::Top, None))
        );
        assert_eq!(
            place(at(HudPosition::Bottom, None)),
            ((1920.0 + 680.0, 1032.0 - 100.0 - 24.0), true)
        );
        assert_eq!(
            place(at(HudPosition::Bottom, Some(120))),
            ((1920.0 + 680.0, 1032.0 - 100.0 - 120.0), true)
        );
        // Up to 400 points.
        assert_eq!(
            place(at(HudPosition::Bottom, Some(1000))),
            ((1920.0 + 680.0, 1032.0 - 100.0 - 400.0), true)
        );
    }

    /// Beside the pointer the plate hangs under it, flips above it near the
    /// taskbar, and the window never leaves the work area.
    #[test]
    fn the_web_hud_beside_the_pointer_stays_in_the_work_area() {
        let origin = (1920.0, 0.0);
        let size = (1920.0, 1032.0);
        let placing = Placing {
            follow_pointer: true,
            ..at(HudPosition::Bottom, None)
        };
        let place = |pointer| window_origin(origin, size, placing, Some(pointer));
        // The plate's middle 28 + 13 below the pointer, 40 into the window.
        assert_eq!(
            place((2900.0, 500.0)),
            ((2900.0 - 280.0, 500.0 + 41.0 - 40.0), false)
        );
        // Near the bottom, 12 + 13 above it, 60 into the window.
        assert_eq!(
            place((2900.0, 1010.0)),
            ((2900.0 - 280.0, 1010.0 - 25.0 - 60.0), true)
        );
        assert_eq!(place((1925.0, 2.0)), ((1920.0, 3.0), false));
    }
}
