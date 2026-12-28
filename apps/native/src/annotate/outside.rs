use std::sync::Arc;

use anlg_annotate_engine::{
    CapsuleLabels, Finalized, Listed, Started, Status, Stopped, TranscriptInput, VideoImport,
};
use anlg_annotate_runtime::{Place, ScreenAccess};
use anlg_dictation_core::context::ContextExclusions;
use futures::future::BoxFuture;

use crate::store::{AnnotateChoices, AnnotateKeys, Kept};

pub type Answer<T> = BoxFuture<'static, Result<T, String>>;

/// How the next annotation is recorded.
pub struct Recording {
    pub choices: Arc<AnnotateChoices>,
    pub narrate: bool,
    pub labels: CapsuleLabels,
}

/// A change of the keys that are held, in the order they were asked for.
#[derive(Clone, Debug, PartialEq)]
pub enum Hold {
    Keys(AnnotateKeys),
    /// Something records, so the main shortcut ends it.
    Recording(bool),
    Pen(bool),
    Escape(bool),
}

/// What annotations ask of the rest of the computer. What fails says why as the
/// engine does, in English.
pub trait Outside: Send + Sync {
    fn screen_access(&self) -> Answer<ScreenAccess>;
    fn ask_for_screen(&self) -> Answer<()>;
    fn open_screen_settings(&self) -> Answer<()>;
    fn may_hear(&self) -> BoxFuture<'static, bool>;

    fn start(&self, recording: Recording) -> Answer<Started>;
    fn import(&self, video: VideoImport) -> Answer<Stopped>;
    fn stop(&self) -> Answer<Stopped>;
    fn finalize(&self, id: String, transcript: Option<TranscriptInput>) -> Answer<Finalized>;
    fn cancel(&self) -> Answer<()>;
    fn set_ink(&self, on: bool) -> Result<(), String>;
    fn toggle_pen(&self) -> Result<(), String>;
    fn status(&self) -> Status;
    fn latest(&self) -> Answer<Option<Finalized>>;
    /// The newest first.
    fn list(&self) -> Answer<Vec<Listed>>;
    /// Removes the annotations that are too old, now and every hour.
    fn keep(&self, kept: Kept) -> BoxFuture<'static, ()>;
    /// Discards what records or is being prepared.
    fn shutdown(&self) -> BoxFuture<'static, ()>;

    fn copy(&self, text: String) -> Answer<()>;
    /// Types into the app in front.
    fn insert(&self, text: String) -> Answer<()>;
    fn place_in_front(
        &self,
        exclusions: Option<ContextExclusions>,
    ) -> BoxFuture<'static, Option<Place>>;
    /// Brings the place to the front and pastes the texts, one after the other.
    fn paste_into(&self, texts: Vec<String>, place: Place) -> Answer<()>;

    fn hold(&self, change: Hold);
}
