use std::path::Path;

use sqlx::SqlitePool;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct StorageUsage {
    /// Meeting recordings, with recordings kept for crash recovery.
    pub audio_bytes: u64,
    pub database_bytes: u64,
    /// The size of each folder asked for, in the same order.
    pub folder_bytes: Vec<u64>,
    /// Free space on the disk that holds the notes, when it can be read.
    pub free_bytes: Option<u64>,
}

/// Files under `dir`, without following links; a file that disappears while
/// counting is left out.
fn walk(dir: &Path, visit: &mut impl FnMut(&Path, u64)) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if file_type.is_dir() {
            walk(&path, visit);
        } else if file_type.is_file()
            && let Ok(metadata) = entry.metadata()
        {
            visit(&path, metadata.len());
        }
    }
}

/// Free space on the volume that holds `path`, or the nearest existing
/// directory above it: the disk whose mount point is the longest prefix.
fn free_bytes(path: &Path) -> Option<u64> {
    let existing = path.ancestors().find(|dir| dir.exists())?;
    let canonical = existing.canonicalize().ok()?;
    let disks = sysinfo::Disks::new_with_refreshed_list();
    disks
        .list()
        .iter()
        .filter(|disk| {
            disk.mount_point()
                .canonicalize()
                .is_ok_and(|mount| canonical.starts_with(mount))
        })
        .max_by_key(|disk| disk.mount_point().components().count())
        .map(|disk| disk.available_space())
}

fn folder_bytes(dir: &Path) -> u64 {
    let mut total = 0;
    walk(dir, &mut |_, size| total += size);
    total
}

/// Recordings in the sessions folder: `audio.*` and `audio_*` files beside
/// each note, and the chunks kept in `audio-recovery` folders.
fn audio_bytes(sessions: &Path) -> u64 {
    let mut total = 0;
    walk(sessions, &mut |path, size| {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        let recovery = path
            .components()
            .any(|component| component.as_os_str() == "audio-recovery");
        if recovery || name.starts_with("audio.") || name.starts_with("audio_") {
            total += size;
        }
    });
    total
}

/// The file of the database, empty when it is only in memory.
pub async fn database_file(pool: &SqlitePool) -> Result<String, sqlx::Error> {
    sqlx::query_scalar("SELECT file FROM pragma_database_list WHERE name = 'main'")
        .fetch_one(pool)
        .await
}

/// How much space recordings, the database and the given folders (the
/// downloaded models) take. Reads the disk.
pub fn measure(sessions: &Path, database: &str, folders: &[String]) -> StorageUsage {
    let database_bytes = if database.is_empty() {
        0
    } else {
        ["", "-wal", "-shm"]
            .iter()
            .filter_map(|suffix| std::fs::metadata(format!("{database}{suffix}")).ok())
            .map(|metadata| metadata.len())
            .sum()
    };
    StorageUsage {
        free_bytes: free_bytes(sessions),
        audio_bytes: audio_bytes(sessions),
        database_bytes,
        folder_bytes: folders
            .iter()
            .map(|folder| folder_bytes(Path::new(folder)))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_recordings_but_not_notes() {
        let folder = tempfile::tempdir().unwrap();
        let dir = folder.path();
        let session = dir.join("Projects").join("session-1");
        std::fs::create_dir_all(session.join("audio-recovery")).unwrap();
        std::fs::write(session.join("audio.wav"), [0; 100]).unwrap();
        std::fs::write(session.join("audio_mic.wav"), [0; 20]).unwrap();
        std::fs::write(session.join("audio-recovery").join("chunk-1.pcm"), [0; 5]).unwrap();
        std::fs::write(session.join("_memo.md"), [0; 1_000]).unwrap();

        assert_eq!(audio_bytes(dir), 125);
        assert_eq!(folder_bytes(dir), 1_125);
        assert_eq!(audio_bytes(&dir.join("missing")), 0);
    }
}
