use std::collections::HashMap;

use anlg_capture_runtime::{BarOptions, Settings as CaptureSettings};
use anlg_db_core::Db;
use anlg_fs_sync_core::FsSyncCore;
use anlg_note_library::captures::{self, MeetingCapture};
use serde_json::Value;

use super::{dictation::shortcuts_of, files::NoteFiles, folders, load_files, settings::Settings};

/// What the settings say about screenshots and recordings of the screen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CaptureChoices {
    pub on: bool,
    /// Captures can be put in folders.
    pub folders: bool,
    /// The editor closes once its picture is copied.
    pub close_after_copy: bool,
    pub settings: CaptureSettings,
    pub keys: CaptureKeys,
}

/// The shortcuts of each thing, of which the first is the main one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CaptureKeys {
    pub area: Vec<String>,
    pub fullscreen: Vec<String>,
    pub window: Vec<String>,
    pub record: Vec<String>,
    pub gif: Vec<String>,
}

impl CaptureChoices {
    pub async fn load(db: &Db) -> anyhow::Result<Self> {
        let it = Settings::load(db).await?;
        let keys = |key| shortcuts_of(&it, key, false);
        let settings = CaptureSettings {
            copy: it.is_on("capture_copy_to_clipboard"),
            save_to_folder: it.is_on("capture_save_to_folder"),
            folder: it.text("capture_folder"),
            show_card: it.is_on("capture_show_card"),
            open_editor: it.is_on("capture_open_editor"),
            image_format: it.text("capture_image_format"),
            show_cursor: it.is_on("capture_show_cursor"),
            record_fps: it.number("capture_record_fps") as u32,
            record_scale: it.number("capture_record_scale"),
            record_max_height: it.number("capture_record_max_height") as u32,
            record_codec: it.text("capture_record_codec"),
            record_cursor: it.is_on("capture_record_cursor"),
            microphone: it.is_on("capture_record_microphone"),
            system_audio: it.is_on("capture_record_system_audio"),
            countdown: it.number("capture_record_countdown") as u32,
            gif_fps: it.number("capture_gif_fps") as u32,
            gif_max_width: it.number("capture_gif_max_width") as u32,
            camera: it.is_on("capture_record_camera"),
            separate_tracks: true,
            record_keys: it.is_on("capture_record_keys"),
            draw_keys: keys("capture_draw_shortcut"),
            bar: true,
            adjust_area: it.is_on("capture_adjust_area"),
        };
        Ok(Self {
            on: it.is_on("capture_enabled"),
            folders: it.is_on("tag_captures_and_dictations"),
            close_after_copy: it.is_on("capture_close_after_copy"),
            settings: if cfg!(target_os = "linux") {
                settings.for_linux()
            } else {
                settings
            },
            keys: CaptureKeys {
                area: keys("capture_shortcut_area"),
                fullscreen: keys("capture_shortcut_fullscreen"),
                window: keys("capture_shortcut_window"),
                record: keys("capture_shortcut_record"),
                gif: keys("capture_shortcut_gif"),
            },
        })
    }
}

/// The switches of the selector's bar, as they were left for the next one.
pub async fn save_capture_options(db: &Db, options: BarOptions) -> anyhow::Result<()> {
    let values: [(&str, Value); 4] = [
        ("capture_record_microphone", options.microphone.into()),
        ("capture_record_system_audio", options.system_audio.into()),
        ("capture_record_camera", options.camera.into()),
        ("capture_record_countdown", options.countdown_s.into()),
    ];
    for (key, value) in values {
        super::set_setting(db, key, value).await?;
    }
    Ok(())
}

/// The folders of every capture and annotation that is in one.
pub async fn capture_folders(db: &Db) -> anyhow::Result<HashMap<String, Vec<String>>> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT item_id, folder_path FROM item_folders
         WHERE item_type = 'capture' ORDER BY folder_path COLLATE NOCASE",
    )
    .fetch_all(db.pool())
    .await?;
    let mut folders = HashMap::<_, Vec<_>>::new();
    for (id, path) in rows {
        folders.entry(id).or_default().push(path);
    }
    Ok(folders)
}

pub async fn add_capture_folder(db: &Db, id: &str, path: &str) -> anyhow::Result<()> {
    let mut transaction = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    let path = folders::ensure(&mut transaction, path).await?;
    anlg_db_app::file_item_in_folder(&mut transaction, "capture", id, &path).await?;
    transaction.commit().await?;
    folders::tell(db);
    Ok(())
}

pub async fn remove_capture_folder(db: &Db, id: &str, path: &str) -> anyhow::Result<()> {
    sqlx::query(
        "DELETE FROM item_folders
         WHERE item_type = 'capture' AND item_id = ? AND folder_path = ?",
    )
    .bind(id)
    .bind(path)
    .execute(db.pool())
    .await?;
    folders::tell(db);
    Ok(())
}

/// The captures attached to a note, the oldest first, and where its files are.
/// Also those of a locked note: it is asked for only once it is open.
pub async fn meeting_captures(
    db: &Db,
    files: &FsSyncCore,
    note: &str,
) -> anyhow::Result<(Vec<MeetingCapture>, NoteFiles)> {
    let captures = captures::load_captures(db.pool(), note)
        .await
        .map_err(anyhow::Error::msg)?;
    if captures.is_empty() {
        return Ok(Default::default());
    }
    let (files, note) = (files.clone(), note.to_owned());
    let files = tokio::task::spawn_blocking(move || load_files(&files, &note)).await??;
    Ok((captures, files))
}

pub async fn remove_meeting_capture(
    db: &Db,
    files: &FsSyncCore,
    note: &str,
    id: &str,
) -> anyhow::Result<Option<MeetingCapture>> {
    captures::remove_capture(db.pool(), files, note, id)
        .await
        .map_err(anyhow::Error::msg)
}

/// The captures of a note in words, a line for each.
pub async fn meeting_capture_lines(db: &Db, note: &str) -> anyhow::Result<String> {
    let captures = captures::load_captures(db.pool(), note)
        .await
        .map_err(anyhow::Error::msg)?;
    let lines = captures.iter().map(|capture| {
        let time = chrono::DateTime::parse_from_rfc3339(&capture.captured_at)
            .map(|time| {
                time.with_timezone(&chrono::Local)
                    .format("%H:%M")
                    .to_string()
            })
            .unwrap_or_default();
        let kind = serde_json::to_value(capture.kind).unwrap_or_default();
        let kind = kind.as_str().unwrap_or_default();
        let mut line = format!("- {time}: {kind} ({})", capture.attachment_id);
        if let Some(said) = capture.summary.as_ref().or(capture.narration.as_ref()) {
            for said in said.lines() {
                line.push_str("\n  ");
                line.push_str(said);
            }
        }
        line
    });
    Ok(lines.collect::<Vec<_>>().join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    use crate::store::{Store, set_setting};

    #[test]
    fn the_settings_say_how_the_screen_is_captured() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        store.block_on(|db| async move {
            let usual = CaptureChoices::load(&db).await.unwrap();
            assert!(!usual.on && usual.settings.show_card);
            assert_eq!(usual.settings.image_format, "png");
            assert_eq!(usual.settings.record_fps, 30);
            for (key, value) in [
                ("capture_enabled", json!(true)),
                ("capture_shortcut_area", json!("Ctrl+Shift+4")),
                ("capture_folder", json!("/pictures")),
                ("capture_gif_fps", json!(10)),
                (
                    "shortcut_bindings",
                    json!(r#"{"capture_shortcut_area":{"more":["Alt+4"]}}"#),
                ),
            ] {
                set_setting(&db, key, value).await.unwrap();
            }
            let bar = BarOptions {
                microphone: true,
                system_audio: true,
                camera: false,
                countdown_s: 3,
            };
            save_capture_options(&db, bar).await.unwrap();
            let chosen = CaptureChoices::load(&db).await.unwrap();
            assert!(chosen.on);
            assert_eq!(chosen.keys.area, ["Ctrl+Shift+4", "Alt+4"]);
            assert_eq!(chosen.settings.folder, "/pictures");
            assert_eq!(chosen.settings.gif_fps, 10);
            // Linux records neither the microphone nor a countdown.
            let mac = !cfg!(target_os = "linux");
            assert_eq!(chosen.settings.microphone, mac);
            assert_eq!(chosen.settings.countdown, if mac { 3 } else { 0 });
        });
    }

    #[test]
    fn a_capture_goes_in_and_out_of_folders() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        store.block_on(|db| async move {
            for path in ["work", "home"] {
                add_capture_folder(&db, "cap-1", path).await.unwrap();
            }
            assert_eq!(
                capture_folders(&db).await.unwrap()["cap-1"],
                ["home", "work"]
            );
            remove_capture_folder(&db, "cap-1", "home").await.unwrap();
            assert_eq!(capture_folders(&db).await.unwrap()["cap-1"], ["work"]);
        });
    }
}
