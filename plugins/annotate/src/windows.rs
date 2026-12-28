//! The ink overlay and the capsule as Tauri windows over the recorded
//! monitor, placed through XWayland on Linux. Both render outside the app's
//! router and gates (`main.tsx` picks them by label), report `surfaceReady`
//! once mounted, and are shown only then. The overlay's input shape is set
//! through GTK on the main thread.

use std::time::Duration;

use anlg_annotate_engine::AnnotateSurface as Surface;
use anlg_annotate_engine::overlay::{
    Built, CAPSULE as CAPSULE_SIZE, Monitor, Moved, Opened, Pane, Taking, Windows,
};
#[cfg(target_os = "linux")]
use gtk::prelude::*;
#[cfg(target_os = "linux")]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tauri::{Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindowBuilder};
use tauri_specta::Event;

use crate::commands::{CAPSULE, INK};
use crate::events::{AnnotateLevel, AnnotateSurface};

/// A main thread this busy gets the windows closed instead.
const MAIN_WITHIN: Duration = Duration::from_secs(5);

type App = tauri::AppHandle<tauri::Wry>;

/// Runs `work` on the main thread, where windows belong, and waits for it.
/// None when it did not run within `MAIN_WITHIN`; it may still run later.
fn on_main<T: Send + 'static>(
    app: &App,
    work: impl FnOnce(&App) -> T + Send + 'static,
) -> Option<T> {
    let (done, answer) = std::sync::mpsc::sync_channel(1);
    let handle = app.clone();
    app.run_on_main_thread(move || {
        let _ = done.send(work(&handle));
    })
    .ok()?;
    answer.recv_timeout(MAIN_WITHIN).ok()
}

fn monitor(monitor: &tauri::Monitor) -> Monitor {
    let work = monitor.work_area();
    Monitor {
        x: monitor.position().x,
        y: monitor.position().y,
        width: monitor.size().width,
        height: monitor.size().height,
        scale: monitor.scale_factor(),
        work: (
            work.position.x,
            work.position.y,
            work.size.width,
            work.size.height,
        ),
    }
}

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// Windows gives the pointer to all of a window or to none of it: the
/// capsule stays above the overlay, so it is still clicked.
#[cfg(target_os = "windows")]
fn input_shape(window: &tauri::WebviewWindow, taking: Option<Taking>) -> Result<(), String> {
    window
        .set_ignore_cursor_events(taking.is_none())
        .map_err(text)
}

/// Its handle, of which Windows only uses 32 bits.
#[cfg(target_os = "windows")]
fn xid(window: &tauri::WebviewWindow) -> Result<u32, String> {
    window
        .hwnd()
        .map(|handle| handle.0 as isize as u32)
        .map_err(text)
}

/// The overlay's input shape through GTK, kept across realizes, and sent
/// to the X server before this returns. `taking` None lets everything
/// through: an empty region, not tao's 1 × 1 one.
#[cfg(target_os = "linux")]
fn input_shape(window: &tauri::WebviewWindow, taking: Option<Taking>) -> Result<(), String> {
    use gtk::cairo::{RectangleInt, Region};
    let gtk_window = window.gtk_window().map_err(text)?;
    let region = match taking {
        None => Region::create(),
        Some(((width, height), (x, y, w, h))) => {
            let region = Region::create_rectangle(&RectangleInt::new(0, 0, width, height));
            region
                .subtract_rectangle(&RectangleInt::new(x, y, w, h))
                .map_err(text)?;
            region
        }
    };
    gtk_window.input_shape_combine_region(Some(&region));
    gtk_window
        .window()
        .ok_or("the overlay has no window yet")?
        .display()
        .sync();
    Ok(())
}

#[cfg(target_os = "linux")]
fn xid(window: &tauri::WebviewWindow) -> Result<u32, String> {
    match window.window_handle().map_err(text)?.as_raw() {
        RawWindowHandle::Xlib(handle) => u32::try_from(handle.window).map_err(text),
        RawWindowHandle::Xcb(handle) => Ok(handle.window.get()),
        _ => Err("the overlay is not an X11 window".into()),
    }
}

/// Hidden, realized, never focused and letting the pointer through before
/// anything can show it.
fn build_ink(app: &App, at: Monitor) -> Result<u32, String> {
    let (width, height) = at.overlay();
    let window = WebviewWindowBuilder::new(app, INK, WebviewUrl::App("app/annotate-ink".into()))
        .title("Librelog")
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .closable(false)
        .always_on_top(true)
        // Out of the movie, where the system can leave a window out.
        .content_protected(true)
        .skip_taskbar(true)
        .visible_on_all_workspaces(true)
        .focused(false)
        .focusable(false)
        .visible(false)
        .position(f64::from(at.x) / at.scale(), f64::from(at.y) / at.scale())
        .inner_size(
            f64::from(width) / at.scale(),
            f64::from(height) / at.scale(),
        )
        .disable_drag_drop_handler()
        .build()
        .map_err(text)?;
    let built = (|| {
        #[cfg(target_os = "linux")]
        {
            let gtk_window = window.gtk_window().map_err(text)?;
            gtk_window.set_accept_focus(false);
            gtk_window.set_focus_on_map(false);
            gtk_window.realize();
        }
        input_shape(&window, None)?;
        xid(&window)
    })();
    if built.is_err() {
        let _ = window.destroy();
    }
    built
}

fn show_ink(app: &App, at: Monitor, moved: Moved) -> Result<(), String> {
    let window = app
        .get_webview_window(INK)
        .ok_or("the ink overlay is gone")?;
    let (width, height) = at.overlay();
    let shown = (|| {
        window
            .set_position(PhysicalPosition::new(at.x, at.y))
            .map_err(text)?;
        window
            .set_size(PhysicalSize::new(width, height))
            .map_err(text)?;
        window.show().map_err(text)?;
        input_shape(&window, None)
    })();
    if let Err(error) = shown {
        let _ = window.destroy();
        return Err(error);
    }
    if let Ok(position) = window.inner_position() {
        moved(position.x, position.y);
    }
    window.on_window_event(move |event| {
        if let tauri::WindowEvent::Moved(position) = event {
            moved(position.x, position.y);
        }
    });
    Ok(())
}

fn build_capsule(app: &App) -> Result<(), String> {
    WebviewWindowBuilder::new(app, CAPSULE, WebviewUrl::App("app/annotate-capsule".into()))
        .title("Librelog")
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .closable(false)
        .always_on_top(true)
        .content_protected(true)
        .skip_taskbar(true)
        .visible_on_all_workspaces(true)
        .focused(false)
        .focusable(false)
        .visible(false)
        .inner_size(CAPSULE_SIZE.0, CAPSULE_SIZE.1)
        .disable_drag_drop_handler()
        .build()
        .map(drop)
        .map_err(text)
}

fn show_capsule(app: &App, (x, y): (i32, i32)) -> Result<(), String> {
    let window = app
        .get_webview_window(CAPSULE)
        .ok_or("the capsule is gone")?;
    let shown = window
        .set_position(PhysicalPosition::new(x, y))
        .and_then(|()| window.show());
    if let Err(error) = shown {
        let _ = window.destroy();
        return Err(error.to_string());
    }
    Ok(())
}

fn destroy(app: &App, label: &str) {
    if let Some(window) = app.get_webview_window(label) {
        let _ = window.destroy();
    }
}

/// The two windows of an annotation.
pub(crate) struct AppWindows(pub App);

impl Windows for AppWindows {
    #[cfg(target_os = "linux")]
    fn placeable(&self) -> bool {
        let set = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
        match std::env::var("GDK_BACKEND") {
            Ok(backend) if !backend.is_empty() => backend.split(',').next() == Some("x11"),
            _ => !set("WAYLAND_DISPLAY") && set("DISPLAY"),
        }
    }

    fn monitors(&self) -> Vec<Monitor> {
        on_main(&self.0, |app| {
            app.available_monitors()
                .map(|monitors| monitors.iter().map(monitor).collect())
                .unwrap_or_default()
        })
        .unwrap_or_default()
    }

    fn build(&self, monitor: &Monitor) -> Option<Built> {
        let at = *monitor;
        on_main(&self.0, move |app| {
            destroy(app, INK);
            destroy(app, CAPSULE);
            Built {
                ink: build_ink(app, at),
                capsule: build_capsule(app),
            }
        })
    }

    fn show(&self, ink: Option<(Monitor, Moved)>, capsule: Option<(i32, i32)>) -> Option<Opened> {
        on_main(&self.0, move |app| Opened {
            ink: match ink {
                Some((at, moved)) => show_ink(app, at, moved),
                None => {
                    destroy(app, INK);
                    Ok(())
                }
            },
            // The capsule second, so it starts above the overlay.
            capsule: match capsule {
                Some(at) => show_capsule(app, at),
                None => {
                    destroy(app, CAPSULE);
                    Ok(())
                }
            },
        })
    }

    fn takes_pointer(&self, taking: Option<Taking>) -> Option<Result<(), String>> {
        on_main(&self.0, move |app| {
            let window = app
                .get_webview_window(INK)
                .ok_or("the ink overlay is gone")?;
            input_shape(&window, taking)
        })
    }

    fn close(&self, panes: &'static [Pane]) -> Option<()> {
        on_main(&self.0, move |app| {
            for pane in panes {
                destroy(
                    app,
                    match pane {
                        Pane::Ink => INK,
                        Pane::Capsule => CAPSULE,
                    },
                );
            }
        })
    }

    fn publish(&self, surface: &Surface) {
        if let Err(error) = AnnotateSurface::from(surface.clone()).emit(&self.0) {
            tracing::warn!(%error, "annotate surface");
        }
    }

    fn level(&self, level: f32) {
        // Only the capsule shows it, 25 times a second.
        let event = AnnotateLevel { level };
        if let Err(error) = event.emit_to(&self.0, CAPSULE) {
            tracing::debug!(%error, "annotate level");
        }
    }
}
