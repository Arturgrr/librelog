//! Recording with Capture's recorder on Linux: the desktop's portal and GStreamer.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anlg_annotate_engine::overlay::{Screen, Stream};
use anlg_annotate_engine::{AnnotateError, Recorder};
use serde_json::Value;
use tauri_plugin_capture::recorder::{
    AreaPicker, Cancel, Desktop, Events, Gst, Leftovers, Parts, Picked,
    Recorder as CaptureRecorder, Tools,
};

use crate::gstreamer::Gstreamer;

struct Capture {
    recorder: CaptureRecorder,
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

pub(crate) fn recorder(
    app: &tauri::AppHandle<tauri::Wry>,
    token_file: &Path,
) -> std::io::Result<Recorder> {
    let desktop = Arc::new(Desktop::new()?);
    let gst: Arc<dyn Gst> = Arc::new(Tools::default());
    let events = Arc::new(Events::default());
    let recorder = CaptureRecorder::new(Parts {
        shots: desktop.clone(),
        leftovers: Leftovers::default(),
        cast: desktop,
        gst: gst.clone(),
        picker: Arc::new(CaptureArea(app.clone())),
        events: events.clone(),
        token_file: token_file.to_path_buf(),
        // As Capture's: the longest wait for an encoder's first bytes.
        probe: Duration::from_secs(5),
        tick: Duration::from_millis(100),
    });
    Ok(Recorder {
        screen: Arc::new(Capture { recorder, events }),
        decoder: Arc::new(Gstreamer(gst)),
    })
}
