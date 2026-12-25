//! What the frontend sends and gets back.

use std::collections::BTreeMap;

use anlg_capture_core::{Entry, Kind};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum CaptureMode {
    /// The selector, starting in area mode.
    Area,
    /// The selector, starting in window mode.
    Window,
    /// The display under the pointer, without a selector for screenshots.
    Fullscreen,
}

impl CaptureMode {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Area => "area",
            Self::Window => "window",
            Self::Fullscreen => "fullscreen",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum ImageFormat {
    Png,
    Jpeg,
}

impl From<ImageFormat> for anlg_capture_core::ImageFormat {
    fn from(format: ImageFormat) -> Self {
        match format {
            ImageFormat::Png => Self::Png,
            ImageFormat::Jpeg => Self::Jpeg,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum RecordingOutput {
    Mp4,
    Gif,
}

/// The overlays' and cards' words in the app's language; one left out stays
/// English.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", default)]
pub struct CaptureLabels {
    pub area_hint: Option<String>,
    pub window_hint: Option<String>,
    pub discard_question: Option<String>,
    pub discard: Option<String>,
    pub keep: Option<String>,
    pub copy: Option<String>,
    pub save: Option<String>,
    pub show: Option<String>,
    pub edit: Option<String>,
    pub close: Option<String>,
    /// Attaches the capture to the meeting being recorded.
    #[serde(default)]
    pub attach: Option<String>,
    /// The same button once it is attached.
    #[serde(default)]
    pub attached: Option<String>,
    /// The words of the selector's bar and the recording's controls on
    /// macOS, by the names `CaptureBarLabels` gives them (`system_audio`).
    pub bar: BTreeMap<String, String>,
}

fn or(label: &Option<String>, english: &str) -> String {
    label
        .as_deref()
        .filter(|label| !label.trim().is_empty())
        .unwrap_or(english)
        .to_owned()
}

impl CaptureLabels {
    pub(crate) fn screenshot_json(&self) -> serde_json::Value {
        serde_json::json!({
            "area_hint": or(&self.area_hint, "Drag to capture · Space for a window · Esc to cancel"),
            "window_hint": or(&self.window_hint, "Click a window · Space for an area · Esc to cancel"),
            "bar": self.bar,
        })
    }

    pub(crate) fn recording_json(&self) -> serde_json::Value {
        serde_json::json!({
            "area_hint": or(
                &self.area_hint,
                "Drag to record · Space for a window · Return for the whole screen · Esc to cancel",
            ),
            "window_hint": or(&self.window_hint, "Click a window · Space for an area · Esc to cancel"),
            "discard_question": or(&self.discard_question, "Discard?"),
            "discard": or(&self.discard, "Discard"),
            "keep": or(&self.keep, "Keep"),
            "bar": self.bar,
        })
    }

    pub(crate) fn card_json(&self) -> serde_json::Value {
        serde_json::json!({
            "copy": or(&self.copy, "Copy"),
            "save": or(&self.save, "Save"),
            "show": or(&self.show, "Show in Finder"),
            "edit": or(&self.edit, "Edit"),
            "close": or(&self.close, "Close"),
            "attach": or(&self.attach, "Attach to the meeting"),
            "attached": or(&self.attached, "Attached to the meeting"),
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ScreenshotRequest {
    pub mode: CaptureMode,
    pub format: ImageFormat,
    pub show_cursor: bool,
    /// Put it on the clipboard.
    pub copy: bool,
    /// Where to save it: null keeps it in the library only, empty is the
    /// user's Downloads, anything else must be an absolute folder.
    pub save_dir: Option<String>,
    /// The folder the card's Save moves a library capture to (the
    /// `capture_folder` setting); null or empty is Downloads.
    pub folder: Option<String>,
    pub show_card: bool,
    pub labels: CaptureLabels,
    /// The selector shows its bar, to choose another kind of capture (macOS).
    #[serde(default)]
    pub bar: bool,
    /// A drawn area stays up to be adjusted before it is taken.
    #[serde(default)]
    pub adjust: bool,
}

/// The switches of the selector's bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RecordingOptions {
    pub microphone: bool,
    #[serde(alias = "system_audio")]
    pub system_audio: bool,
    pub camera: bool,
    #[serde(alias = "countdown_s")]
    pub countdown_s: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RecordingRequest {
    pub mode: CaptureMode,
    pub output: RecordingOutput,
    /// 30 or 60.
    pub fps: u32,
    pub show_cursor: bool,
    pub microphone: bool,
    pub system_audio: bool,
    /// 0 or 3.
    pub countdown_s: u32,
    pub gif_fps: u32,
    pub gif_max_width: u32,
    pub copy: bool,
    /// As in [`ScreenshotRequest::save_dir`].
    pub save_dir: Option<String>,
    /// As in [`ScreenshotRequest::folder`].
    pub folder: Option<String>,
    pub show_card: bool,
    pub labels: CaptureLabels,
    /// A longer limit than the usual 30 minutes, for a meeting's screen recording; at most
    /// [`crate::MAX_LONG_RECORDING_S`].
    #[serde(default)]
    pub max_duration_s: Option<u32>,
    /// Share of the screen's pixels the movie keeps, from 0.25 to 1; none
    /// for all of them.
    #[serde(default)]
    pub scale: Option<f64>,
    /// The movie's height at most, in pixels (720, 1080, 1440, 2160…); none
    /// for the screen's own.
    #[serde(default)]
    pub max_height: Option<u32>,
    #[serde(default)]
    pub codec: VideoCodec,
    /// The camera's picture over the movie (macOS).
    #[serde(default)]
    pub camera: bool,
    /// The selector shows its bar, and a drawn area stays up to be adjusted
    /// before it records.
    #[serde(default)]
    pub bar: bool,
    /// Keep the camera and the two sounds apart too, for the editor (macOS).
    #[serde(default)]
    pub separate_tracks: bool,
    /// Keep the shortcuts used, never what is typed (macOS, with
    /// Accessibility).
    #[serde(default)]
    pub record_keys: bool,
    /// The modifiers that draw on the screen while held alone, such as
    /// `Shift` (macOS); none turns drawing off.
    #[serde(default)]
    pub draw_keys: Vec<String>,
}

/// How a movie is compressed. HEVC makes smaller files at the same quality,
/// but older players and some sites cannot open it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum VideoCodec {
    #[default]
    H264,
    Hevc,
}

impl VideoCodec {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::H264 => "h264",
            Self::Hevc => "hevc",
        }
    }
}

/// The movie's pixel size for a `width`×`height` capture: scaled by
/// `scale` (0.25 to 1), then down to `max_height` if taller, keeping the
/// shape and even sides as encoders want. Never scaled up.
pub fn recording_size(
    width: u32,
    height: u32,
    scale: Option<f64>,
    max_height: Option<u32>,
) -> (u32, u32) {
    let mut factor = scale
        .filter(|scale| scale.is_finite())
        .map_or(1.0, |scale| scale.clamp(0.25, 1.0));
    if let Some(max_height) = max_height.filter(|max| *max >= 2)
        && f64::from(height) * factor > f64::from(max_height)
    {
        factor = f64::from(max_height) / f64::from(height.max(1));
    }
    let even = |value: u32| (((f64::from(value) * factor).round() as u32) & !1).max(2);
    (even(width), even(height))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum CaptureKind {
    Screenshot,
    Video,
    Gif,
}

impl From<Kind> for CaptureKind {
    fn from(kind: Kind) -> Self {
        match kind {
            Kind::Screenshot => Self::Screenshot,
            Kind::Video => Self::Video,
            Kind::Gif => Self::Gif,
        }
    }
}

/// A capture in the list, newest first.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CaptureEntry {
    /// `cap-<createdMs>-<4 hex>`.
    pub id: String,
    pub kind: CaptureKind,
    pub path: String,
    /// Empty when no thumbnail could be made.
    pub thumbnail_path: String,
    pub created_ms: i64,
    /// Pixels.
    pub width: u32,
    pub height: u32,
    /// Pixels a point.
    pub scale: f64,
    /// 0 for screenshots.
    pub duration_ms: u64,
    pub bytes: u64,
    /// The file is in the library, not saved to a folder of the user's.
    pub in_library: bool,
}

impl From<Entry> for CaptureEntry {
    fn from(entry: Entry) -> Self {
        Self {
            id: entry.id,
            kind: entry.kind.into(),
            path: entry.path,
            thumbnail_path: entry.thumbnail_path,
            created_ms: entry.created_ms,
            width: entry.width,
            height: entry.height,
            scale: entry.scale,
            duration_ms: entry.duration_ms,
            bytes: entry.bytes,
            in_library: entry.in_library,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum CaptureOutcome {
    Captured {
        entry: CaptureEntry,
    },
    Cancelled,
    /// The selector's bar chose another kind: start that one instead.
    Switched {
        to: CaptureKind,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum RecordingStart {
    Recording {
        output: RecordingOutput,
        /// The bar's switches as the user left them; null without a bar.
        options: Option<RecordingOptions>,
    },
    Cancelled,
    /// The selector's bar chose a screenshot: take one instead.
    Switched {
        to: CaptureKind,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum CapturePhase {
    Idle,
    /// A selector, or a recording's countdown, is up.
    Selecting,
    Recording,
    /// Saving a screenshot or finishing a recording.
    Finishing,
}

#[derive(Clone, Debug, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CaptureStatus {
    /// False where nothing captures (Windows).
    pub available: bool,
    pub phase: CapturePhase,
    /// How long the recording has run; 0 otherwise.
    pub elapsed_ms: u64,
}

/// Which of macOS's own screenshot shortcuts are on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SystemShortcuts {
    /// ⌘⇧4.
    pub area: bool,
    /// ⌘⇧3.
    pub fullscreen: bool,
    /// ⌘⇧5.
    pub options: bool,
    /// Librelog turned them off and remembers how they were.
    pub replaced: bool,
}

/// A card's words in the app's language.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", default)]
pub struct CardLabels {
    pub copy: String,
    pub save: String,
    /// Shows a saved capture in the file manager.
    pub show: String,
    pub edit: String,
    pub close: String,
    pub attach: String,
    pub attached: String,
}

/// A card in the Linux card window.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CaptureCard {
    pub id: String,
    /// `screenshot`, `video`, `gif` or `annotation`.
    pub kind: String,
    /// Empty when there is none.
    pub thumbnail_path: String,
    /// In the user's folder (its button shows it), not only the library.
    pub saved: bool,
    pub duration_ms: u64,
    /// Made during a meeting, so its card has the pin that attaches it.
    pub attach: bool,
    /// Already attached to that meeting.
    pub attached: bool,
}

/// A finished annotation, for the card it leaves like a capture does. Its
/// buttons come back as [`crate::CaptureEvent::AnnotationCard`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AnnotationCard {
    pub id: String,
    /// The picture the card shows and dragging it carries.
    pub path: String,
    pub duration_ms: u64,
    /// The meeting being recorded when the annotation started.
    pub meeting: Option<String>,
    pub labels: CaptureLabels,
}

/// The cards up on Linux, newest first: what the card window shows. Sent
/// whenever it changes.
#[derive(
    Clone, Debug, Default, PartialEq, Serialize, Deserialize, specta::Type, tauri_specta::Event,
)]
#[serde(rename_all = "camelCase")]
pub struct CaptureCards {
    pub cards: Vec<CaptureCard>,
    pub labels: CardLabels,
}

/// Pixels of the area selector's picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AreaRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// What the Linux area selector shows: the frozen picture of every
/// monitor, the part of it under the selector's own monitor, and the hint.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AreaFrame {
    pub image_path: String,
    pub image_width: u32,
    pub image_height: u32,
    pub region: AreaRect,
    pub hint: String,
}

/// What the user did in the Linux area selector. An area is in the
/// picture's pixels.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum AreaChoice {
    Area {
        x: u32,
        y: u32,
        width: u32,
        height: u32,
    },
    /// The whole screen.
    Whole,
    /// A window instead, picked in the desktop's dialog.
    Window,
    Cancel,
}

#[cfg(test)]
mod recording_size_tests {
    use super::recording_size;

    #[test]
    fn a_movie_is_scaled_then_capped_and_never_grows() {
        assert_eq!(recording_size(2880, 1800, None, None), (2880, 1800));
        assert_eq!(recording_size(2880, 1800, Some(0.5), None), (1440, 900));
        assert_eq!(recording_size(2880, 1800, None, Some(1080)), (1728, 1080));
        assert_eq!(
            recording_size(2880, 1800, Some(0.5), Some(1080)),
            (1440, 900)
        );
        assert_eq!(recording_size(1280, 720, None, Some(2160)), (1280, 720));
        assert_eq!(recording_size(1281, 721, Some(9.0), None), (1280, 720));
        assert_eq!(recording_size(1000, 1000, Some(0.01), None), (250, 250));
    }
}
