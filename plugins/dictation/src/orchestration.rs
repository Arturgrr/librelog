//! The app's dictation state (`dictation-runtime`) behind commands: a window attaches as the
//! one that carries out its effects, sends events and gets each one's effects back in the same
//! call, so none is lost or reordered on its way. Every change is also told to all windows.

use std::sync::Mutex;

use anlg_dictation_runtime::{
    DictationAttached, DictationEffect, DictationEvent, DictationSnapshot, Runtime,
};
use tauri_specta::Event;

#[derive(Default)]
pub(crate) struct Orchestration(Mutex<Runtime>);

impl Orchestration {
    fn with<T>(
        &self,
        app: &tauri::AppHandle<impl tauri::Runtime>,
        run: impl FnOnce(&mut Runtime) -> T,
    ) -> T {
        let mut runtime = self.0.lock().unwrap_or_else(|error| error.into_inner());
        let before = runtime.snapshot().revision;
        let result = run(&mut runtime);
        let snapshot = runtime.snapshot();
        // Told outside the lock; `revision` puts snapshots that cross in order.
        drop(runtime);
        if snapshot.revision != before {
            let _ = DictationStatusEvent { snapshot }.emit(app);
        }
        result
    }
}

/// What dictation is doing changed.
#[derive(Clone, serde::Serialize, serde::Deserialize, specta::Type, tauri_specta::Event)]
pub struct DictationStatusEvent {
    pub snapshot: DictationSnapshot,
}

/// Makes the calling window the one that carries out dictation's effects, with its recordings
/// under `owner`, and hands back what the window before it left under way.
#[tauri::command]
#[specta::specta]
pub(crate) async fn attach_dictation<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    state: tauri::State<'_, Orchestration>,
    owner: String,
) -> Result<DictationAttached, String> {
    Ok(state.with(&app, |runtime| runtime.attach(owner)))
}

/// Applies `events` in order and returns their effects, to carry out in order; `None` once
/// another window has attached. Send one call at a time: calls may be handled out of order.
#[tauri::command]
#[specta::specta]
pub(crate) async fn dispatch_dictation<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    state: tauri::State<'_, Orchestration>,
    executor: u32,
    events: Vec<DictationEvent>,
) -> Result<Option<Vec<DictationEffect>>, String> {
    Ok(state.with(&app, |runtime| runtime.dispatch(executor, events)))
}

/// What dictation is doing now, for a window that has only just begun to listen.
#[tauri::command]
#[specta::specta]
pub(crate) async fn dictation_snapshot<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    state: tauri::State<'_, Orchestration>,
) -> Result<DictationSnapshot, String> {
    Ok(state.with(&app, |runtime| runtime.snapshot()))
}
