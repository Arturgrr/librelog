//! The autocomplete suggestion drawn at the caret: a native panel on macOS, and a small
//! click-through page elsewhere (`apps/desktop/autocomplete.html`), as the dictation indicator.

#[cfg(target_os = "macos")]
pub fn show<R: tauri::Runtime>(_app: &tauri::AppHandle<R>, text: &str, key: &str) {
    anlg_dictation_ui_macos::show_suggestion(text, key);
}

#[cfg(not(target_os = "macos"))]
pub use webview::show;

#[cfg(any(test, not(target_os = "macos")))]
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod webview {
    use std::sync::atomic::{AtomicU64, Ordering};

    use tauri::{Emitter, Manager, PhysicalPosition};

    use crate::insertion::CaretBox;

    const LABEL: &str = "autocomplete-overlay";
    const EVENT: &str = "autocomplete:suggestion";
    const SIZE: (f64, f64) = (520.0, 36.0);
    /// Between the caret and the page.
    const GAP: f64 = 4.0;
    /// From the display's foot where the caret can't be placed.
    const FOOT: f64 = 24.0;

    #[derive(Clone, Default, serde::Serialize)]
    struct Suggestion {
        text: String,
        key: String,
        /// Under the caret, rather than in the middle of the display's foot.
        at_caret: bool,
    }

    /// The last suggestion, for a page that was still loading when it was sent.
    static LAST: std::sync::Mutex<Option<Suggestion>> = std::sync::Mutex::new(None);
    /// Counts what was asked to show or hide: a suggestion shows only if nothing was asked for
    /// while its caret was looked for.
    static ASKED: AtomicU64 = AtomicU64::new(0);

    /// Shows `text` with the `key` that takes it, or hides it when empty.
    pub fn show<R: tauri::Runtime>(app: &tauri::AppHandle<R>, text: &str, key: &str) {
        let app = app.clone();
        let text = text.trim().to_owned();
        let key = key.to_owned();
        let asked = ASKED.fetch_add(1, Ordering::SeqCst) + 1;
        if text.is_empty() {
            *LAST.lock().unwrap_or_else(|error| error.into_inner()) = None;
            let hidden = app.clone();
            let _ = app.run_on_main_thread(move || {
                if let Some(window) = hidden.get_webview_window(LABEL) {
                    let _ = window.hide();
                }
            });
            return;
        }
        tauri::async_runtime::spawn(async move {
            let caret = crate::insertion::caret_box().await;
            let suggestion = Suggestion {
                text,
                key,
                at_caret: caret.is_some(),
            };
            let shown = app.clone();
            let _ = app.run_on_main_thread(move || {
                {
                    let mut last = LAST.lock().unwrap_or_else(|error| error.into_inner());
                    if ASKED.load(Ordering::SeqCst) != asked {
                        return;
                    }
                    *last = Some(suggestion.clone());
                }
                if let Err(error) = present(&shown, caret, suggestion) {
                    tracing::warn!(%error, "the autocomplete suggestion could not show");
                }
            });
        });
    }

    fn present<R: tauri::Runtime>(
        app: &tauri::AppHandle<R>,
        caret: Option<CaretBox>,
        suggestion: Suggestion,
    ) -> tauri::Result<()> {
        let window = match app.get_webview_window(LABEL) {
            Some(window) => window,
            None => build(app)?,
        };
        let monitor = caret
            .and_then(|caret| {
                app.monitor_from_point(f64::from(caret.x), f64::from(caret.y))
                    .ok()
                    .flatten()
            })
            .or_else(|| {
                let cursor = app.cursor_position().ok()?;
                app.monitor_from_point(cursor.x, cursor.y).ok().flatten()
            })
            .or_else(|| app.primary_monitor().ok().flatten());
        if let Some(monitor) = monitor {
            let area = monitor.work_area();
            let (x, y) = origin(
                (
                    f64::from(area.position.x),
                    f64::from(area.position.y),
                    f64::from(area.size.width),
                    f64::from(area.size.height),
                ),
                monitor.scale_factor(),
                caret,
            );
            window.set_position(PhysicalPosition::new(x, y))?;
        }
        window.show()?;
        window.set_ignore_cursor_events(true)?;
        app.emit_to(LABEL, EVENT, suggestion)
    }

    /// The page's top-left corner in the work area (`x, y, width, height`), all in physical
    /// pixels: under the caret, or above it at the area's foot.
    pub(super) fn origin(
        (left, top, width, height): (f64, f64, f64, f64),
        scale: f64,
        caret: Option<CaretBox>,
    ) -> (f64, f64) {
        let size = (SIZE.0 * scale, SIZE.1 * scale);
        let Some(caret) = caret else {
            return (
                left + (width - size.0) / 2.0,
                top + height - size.1 - FOOT * scale,
            );
        };
        let x = f64::from(caret.x).min(left + width - size.0).max(left);
        let below = f64::from(caret.y) + f64::from(caret.height) + GAP * scale;
        let y = if below + size.1 <= top + height {
            below
        } else {
            f64::from(caret.y) - GAP * scale - size.1
        };
        (x, y)
    }

    fn build<R: tauri::Runtime>(
        app: &tauri::AppHandle<R>,
    ) -> tauri::Result<tauri::WebviewWindow<R>> {
        let window = tauri::WebviewWindowBuilder::new(
            app,
            LABEL,
            tauri::WebviewUrl::App("autocomplete.html".into()),
        )
        .title("Autocomplete")
        .inner_size(SIZE.0, SIZE.1)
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
        .disable_drag_drop_handler()
        .on_page_load(|window, load| {
            if load.event() == tauri::webview::PageLoadEvent::Finished
                && let Some(last) = LAST
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .clone()
            {
                let _ = window.emit_to(LABEL, EVENT, last);
            }
        });
        #[cfg(not(target_os = "macos"))]
        let window = window.transparent(true);
        window.build()
    }
}

#[cfg(test)]
mod tests {
    use super::webview::origin;
    use crate::insertion::CaretBox;

    #[test]
    fn the_suggestion_stays_on_the_display_beside_the_caret() {
        let area = (0.0, 0.0, 1920.0, 1040.0);
        let caret = |x, y| Some(CaretBox { x, y, height: 20 });
        assert_eq!(origin(area, 1.0, caret(300, 200)), (300.0, 224.0));
        // Near the right edge, and near the foot.
        assert_eq!(origin(area, 1.0, caret(1900, 200)), (1400.0, 224.0));
        assert_eq!(origin(area, 1.0, caret(300, 1010)), (300.0, 970.0));
        assert_eq!(origin(area, 1.0, None), (700.0, 980.0));
    }
}
