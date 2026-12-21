use crate::events::*;

pub trait ListenerRuntime: anlg_storage::StorageRuntime {
    fn emit_lifecycle(&self, event: SessionLifecycleEvent);
    fn emit_progress(&self, event: SessionProgressEvent);
    fn emit_error(&self, event: SessionErrorEvent);
    fn emit_data(&self, event: SessionDataEvent);

    /// A voice embedder for labeling speakers live, when the app has one.
    fn live_speaker_embedder(&self) -> Option<Box<dyn crate::SpeakerEmbedder>> {
        None
    }
}
