//! Audio dropped into a folder the user chose becomes a recording import, as
//! `librelog meetings import` makes one. A file is imported once it stopped
//! changing between two scans, so a copy or sync still in progress waits. The
//! import's request key, made from the file's path, size and time, is the
//! index of what was already imported. A file whose import fails is skipped
//! and tried again only after a while, or once it changes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use sha2::{Digest, Sha256};
use sqlx::SqlitePool;

use crate::{Error, ImportRecordingInput, RecordingImport, Result};

pub const WATCHED_FOLDER_EXTENSIONS: [&str; 8] =
    ["wav", "mp3", "ogg", "mp4", "m4a", "flac", "webm", "aac"];

/// How long a file must go unchanged before it is imported.
const QUIET_PERIOD: Duration = Duration::from_secs(5);

/// How long a file whose import failed waits before it is tried again.
const RETRY_AFTER: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Default)]
pub struct WatchedFolderState {
    /// The size and time each file had at the last scan.
    seen: HashMap<PathBuf, (u64, SystemTime)>,
    /// When the import of each request key last failed.
    failed: HashMap<String, SystemTime>,
}

#[derive(Debug, Clone, Default)]
pub struct WatchedFolderScan {
    pub folder: String,
    /// Lowercase extensions to import; empty imports every supported one.
    pub extensions: Vec<String>,
    /// An existing folder to file the new notes in.
    pub folder_path: Option<String>,
}

fn request_key(path: &Path, size: u64, modified: SystemTime) -> String {
    let seconds = modified
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or_default();
    let mut hash = Sha256::new();
    hash.update(path.to_string_lossy().as_bytes());
    hash.update(size.to_le_bytes());
    hash.update(seconds.to_le_bytes());
    let digest: String = hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("watched-folder:{digest}")
}

/// Files ready to import: supported audio, not hidden, and unchanged since
/// the previous scan for at least the quiet period.
fn ready_files(
    scan: &WatchedFolderScan,
    state: &mut WatchedFolderState,
    now: SystemTime,
) -> Result<Vec<(PathBuf, u64, SystemTime)>> {
    let folder = Path::new(scan.folder.trim());
    if !folder.is_absolute() {
        return Err(Error::Invalid("Choose a folder to watch".into()));
    }
    let entries = std::fs::read_dir(folder)
        .map_err(|error| Error::Invalid(format!("Watched folder: {error}")))?;
    let mut seen = HashMap::new();
    let mut ready = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let extension = path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or_default()
            .to_lowercase();
        if name.starts_with('.')
            || !WATCHED_FOLDER_EXTENSIONS.contains(&extension.as_str())
            || (!scan.extensions.is_empty() && !scan.extensions.contains(&extension))
        {
            continue;
        }
        let Ok(metadata) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        let Ok(modified) = metadata.modified() else {
            continue;
        };
        if !metadata.is_file() || metadata.len() == 0 {
            continue;
        }
        let observed = (metadata.len(), modified);
        let quiet = now
            .duration_since(modified)
            .is_ok_and(|elapsed| elapsed >= QUIET_PERIOD);
        if state.seen.get(&path) == Some(&observed) && quiet {
            ready.push((path.clone(), metadata.len(), modified));
        }
        seen.insert(path, observed);
    }
    state.seen = seen;
    Ok(ready)
}

/// Imports the folder's new audio files and returns the imports it started.
pub async fn scan_watched_folder(
    pool: &SqlitePool,
    scan: &WatchedFolderScan,
    state: &mut WatchedFolderState,
) -> Result<Vec<RecordingImport>> {
    let now = SystemTime::now();
    let mut started = Vec::new();
    state.failed.retain(|_, failed_at| {
        now.duration_since(*failed_at)
            .is_ok_and(|elapsed| elapsed < RETRY_AFTER)
    });
    for (path, size, modified) in ready_files(scan, state, now)? {
        let key = request_key(&path, size, modified);
        if state.failed.contains_key(&key) {
            continue;
        }
        let imported: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM local_recording_import_jobs WHERE request_key = ?)",
        )
        .bind(&key)
        .fetch_one(pool)
        .await
        .map_err(|source| Error::Database {
            action: "read the watched folder's imports",
            source,
        })?;
        if imported {
            continue;
        }
        match crate::import_recording(
            pool,
            ImportRecordingInput {
                file_path: path.to_string_lossy().into_owned(),
                title: None,
                folder_path: scan.folder_path.clone().filter(|path| !path.is_empty()),
                request_key: Some(key.clone()),
            },
        )
        .await
        {
            Ok(import) => started.push(import),
            Err(error @ Error::Database { .. }) => return Err(error),
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "watched_folder_import_failed");
                state.failed.insert(key, now);
            }
        }
    }
    Ok(started)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn imports_each_settled_audio_file_once() {
        let dir = tempfile::tempdir().unwrap();
        let db = anlg_db_core::Db::connect_local_plain(dir.path().join("app.db"))
            .await
            .unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        sqlx::query("INSERT INTO local_recording_import_worker (id, vault_path, updated_at) VALUES ('desktop', ?, unixepoch())")
            .bind(dir.path().to_string_lossy().as_ref())
            .execute(db.pool())
            .await
            .unwrap();
        let watched = dir.path().join("memos");
        std::fs::create_dir(&watched).unwrap();
        let old = SystemTime::now() - Duration::from_secs(60);
        for name in [
            "Memo.m4a",
            ".hidden.m4a",
            "notes.txt",
            "Song.wav",
            "Clip.mp3.part",
        ] {
            let file = std::fs::File::create(watched.join(name)).unwrap();
            std::io::Write::write_all(&mut &file, b"audio").unwrap();
            file.set_modified(old).unwrap();
        }
        let scan = WatchedFolderScan {
            folder: watched.to_string_lossy().into_owned(),
            extensions: vec!["m4a".into(), "mp3".into()],
            folder_path: None,
        };
        let mut state = WatchedFolderState::default();

        // The first scan only notes the files, in case they are still copying.
        assert!(
            scan_watched_folder(db.pool(), &scan, &mut state)
                .await
                .unwrap()
                .is_empty()
        );
        let started = scan_watched_folder(db.pool(), &scan, &mut state)
            .await
            .unwrap();
        assert_eq!(started.len(), 1);
        let meeting = crate::get_meeting(
            db.pool(),
            crate::GetMeetingInput {
                meeting_id: started[0].meeting_id.clone(),
            },
        )
        .await
        .unwrap();
        assert_eq!(meeting.title, "Memo");

        // Later scans, and a restart that forgets the state, import nothing again.
        assert!(
            scan_watched_folder(db.pool(), &scan, &mut state)
                .await
                .unwrap()
                .is_empty()
        );
        let mut restarted = WatchedFolderState::default();
        scan_watched_folder(db.pool(), &scan, &mut restarted)
            .await
            .unwrap();
        assert!(
            scan_watched_folder(db.pool(), &scan, &mut restarted)
                .await
                .unwrap()
                .is_empty()
        );

        // A file still growing waits until it stops changing.
        let growing = watched.join("Long.m4a");
        std::fs::write(&growing, b"part").unwrap();
        assert!(
            scan_watched_folder(db.pool(), &scan, &mut state)
                .await
                .unwrap()
                .is_empty()
        );
        std::fs::write(&growing, b"part and more").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&growing)
            .unwrap()
            .set_modified(old)
            .unwrap();
        assert!(
            scan_watched_folder(db.pool(), &scan, &mut state)
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            scan_watched_folder(db.pool(), &scan, &mut state)
                .await
                .unwrap()
                .len(),
            1
        );
        db.pool().close().await;
    }

    #[tokio::test]
    async fn a_failing_file_neither_stops_the_scan_nor_is_retried_every_scan() {
        let dir = tempfile::tempdir().unwrap();
        let db = anlg_db_core::Db::connect_local_plain(dir.path().join("app.db"))
            .await
            .unwrap();
        anlg_db_app::prepare_schema(&db).await.unwrap();
        sqlx::query("INSERT INTO local_recording_import_worker (id, vault_path, updated_at) VALUES ('desktop', ?, unixepoch())")
            .bind(dir.path().to_string_lossy().as_ref())
            .execute(db.pool())
            .await
            .unwrap();
        let watched = dir.path().join("memos");
        std::fs::create_dir(&watched).unwrap();
        let file = std::fs::File::create(watched.join("Memo.m4a")).unwrap();
        std::io::Write::write_all(&mut &file, b"audio").unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(60))
            .unwrap();
        // The import fails: the destination folder doesn't exist yet.
        let scan = WatchedFolderScan {
            folder: watched.to_string_lossy().into_owned(),
            extensions: Vec::new(),
            folder_path: Some("Inbox".into()),
        };
        let mut state = WatchedFolderState::default();

        scan_watched_folder(db.pool(), &scan, &mut state)
            .await
            .unwrap();
        assert!(
            scan_watched_folder(db.pool(), &scan, &mut state)
                .await
                .unwrap()
                .is_empty()
        );
        sqlx::query("INSERT INTO folders (id, path) VALUES ('inbox', 'Inbox')")
            .execute(db.pool())
            .await
            .unwrap();
        assert!(
            scan_watched_folder(db.pool(), &scan, &mut state)
                .await
                .unwrap()
                .is_empty()
        );
        for failed_at in state.failed.values_mut() {
            *failed_at -= RETRY_AFTER;
        }
        assert_eq!(
            scan_watched_folder(db.pool(), &scan, &mut state)
                .await
                .unwrap()
                .len(),
            1
        );
        db.pool().close().await;
    }
}
