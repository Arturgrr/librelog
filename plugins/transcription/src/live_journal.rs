use std::sync::Arc;

use anlg_db_app::{AppendOutcome, LiveTranscriptInsert};
use anlg_meeting_transcripts::{
    EventSink, JournalStore, JournalStoreHandle, LiveJournalRegistry, LiveTranscriptJournal,
};
use futures_util::future::BoxFuture;
use tauri::Manager;
use tauri_specta::Event;

use crate::{LiveTranscriptPersistenceEvent, LiveTranscriptTarget};

pub(crate) fn register_app_journal<R: tauri::Runtime>(
    registry: &LiveJournalRegistry,
    app: tauri::AppHandle<R>,
    session_id: String,
    target: LiveTranscriptTarget,
) -> Result<(LiveTranscriptJournal, Option<LiveTranscriptJournal>), String> {
    let store: JournalStoreHandle = Arc::new(AppJournalStore(app.clone()));
    let event_app = app;
    let event_sink: EventSink = Arc::new(move |status| {
        if let Some(registry) = event_app.try_state::<crate::CaptureGapRegistry>() {
            if status.error.is_some() {
                registry.persistence_failed(&status.session_id, crate::capture_gaps::unix_now_ms());
            } else if let Some(persisted_through_ms) = status.persisted_through_ms {
                registry.persisted_through(&status.session_id, persisted_through_ms);
            }
        }
        if let Err(error) = (LiveTranscriptPersistenceEvent { status }).emit(&event_app) {
            tracing::error!(?error, "failed_to_emit_live_transcript_persistence_event");
        }
    });
    registry.register(session_id, target, store, event_sink)
}

struct AppJournalStore<R: tauri::Runtime>(tauri::AppHandle<R>);

impl<R: tauri::Runtime> JournalStore for AppJournalStore<R> {
    fn append(
        &self,
        target: LiveTranscriptInsert,
        delta_jsons: Vec<String>,
    ) -> BoxFuture<'static, Result<AppendOutcome, String>> {
        let app = self.0.clone();
        Box::pin(async move {
            let runtime = app
                .try_state::<tauri_plugin_db::ManagedState>()
                .map(|state| state.inner().clone())
                .ok_or_else(|| "database is not ready yet".to_string())?;
            runtime.pool().append(target, delta_jsons).await
        })
    }
}
