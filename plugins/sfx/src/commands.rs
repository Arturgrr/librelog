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

/// Where dictation's sounds play: an output by its name, or the default.
#[tauri::command]
#[specta::specta]
pub async fn set_cue_output(name: Option<String>) {
    crate::set_output(name)
}

/// The outputs dictation's sounds can play on, by name.
#[tauri::command]
#[specta::specta]
pub async fn list_outputs() -> Vec<String> {
    tauri::async_runtime::spawn_blocking(anlg_audio_utils::output_device_names)
        .await
        .unwrap_or_default()
}

/// The person's own sound for `cue` in the Custom set, or none.
#[tauri::command]
#[specta::specta]
pub async fn set_custom_cue_sound(cue: DictationCue, path: Option<String>) -> Result<(), String> {
    crate::set_custom_sound(cue, path.as_deref().map(std::path::Path::new))
}

/// Whether `speak` has a voice here: only on Linux, with Speech Dispatcher or
/// eSpeak NG. Elsewhere the webview speaks.
#[tauri::command]
#[specta::specta]
pub async fn can_speak() -> bool {
    crate::speak::can_speak()
}

/// Reads `text` aloud in `language`, such as `pt`; resolves once it ends or
/// `stop_speaking` stops it.
#[tauri::command]
#[specta::specta]
pub async fn speak(text: String, language: String) -> Result<(), String> {
    crate::speak::speak(&text, &language).await
}

#[tauri::command]
#[specta::specta]
pub async fn stop_speaking() {
    crate::speak::stop()
}
