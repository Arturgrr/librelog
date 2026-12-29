//! The two windows Capture shows on Linux, as Tauri webviews: the card
//! stack in the screen's corner (`/app/capture-cards`) and the frozen-
//! screen area selector (`/app/capture-area`). They are frameless, on top
//! and out of the taskbar, like the app's other overlays, and talk to the
//! plugin through its `cardStack`, `cardPressed`, `cardHovered`,
//! `areaFrame` and `areaChosen` commands.

use std::time::Duration;

use anlg_capture_engine::{CaptureCards, Screens, recorder::Monitor};
use tauri::{AppHandle, LogicalPosition, LogicalSize, Manager, WebviewUrl, WebviewWindowBuilder};

const CARDS_LABEL: &str = "capture-cards";
const AREA_LABEL: &str = "capture-area";
/// The route's card: thumbnail and buttons, in logical pixels.
const CARD_WIDTH: f64 = 288.0;
const CARD_HEIGHT: f64 = 176.0;
const CARD_GAP: f64 = 12.0;
const INSET: f64 = 16.0;
/// How long the main thread may take to build a window.
const BUILD_WITHIN: Duration = Duration::from_secs(10);
/// After the cards window is hidden, for the compositor to take it off the
/// screen before a screenshot.
const UNMAP_DELAY: Duration = Duration::from_millis(150);

fn stack_height(cards: usize) -> f64 {
    let cards = cards as f64;
    cards * CARD_HEIGHT + (cards - 1.0).max(0.0) * CARD_GAP
}

pub fn show_cards(app: &AppHandle, cards: &CaptureCards) {
    let handle = app.clone();
    let count = cards.cards.len();
    let shown = app.run_on_main_thread(move || {
        if count == 0 {
            if let Some(window) = handle.get_webview_window(CARDS_LABEL) {
                let _ = window.hide();
            }
            return;
        }
        let window = match handle.get_webview_window(CARDS_LABEL) {
            Some(window) => window,
            None => match WebviewWindowBuilder::new(
                &handle,
                CARDS_LABEL,
                WebviewUrl::App("app/capture-cards".into()),
            )
            .title("Librelog")
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .resizable(false)
            .maximizable(false)
            .minimizable(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .visible_on_all_workspaces(true)
            .focused(false)
            .focusable(false)
            .visible(false)
            .disable_drag_drop_handler()
            .build()
            {
                Ok(window) => window,
                Err(error) => {
                    tracing::warn!(%error, "capture card window");
                    return;
                }
            },
        };
        let height = stack_height(count);
        let _ = window.set_size(LogicalSize::new(CARD_WIDTH, height));
        let monitor = handle.primary_monitor().ok().flatten().or_else(|| {
            handle
                .available_monitors()
                .ok()
                .and_then(|monitors| monitors.into_iter().next())
        });
        if let Some(monitor) = monitor {
            let scale = monitor.scale_factor();
            let area = monitor.work_area();
            let origin = area.position.to_logical::<f64>(scale);
            let size = area.size.to_logical::<f64>(scale);
            let _ = window.set_position(LogicalPosition::new(
                origin.x + size.width - CARD_WIDTH - INSET,
                origin.y + size.height - height - INSET,
            ));
        }
        let _ = window.show();
    });
    if let Err(error) = shown {
        tracing::warn!(%error, "capture card window");
    }
}

pub fn settle_cards(app: &AppHandle) {
    let handle = app.clone();
    let (sender, receiver) = std::sync::mpsc::channel::<()>();
    // Runs after the hide `show` queued, then gives the compositor a
    // moment to take the window off the screen.
    let queued = app.run_on_main_thread(move || {
        if let Some(window) = handle.get_webview_window(CARDS_LABEL) {
            let _ = window.hide();
        }
        let _ = sender.send(());
    });
    if queued.is_ok() && receiver.recv_timeout(BUILD_WITHIN).is_ok() {
        std::thread::sleep(UNMAP_DELAY);
    }
}

pub fn open_selector(app: &AppHandle) -> Result<(), String> {
    let handle = app.clone();
    let (sender, receiver) = std::sync::mpsc::channel::<Result<(), String>>();
    let queued = app.run_on_main_thread(move || {
        if handle.get_webview_window(AREA_LABEL).is_some() {
            let _ = sender.send(Ok(()));
            return;
        }
        // Opened from a shortcut, the selector brings the shortcut's
        // activation token: without it KWin's focus-stealing prevention
        // may keep the focus where it was, and Return and Escape would
        // go to the app below. The token is set before the window maps.
        let token = anlg_desktop_portal::take_activation_token();
        let built = WebviewWindowBuilder::new(
            &handle,
            AREA_LABEL,
            WebviewUrl::App("app/capture-area".into()),
        )
        .title("Librelog")
        .decorations(false)
        .shadow(false)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .fullscreen(true)
        .focused(true)
        .visible(token.is_none())
        .disable_drag_drop_handler()
        .build();
        if let (Ok(window), Some(token)) = (&built, token) {
            use gtk::prelude::GtkWindowExt;
            if let Ok(gtk_window) = window.gtk_window() {
                gtk_window.set_startup_id(&token);
            }
            let _ = window.show();
            let _ = window.set_focus();
        }
        let _ = sender.send(built.map(drop).map_err(|error| error.to_string()));
    });
    match queued {
        Err(error) => Err(error.to_string()),
        Ok(()) => receiver
            .recv_timeout(BUILD_WITHIN)
            .unwrap_or_else(|_| Err("the window did not open in time".into())),
    }
}

pub fn selector_open(app: &AppHandle) -> bool {
    app.get_webview_window(AREA_LABEL).is_some()
}

pub fn close_selector(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(window) = handle.get_webview_window(AREA_LABEL) {
            let _ = window.destroy();
        }
    });
}

fn monitor(monitor: &tauri::Monitor) -> Monitor {
    Monitor {
        x: monitor.position().x,
        y: monitor.position().y,
        width: monitor.size().width,
        height: monitor.size().height,
        scale: monitor.scale_factor(),
    }
}

pub fn selector_screens(app: &AppHandle) -> Screens {
    let window = app.get_webview_window(AREA_LABEL);
    if let Some(window) = &window
        && let Err(error) = window.set_focus()
    {
        tracing::debug!(%error, "capture area focus");
    }
    Screens {
        all: app
            .available_monitors()
            .map(|monitors| monitors.iter().map(monitor).collect())
            .unwrap_or_default(),
        current: window
            .and_then(|window| window.current_monitor().ok().flatten())
            .map(|this| monitor(&this)),
    }
}
