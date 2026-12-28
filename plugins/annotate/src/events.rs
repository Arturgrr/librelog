use anlg_annotate_engine as engine;
use anlg_annotate_engine::{CapsuleLabels, CapsuleStage, InkMode, Stopped};
use serde::{Deserialize, Serialize};

/// What the recording did by itself or through its capsule.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum AnnotateEvent {
    /// The capsule's stop, the 20-minute cap or a failed stream ended the
    /// recording; it waits for `finalize`.
    Stopped { stopped: Stopped },
    /// The capsule's Discard: the recording and its folder are gone.
    Discarded,
    /// Ink came on or went off from the capsule's pen, Escape or idling.
    Ink { on: bool },
    /// Ending the recording failed; the session is idle again.
    Failed { message: String },
    /// The narration's microphone stopped (`heard` false) while recording,
    /// or opened again after stopping or failing to open. The screen keeps
    /// recording either way.
    Narration { heard: bool },
}

/// What the ink overlay and the capsule show while recording on Linux.
#[derive(Clone, Debug, Default, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct AnnotateSurface {
    pub stage: CapsuleStage,
    pub ink: InkMode,
    pub pen_on: bool,
    /// The overlay is up: the pen can draw.
    pub drawable: bool,
    /// The capsule asks "Discard?".
    pub asking: bool,
    pub started_wall_ms: i64,
    /// The narration's microphone isn't recording: it was off, failed to
    /// open or stopped.
    pub unheard: bool,
    /// The ink's colour as `#rrggbb`; red when null.
    pub ink_color: Option<String>,
    pub labels: CapsuleLabels,
}

/// The narration's level on a meter, 0 to 1, about 25 times a second while
/// the microphone hears: for the Linux capsule.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct AnnotateLevel {
    pub level: f32,
}

impl From<engine::AnnotateEvent> for AnnotateEvent {
    fn from(event: engine::AnnotateEvent) -> Self {
        match event {
            engine::AnnotateEvent::Stopped { stopped } => Self::Stopped { stopped },
            engine::AnnotateEvent::Discarded => Self::Discarded,
            engine::AnnotateEvent::Ink { on } => Self::Ink { on },
            engine::AnnotateEvent::Failed { message } => Self::Failed { message },
            engine::AnnotateEvent::Narration { heard } => Self::Narration { heard },
        }
    }
}

impl From<engine::AnnotateSurface> for AnnotateSurface {
    fn from(surface: engine::AnnotateSurface) -> Self {
        Self {
            stage: surface.stage,
            ink: surface.ink,
            pen_on: surface.pen_on,
            drawable: surface.drawable,
            asking: surface.asking,
            started_wall_ms: surface.started_wall_ms,
            unheard: surface.unheard,
            ink_color: surface.ink_color,
            labels: surface.labels,
        }
    }
}
