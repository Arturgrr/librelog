use std::path::PathBuf;
use std::sync::Arc;

use base64::Engine;
use tauri::Manager;

use crate::{HistoryStatus, MemorySettings, Moment, Recap, ReplaySettings, ScreenHistory, Usage};

type Result<T> = std::result::Result<T, String>;

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// A day of the screen memory, with its recap when there is one.
#[derive(Clone, Debug, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MemoryDay {
    pub moments: Vec<Moment>,
    pub recap: Option<Recap>,
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn status<R: tauri::Runtime>(app: tauri::AppHandle<R>) -> Result<HistoryStatus> {
    Ok(app.state::<Arc<ScreenHistory>>().status())
}

/// Turns the replay on or off, with what it leaves out. On Linux turning it
/// on may show the desktop's sharing dialog.
#[tauri::command]
#[specta::specta]
pub(crate) async fn configure_replay<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    settings: ReplaySettings,
) -> Result<()> {
    app.state::<Arc<ScreenHistory>>().replay.configure(settings);
    Ok(())
}

/// Writes the last seconds of the screen as a movie and returns its path.
#[tauri::command]
#[specta::specta]
pub(crate) async fn save_replay<R: tauri::Runtime>(app: tauri::AppHandle<R>) -> Result<PathBuf> {
    let replay = app.state::<Arc<ScreenHistory>>().replay.clone();
    replay.save().await.map_err(text)
}

/// Where replays are saved; made when missing.
#[tauri::command]
#[specta::specta]
pub(crate) async fn replays_dir<R: tauri::Runtime>(app: tauri::AppHandle<R>) -> Result<PathBuf> {
    let dir = app.state::<Arc<ScreenHistory>>().replay.dir().to_owned();
    crate::private_dir(&dir).map_err(text)?;
    Ok(dir)
}

/// Turns the screen memory on or off, with what it leaves out and how much
/// it keeps; what is over the new limits is deleted.
#[tauri::command]
#[specta::specta]
pub(crate) async fn configure_memory<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    settings: MemorySettings,
) -> Result<()> {
    let memory = app.state::<Arc<ScreenHistory>>().memory.clone();
    memory.configure(settings);
    memory.prune().await.map_err(text)
}

/// Pauses the screen memory until it is resumed or Librelog restarts.
#[tauri::command]
#[specta::specta]
pub(crate) async fn set_memory_paused<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    paused: bool,
) -> Result<()> {
    app.state::<Arc<ScreenHistory>>().memory.set_paused(paused);
    Ok(())
}

/// The moments with every word, newest first, 200 at most; all of them
/// without words. `before` (milliseconds) goes on from an earlier answer.
#[tauri::command]
#[specta::specta]
pub(crate) async fn search_memory<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    words: String,
    before: Option<i64>,
) -> Result<Vec<Moment>> {
    let memory = app.state::<Arc<ScreenHistory>>().memory.clone();
    memory.search(&words, before).await.map_err(text)
}

/// A moment's picture as a data URL; null when it is gone.
#[tauri::command]
#[specta::specta]
pub(crate) async fn memory_picture<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    id: i64,
) -> Result<Option<String>> {
    let memory = app.state::<Arc<ScreenHistory>>().memory.clone();
    let jpeg = memory.picture(id).await.map_err(text)?;
    Ok(jpeg.map(|jpeg| {
        format!(
            "data:image/jpeg;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(jpeg)
        )
    }))
}

/// `day` (`YYYY-MM-DD`), which runs from `from` until `until` in
/// milliseconds: its moments with their whole text, in order, and its recap.
#[tauri::command]
#[specta::specta]
pub(crate) async fn memory_day<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    day: String,
    from: i64,
    until: i64,
) -> Result<MemoryDay> {
    let memory = app.state::<Arc<ScreenHistory>>().memory.clone();
    Ok(MemoryDay {
        moments: memory.between(from, until).await.map_err(text)?,
        recap: memory.recap(&day).await.map_err(text)?,
    })
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn memory_usage<R: tauri::Runtime>(app: tauri::AppHandle<R>) -> Result<Usage> {
    let memory = app.state::<Arc<ScreenHistory>>().memory.clone();
    memory.usage().await.map_err(text)
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn save_recap<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    recap: Recap,
) -> Result<()> {
    let memory = app.state::<Arc<ScreenHistory>>().memory.clone();
    memory.save_recap(&recap).await.map_err(text)
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn delete_moment<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    id: i64,
) -> Result<()> {
    let memory = app.state::<Arc<ScreenHistory>>().memory.clone();
    memory.delete(id).await.map_err(text)
}

/// Deletes every picture, text and recap of the screen memory.
#[tauri::command]
#[specta::specta]
pub(crate) async fn delete_memory<R: tauri::Runtime>(app: tauri::AppHandle<R>) -> Result<()> {
    let memory = app.state::<Arc<ScreenHistory>>().memory.clone();
    memory.delete_all().await.map_err(text)
}
