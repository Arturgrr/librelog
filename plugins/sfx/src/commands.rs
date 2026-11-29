use crate::{AppSounds, DictationCue, SfxPluginExt, SoundSet};

/// The longest `play` waits for a sound to start.
const MAX_START: std::time::Duration = std::time::Duration::from_millis(500);

async fn started(started: std::sync::mpsc::Receiver<()>) -> bool {
    tauri::async_runtime::spawn_blocking(move || started.recv_timeout(MAX_START).is_ok())
        .await
        .unwrap_or(false)
}

// Resolves once the sound plays, so the caller knows when it is heard, or
// once it never will; at the latest after `MAX_START`.
#[tauri::command]
#[specta::specta]
pub async fn play<R: tauri::Runtime>(app: tauri::AppHandle<R>, sfx: AppSounds) {
    started(app.sfx().play(sfx)).await;
}

#[tauri::command]
#[specta::specta]
pub async fn stop<R: tauri::Runtime>(app: tauri::AppHandle<R>, sfx: AppSounds) {
    app.sfx().stop(sfx)
}

#[tauri::command]
#[specta::specta]
pub async fn set_volume<R: tauri::Runtime>(app: tauri::AppHandle<R>, sfx: AppSounds, volume: f32) {
    app.sfx().set_volume(sfx, volume)
}

/// Like `play`, for one of dictation's cues; resolves whether it played,
/// which it does not when the set has no sound for the cue.
#[tauri::command]
#[specta::specta]
pub async fn play_cue(set: SoundSet, cue: DictationCue, volume: f32) -> bool {
    match crate::play_cue(set, cue, volume) {
        Some(receiver) => started(receiver).await,
        None => false,
    }
}

#[tauri::command]
#[specta::specta]
pub async fn preview_set(set: SoundSet, volume: f32) {
    crate::preview(set, volume)
}
