//! Recording with Capture's recorder on Linux: the desktop's portal and GStreamer.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anlg_annotate_macos::AnnotateError;
use serde_json::Value;
use tauri_plugin_capture::recorder::{
    AreaPicker, Cancel, Desktop, Events, Gst, Leftovers, Parts, Picked, Recorder, Tools,
};

use super::gstreamer::Gstreamer;
use super::windows::Windows;
use super::{Overlay, Screen, Stream, x11, x11_pointer};
use crate::audio::HostClock;

const TOKEN_FILE: &str = "screencast-token";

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
        self.recorder.stream().map(|stream| Stream {
            size: stream.size,
            position: stream.position,
        })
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

/// Whether windows can be placed and kept on top: X11, or XWayland.
fn placeable() -> bool {
    let set = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    match std::env::var("GDK_BACKEND") {
        Ok(backend) if !backend.is_empty() => backend.split(',').next() == Some("x11"),
        _ => !set("WAYLAND_DISPLAY") && set("DISPLAY"),
    }
}

/// The real one; `root` is the annotations folder, where the portal's
/// token for the chosen screen is kept.
pub fn desktop(app: tauri::AppHandle<tauri::Wry>, root: &Path) -> std::io::Result<Overlay> {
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
    let overlay = Overlay::new(
        Arc::new(Capture { recorder, events }),
        Arc::new(Gstreamer(gst)),
        Arc::new(Windows::new(app, Arc::new(x11::Server))),
        Arc::new(HostClock),
        placeable(),
        root.join(TOKEN_FILE),
    );
    if x11_pointer::followed() {
        match x11_pointer::Server::connect() {
            Ok(server) => *overlay.mouse() = Some(Arc::new(server)),
            Err(error) => tracing::warn!(%error, "annotate: following the pointer"),
        }
    }
    Ok(overlay)
}
