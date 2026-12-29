use std::path::{Path, PathBuf};

use anlg_audio_utils::source_from_path;
use anlg_db_core::Db;
use anlg_fs_sync_core::{
    AudioImportEvent, AudioImportRuntime, FsSyncCore,
    audio::{self, AudioSourceMetadata},
};
use anlg_listener_core::actors::{acknowledge_recovery_chunk, list_recovery_chunks};
use anlg_note_library::attachments::{CatalogSessionAudioRequest, catalog_session_audio};
use anyhow::Context as _;
use chrono::{DateTime, Duration, SecondsFormat, Utc};

use super::{Page, PageKind, setting};

/// The recording of a note. Reads the disk, so not while drawing.
pub fn recording(files: &FsSyncCore, note: &str) -> anyhow::Result<Option<PathBuf>> {
    // A note whose id is not a UUID never had a folder on disk.
    if uuid::Uuid::try_parse(note).is_err() {
        return Ok(None);
    }
    Ok(audio::path(&files.resolve_session_dir(note)?))
}

/// Deletes a recording that started by itself when nobody spoke in it and the
/// note has nothing else, not even a title. The note stays. Says whether it did.
pub async fn discard_silence(db: &Db, files: &FsSyncCore, note: &str) -> anyhow::Result<bool> {
    let Some(path) = recording(files, note)? else {
        return Ok(false);
    };
    let spoken = tokio::task::spawn_blocking(move || audio::has_speech(&path)).await??;
    if spoken || !has_nothing(db, note).await? {
        return Ok(false);
    }
    let folder = files.resolve_session_dir(note)?;
    Ok(tokio::task::spawn_blocking(move || audio::delete(&folder)).await??)
}

async fn has_nothing(db: &Db, note: &str) -> anyhow::Result<bool> {
    let found: Option<(String, String, String, i64)> = sqlx::query_as(
        "SELECT sessions.title, COALESCE(body.id, ''), COALESCE(body.body, ''),
           (SELECT COUNT(*) FROM transcripts
            WHERE session_id = sessions.id AND deleted_at IS NULL)
           + (SELECT COUNT(*) FROM session_documents
              WHERE session_id = sessions.id AND deleted_at IS NULL
                AND kind IN ('summary', 'template_output', 'meeting_chat', 'meeting_screen',
                             'meeting_capture'))
           + (SELECT COUNT(*) FROM session_participants
              WHERE session_id = sessions.id AND source NOT IN ('auto', 'excluded')
                AND human_id <> sessions.owner_user_id AND deleted_at IS NULL)
           + (SELECT COUNT(*) FROM session_extra_folders WHERE session_id = sessions.id)
           + (SELECT COUNT(*) FROM action_items
              WHERE session_id = sessions.id AND deleted_at IS NULL)
           + (SELECT COUNT(*) FROM session_attachments
              WHERE session_id = sessions.id AND deleted_at IS NULL)
         FROM sessions LEFT JOIN session_documents AS body
           ON body.id = sessions.id AND body.kind = 'note' AND body.deleted_at IS NULL
         WHERE sessions.id = ? AND sessions.deleted_at IS NULL",
    )
    .bind(note)
    .fetch_optional(db.pool())
    .await?;
    let Some((title, id, body, others)) = found else {
        return Ok(false);
    };
    let page = Page {
        id,
        note_id: note.to_owned(),
        kind: PageKind::Note,
        title: String::new(),
        body: body.into(),
    };
    Ok(title.trim().is_empty() && others == 0 && !page.has_text(""))
}

/// How long the recording of a note already is, in milliseconds. Reads the
/// disk, so not while drawing.
pub fn recorded_before(files: &FsSyncCore, note: &str) -> anyhow::Result<u64> {
    let Some(path) = recording(files, note)? else {
        return Ok(0);
    };
    Ok(audio::source_metadata(&path)?.duration_ms.unwrap_or(0))
}

struct Importing<F>(F);

impl<F: Fn(f64) + Send + Sync> AudioImportRuntime for Importing<F> {
    fn emit(&self, event: AudioImportEvent) {
        if let AudioImportEvent::Progress { percentage, .. } = event {
            (self.0)(percentage);
        }
    }
}

/// Keeps the sound of an audio or video file as the recording of a note, which
/// `dates_note` can make of the time it was recorded.
pub async fn import_recording(
    db: &Db,
    files: &FsSyncCore,
    note: &str,
    (file, dates_note): (PathBuf, bool),
    progress: impl Fn(f64) + Send + Sync + 'static,
) -> anyhow::Result<()> {
    let (id, folder) = (note.to_owned(), files.resolve_session_dir(note)?);
    let recorded = tokio::task::spawn_blocking(move || {
        let recorded = audio::source_metadata(&file).ok().and_then(recorded_at);
        audio::import_to_session(&Importing(progress), &id, &folder, &file)?;
        anyhow::Ok(recorded)
    })
    .await??;
    if let Some(recorded) = recorded.filter(|_| dates_note) {
        sqlx::query("UPDATE sessions SET created_at = ?, updated_at = ? WHERE id = ?")
            .bind(recorded)
            .bind(super::now())
            .bind(note)
            .execute(db.pool())
            .await?;
    }
    list_recording(db, files, note).await
}

/// When a file began to be recorded: it was written as the recording ended.
fn recorded_at(file: AudioSourceMetadata) -> Option<String> {
    let written = file.created_at.or(file.modified_at)?;
    let written = DateTime::parse_from_rfc3339(&written).ok()?;
    let length = i64::try_from(file.duration_ms.unwrap_or(0)).ok()?;
    let began = written.with_timezone(&Utc) - Duration::milliseconds(length);
    Some(began.to_rfc3339_opts(SecondsFormat::Millis, true))
}

/// What is done to a recording that was, or is to be, cut.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    /// Leaves only what is between two times, in milliseconds. The original is
    /// kept until the cut is kept or undone.
    Trim(u64, u64),
    Keep,
    Undo,
}

/// Whether the recording has a cut that was neither kept nor undone.
pub fn is_trimmed(files: &FsSyncCore, note: &str) -> anyhow::Result<bool> {
    Ok(audio::untrimmed_path(&files.resolve_session_dir(note)?).is_some())
}

pub async fn change_recording(
    db: &Db,
    files: &FsSyncCore,
    note: &str,
    change: Change,
) -> anyhow::Result<()> {
    let folder = files.resolve_session_dir(note)?;
    tokio::task::spawn_blocking(move || match change {
        Change::Trim(start, end) => audio::trim(&folder, start, end),
        Change::Keep => audio::keep_trim(&folder),
        Change::Undo => audio::undo_trim(&folder),
    })
    .await??;
    if change == Change::Keep {
        return Ok(());
    }
    list_recording(db, files, note).await
}

/// Saves a part of a recording, in milliseconds, as an MP3.
pub async fn export_clip(
    files: &FsSyncCore,
    note: &str,
    (start, end): (u64, u64),
    target: PathBuf,
) -> anyhow::Result<()> {
    let folder = files.resolve_session_dir(note)?;
    tokio::task::spawn_blocking(move || audio::export_clip(&folder, start, end, &target)).await??;
    Ok(())
}

/// Deletes the recording of a note and keeps its text.
pub async fn delete_recording(db: &Db, files: &FsSyncCore, note: &str) -> anyhow::Result<()> {
    let mut transaction = db.pool().begin_with("BEGIN IMMEDIATE").await?;
    anlg_db_app::tombstone_session_audio_attachment(
        &mut transaction,
        &anlg_db_app::session_audio_attachment_id(note),
        note,
    )
    .await?;
    transaction.commit().await?;
    audio::delete(&files.resolve_session_dir(note)?)?;
    anlg_db_app::mark_session_audio_absent(db.pool(), note).await?;
    Ok(())
}

/// Keeps the recording in the list of the note's files, from where it is backed
/// up and deleted.
pub(super) async fn list_recording(db: &Db, files: &FsSyncCore, note: &str) -> anyhow::Result<()> {
    let folder = files.resolve_session_dir(note)?;
    let recording = tokio::task::spawn_blocking(move || audio::metadata(&folder))
        .await??
        .context("there is no recording")?;
    let listed = catalog_session_audio(
        db.pool(),
        CatalogSessionAudioRequest {
            session_id: note.to_owned(),
            filename: recording.filename,
            content_type: recording.content_type,
            size_bytes: recording.size_bytes as i64,
            sha256: recording.sha256,
        },
    );
    listed.await.map_err(anyhow::Error::msg)
}

/// What is left on the disk once a recording that began at `began` stopped.
/// Says whether there is a recording.
pub async fn settle_recording(
    db: &Db,
    files: &FsSyncCore,
    note: &str,
    began: u64,
    complete: bool,
) -> anyhow::Result<bool> {
    let folder = files.resolve_session_dir(note)?;
    let recorded = tokio::task::spawn_blocking(move || {
        let recorded = audio::path(&folder).is_some_and(|path| has_sound(&path));
        if complete && recorded {
            // Pieces of the same sound, for when the whole file is broken.
            remove_pieces(&folder, began)?;
        } else if complete && list_recovery_chunks(&folder)?.is_empty() {
            audio::delete(&folder)?;
        }
        anyhow::Ok(recorded)
    })
    .await??;
    if recorded {
        list_recording(db, files, note).await?;
    }
    Ok(recorded)
}

/// A file that got no sound still has a moment of silence in it.
fn has_sound(path: &Path) -> bool {
    source_from_path(path).is_ok_and(|mut sound| sound.any(|sample| sample != 0.))
}

fn remove_pieces(folder: &Path, began: u64) -> std::io::Result<()> {
    // They come a page at a time.
    loop {
        let mut pieces = list_recovery_chunks(folder)?;
        pieces.retain(|piece| piece.capture_started_at >= began);
        if pieces.is_empty() {
            return Ok(());
        }
        for piece in pieces {
            acknowledge_recovery_chunk(folder, &piece.id)?;
        }
    }
}

/// Lists the recordings that are on the disk and that the app closed before
/// listing.
pub async fn list_missing_recordings(db: &Db, files: &FsSyncCore) -> anyhow::Result<()> {
    // One that was deleted while its file could not be is not to come back.
    let unlisted: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM sessions
         WHERE deleted_at IS NULL AND NOT EXISTS (
           SELECT 1 FROM session_attachments AS attachment
           LEFT JOIN attachment_local_state AS local ON local.attachment_id = attachment.id
           WHERE attachment.session_id = sessions.id
             AND attachment.source_type = 'session_audio'
             AND (attachment.deleted_at IS NULL
               OR COALESCE(local.availability, 'present') <> 'absent')
         )",
    )
    .fetch_all(db.pool())
    .await?;
    for note in unlisted {
        if recording(files, &note)?.is_some_and(|path| has_sound(&path)) {
            list_recording(db, files, &note).await?;
        }
    }
    Ok(())
}

/// The microphones in the order they are preferred, and the one chosen for when
/// none of them is connected.
pub async fn microphones(db: &Db) -> anyhow::Result<(Vec<String>, Option<String>)> {
    let order = setting(db, "microphone_priority").await?;
    let order = match order {
        // Some settings are stored as the text of a list.
        Some(serde_json::Value::String(text)) => serde_json::from_str(&text).unwrap_or_default(),
        Some(list) => serde_json::from_value(list).unwrap_or_default(),
        None => Vec::new(),
    };
    let chosen = setting(db, "microphone_device").await?;
    let chosen = chosen.and_then(|name| name.as_str().map(str::to_owned));
    Ok((order, chosen.filter(|name| !name.is_empty())))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{
        audio::testing::write_call,
        store::{Store, create_note, set_setting},
    };

    async fn listed(db: &Db, note: &str) -> bool {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM session_attachments
             WHERE session_id = ? AND deleted_at IS NULL",
        )
        .bind(note)
        .fetch_one(db.pool())
        .await
        .map(|count: i64| count == 1)
        .unwrap()
    }

    #[test]
    fn a_recording_left_out_is_listed_once_and_a_deleted_one_does_not_come_back() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        let files = store.files();
        store.block_on(|db| async move {
            let note = create_note(&db, "").await.unwrap();
            let silent = create_note(&db, "").await.unwrap();
            let at = files.resolve_session_dir(&note).unwrap();
            std::fs::create_dir_all(&at).unwrap();
            write_call(&at.join("audio.wav"), 1).unwrap();
            for _ in 0..2 {
                list_missing_recordings(&db, &files).await.unwrap();
                assert!(listed(&db, &note).await);
                assert!(!listed(&db, &silent).await);
            }
            delete_recording(&db, &files, &note).await.unwrap();
            assert!(recording(&files, &note).unwrap().is_none());
            list_missing_recordings(&db, &files).await.unwrap();
            assert!(!listed(&db, &note).await);
            // Recorded again after that, and the app closed.
            write_call(&at.join("audio.wav"), 1).unwrap();
            list_missing_recordings(&db, &files).await.unwrap();
            assert!(listed(&db, &note).await);
        });
    }

    #[test]
    fn microphones_are_read_as_the_current_app_stores_them() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        store.block_on(|db| async move {
            assert_eq!(microphones(&db).await.unwrap(), (vec![], None));
            for order in [json!(["A", "B"]), json!("[\"A\",\"B\"]")] {
                set_setting(&db, "microphone_priority", order)
                    .await
                    .unwrap();
                set_setting(&db, "microphone_device", json!("C"))
                    .await
                    .unwrap();
                let (order, chosen) = microphones(&db).await.unwrap();
                assert_eq!(order, ["A", "B"]);
                assert_eq!(chosen.as_deref(), Some("C"));
            }
        });
    }
}
