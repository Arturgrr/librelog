use anlg_capture_engine as capture;
use anlg_capture_engine::{
    AnnotationCardAction, CaptureCard, CaptureEntry, CardActionKind, CardLabels, RecordingOutput,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum CaptureEvent {
    /// A capture was saved, indexed and, per its request, copied and shown
    /// on a card.
    Captured {
        entry: CaptureEntry,
    },
    RecordingStarted {
        output: RecordingOutput,
    },
    /// The recording ended without the frontend asking: `stop` (the
    /// capsule's stop), `cap` (the length limit) or `stream_error`, each
    /// followed by `captured` (or `failed`) once it is finished; or
    /// `discarded` (the capsule's discard), after which nothing follows.
    RecordingStopped {
        reason: String,
    },
    /// Something after the capture failed: finishing a recording on its own,
    /// copying, a card's button, or making the GIF (then the movie is kept).
    Failed {
        message: String,
    },
    CardAction {
        id: String,
        action: CardActionKind,
    },
    /// A card's pin: `entry` goes into `meeting`, a session's id. It is in
    /// the user's folder by now; `card_attached` tells the card it is done.
    Attach {
        entry: CaptureEntry,
        meeting: String,
    },
    AnnotationCard {
        id: String,
        action: AnnotationCardAction,
        meeting: Option<String>,
    },
}

impl From<capture::CaptureEvent> for CaptureEvent {
    fn from(event: capture::CaptureEvent) -> Self {
        use capture::CaptureEvent as Event;
        match event {
            Event::Captured { entry } => Self::Captured { entry },
            Event::RecordingStarted { output } => Self::RecordingStarted { output },
            Event::RecordingStopped { reason } => Self::RecordingStopped { reason },
            Event::Failed { message } => Self::Failed { message },
            Event::CardAction { id, action } => Self::CardAction { id, action },
            Event::Attach { entry, meeting } => Self::Attach { entry, meeting },
            Event::AnnotationCard {
                id,
                action,
                meeting,
            } => Self::AnnotationCard {
                id,
                action,
                meeting,
            },
        }
    }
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

impl From<capture::CaptureCards> for CaptureCards {
    fn from(cards: capture::CaptureCards) -> Self {
        Self {
            cards: cards.cards,
            labels: cards.labels,
        }
    }
}
