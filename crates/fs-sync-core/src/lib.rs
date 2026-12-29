#[cfg(test)]
mod test_fixtures;

pub mod audio;
pub mod error;
pub mod folder;
mod folder_move;
pub mod frontmatter;
pub mod json;
pub mod path;
pub mod runtime;
pub mod scan;
pub mod session;
pub mod session_content;
pub mod types;

pub use runtime::*;

pub use error::{Error, Result};
pub use folder_move::{FolderMove, RenamedMaterial};
pub use path::{build_session_dir, is_uuid, normalize_folder_path, resolve_path_inside_base};
pub use session::find_session_dir;
pub use types::*;

use std::path::PathBuf;

#[derive(Clone)]
pub struct FsSyncCore {
    sessions_dir: PathBuf,
}

impl FsSyncCore {
    pub fn new(base_dir: PathBuf) -> Self {
        let sessions_dir = base_dir.join("sessions");
        Self { sessions_dir }
    }

    pub fn list_folders(&self) -> Result<ListFoldersResult> {
        let mut result = ListFoldersResult {
            folders: std::collections::HashMap::new(),
            session_folder_map: std::collections::HashMap::new(),
        };

        if !self.sessions_dir.exists() {
            return Ok(result);
        }

        folder::scan_directory_recursive(&self.sessions_dir, "", &mut result);

        Ok(result)
    }

    pub fn create_folder(&self, folder_path: &str) -> Result<()> {
        let folder_path = normalize_folder_path(folder_path)?;
        let folder = self.sessions_dir.join(folder_path);

        if folder.exists() {
            return Ok(());
        }

        std::fs::create_dir_all(&folder)?;
        tracing::info!("Created folder: {:?}", folder);
        Ok(())
    }

    pub fn attachment_save(
        &self,
        session_id: &str,
        data: &[u8],
        filename: &str,
    ) -> Result<AttachmentSaveResult> {
        let session_dir = self.resolve_session_dir(session_id)?;
        let attachments_dir = session_dir.join("attachments");

        std::fs::create_dir_all(&attachments_dir)?;

        let safe_filename = sanitize_filename(filename)?;
        let (file_path, final_filename) =
            write_unique_file(&attachments_dir, &safe_filename, data)?;

        Ok(AttachmentSaveResult {
            path: file_path.to_string_lossy().to_string(),
            attachment_id: final_filename,
        })
    }

    /// Moves a file into the session's attachments, such as a screen recording too large to
    /// pass as bytes: it is copied in (the source may be on another volume), hashed on the way,
    /// and the source removed once the copy is whole.
    pub fn attachment_import(
        &self,
        session_id: &str,
        source: &std::path::Path,
        filename: &str,
    ) -> Result<AttachmentImportResult> {
        let imported = self.attachment_copy(session_id, source, filename)?;
        if let Err(error) = std::fs::remove_file(source) {
            tracing::warn!(%error, "imported attachment's source could not be removed");
        }
        Ok(imported)
    }

    /// Copies a file into the session's attachments, leaving the source where it is.
    pub fn attachment_copy(
        &self,
        session_id: &str,
        source: &std::path::Path,
        filename: &str,
    ) -> Result<AttachmentImportResult> {
        let session_dir = self.resolve_session_dir(session_id)?;
        copy_named_file(&session_dir.join("attachments"), source, filename)
    }

    pub fn attachment_list(&self, session_id: &str) -> Result<Vec<AttachmentInfo>> {
        let session_dir = self.resolve_session_dir(session_id)?;
        let attachments_dir = session_dir.join("attachments");
        list_named_files(&attachments_dir)
    }

    pub fn attachment_read(&self, session_id: &str, attachment_id: &str) -> Result<Vec<u8>> {
        let session_dir = self.resolve_session_dir(session_id)?;
        let attachments_dir = session_dir.join("attachments");
        let safe_attachment_id = sanitize_filename(attachment_id)?;

        Ok(std::fs::read(attachments_dir.join(safe_attachment_id))?)
    }

    pub fn attachment_remove(&self, session_id: &str, attachment_id: &str) -> Result<()> {
        let session_dir = self.resolve_session_dir(session_id)?;
        let attachments_dir = session_dir.join("attachments");
        remove_named_file(&attachments_dir, attachment_id)
    }

    pub fn folder_attachment_save(
        &self,
        folder_path: &str,
        data: &[u8],
        filename: &str,
    ) -> Result<AttachmentSaveResult> {
        let materials_dir = self.resolve_folder_materials_dir(folder_path)?;
        std::fs::create_dir_all(&materials_dir)?;

        let safe_filename = sanitize_filename(filename)?;
        let (file_path, final_filename) = write_unique_file(&materials_dir, &safe_filename, data)?;

        Ok(AttachmentSaveResult {
            path: file_path.to_string_lossy().to_string(),
            attachment_id: final_filename,
        })
    }

    /// Copies a file into the folder's materials, leaving the source where it is.
    pub fn folder_attachment_copy(
        &self,
        folder_path: &str,
        source: &std::path::Path,
        filename: &str,
    ) -> Result<AttachmentImportResult> {
        let materials_dir = self.resolve_folder_materials_dir(folder_path)?;
        copy_named_file(&materials_dir, source, filename)
    }

    pub fn folder_attachment_list(&self, folder_path: &str) -> Result<Vec<AttachmentInfo>> {
        let materials_dir = self.resolve_folder_materials_dir(folder_path)?;
        list_named_files(&materials_dir)
    }

    pub fn folder_attachment_read(
        &self,
        folder_path: &str,
        attachment_id: &str,
    ) -> Result<Vec<u8>> {
        let materials_dir = self.resolve_folder_materials_dir(folder_path)?;
        let safe_attachment_id = sanitize_filename(attachment_id)?;

        Ok(std::fs::read(materials_dir.join(safe_attachment_id))?)
    }

    pub fn folder_attachment_remove(&self, folder_path: &str, attachment_id: &str) -> Result<()> {
        let materials_dir = self.resolve_folder_materials_dir(folder_path)?;
        remove_named_file(&materials_dir, attachment_id)
    }

    pub fn resolve_session_dir(&self, session_id: &str) -> Result<PathBuf> {
        find_session_dir(&self.sessions_dir, session_id)
    }

    fn resolve_folder_materials_dir(&self, folder_path: &str) -> Result<PathBuf> {
        let folder_path = normalize_folder_path(folder_path)?;
        if folder_path.is_empty() {
            return Err(Error::Path("folder_materials_root_not_allowed".into()));
        }

        Ok(self.sessions_dir.join(folder_path).join("materials"))
    }
}

fn copy_named_file(
    dir: &std::path::Path,
    source: &std::path::Path,
    filename: &str,
) -> Result<AttachmentImportResult> {
    use sha2::{Digest, Sha256};
    use std::io::{Read, Write};

    std::fs::create_dir_all(dir)?;
    let safe_filename = sanitize_filename(filename)?;
    let mut input = std::fs::File::open(source)?;
    let mut hasher = Sha256::new();
    let mut size_bytes: u64 = 0;
    let (file_path, final_filename) =
        write_unique_file_with(dir, &safe_filename, &[], |file, _| {
            let mut buffer = vec![0; 1 << 20];
            loop {
                let read = input.read(&mut buffer)?;
                if read == 0 {
                    break;
                }
                hasher.update(&buffer[..read]);
                file.write_all(&buffer[..read])?;
                size_bytes += read as u64;
            }
            file.sync_all()
        })?;
    Ok(AttachmentImportResult {
        path: file_path.to_string_lossy().to_string(),
        attachment_id: final_filename,
        size_bytes,
        sha256: hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
    })
}

fn list_named_files(dir: &std::path::Path) -> Result<Vec<AttachmentInfo>> {
    let mut attachments = Vec::new();

    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(attachments),
        Err(e) => return Err(e.into()),
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }

        let filename = match path.file_name().and_then(|s| s.to_str()) {
            Some(name) => name.to_string(),
            None => continue,
        };

        let extension = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_string();

        let modified_at = entry
            .metadata()
            .and_then(|m| m.modified())
            .map(|t| {
                chrono::DateTime::<chrono::Utc>::from(t)
                    .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
            })
            .unwrap_or_default();

        attachments.push(AttachmentInfo {
            attachment_id: filename,
            path: path.to_string_lossy().to_string(),
            extension,
            modified_at,
        });
    }

    Ok(attachments)
}

fn remove_named_file(dir: &std::path::Path, attachment_id: &str) -> Result<()> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }

        let filename = match path.file_name().and_then(|s| s.to_str()) {
            Some(name) => name,
            None => continue,
        };

        if filename == attachment_id {
            std::fs::remove_file(&path)?;
            return Ok(());
        }
    }

    Ok(())
}

fn sanitize_filename(filename: &str) -> Result<String> {
    let path = std::path::Path::new(filename);

    let clean_name = path.file_name().and_then(|n| n.to_str()).ok_or_else(|| {
        Error::from(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "Invalid filename",
        ))
    })?;

    if clean_name.is_empty() || clean_name.contains(['/', '\\', '\0']) {
        return Err(Error::from(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "Invalid filename characters",
        )));
    }

    Ok(clean_name.to_string())
}

fn write_unique_file(
    dir: &std::path::Path,
    filename: &str,
    data: &[u8],
) -> Result<(PathBuf, String)> {
    use std::io::Write;

    write_unique_file_with(dir, filename, data, |file, bytes| file.write_all(bytes))
}

fn write_unique_file_with(
    dir: &std::path::Path,
    filename: &str,
    data: &[u8],
    mut write_data: impl FnMut(&mut std::fs::File, &[u8]) -> std::io::Result<()>,
) -> Result<(PathBuf, String)> {
    use std::fs::OpenOptions;

    let path = std::path::Path::new(filename);
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(filename);
    let extension = path.extension().and_then(|e| e.to_str());

    let mut counter = 0;
    loop {
        let candidate_filename = if counter == 0 {
            filename.to_string()
        } else {
            match extension {
                Some(ext) => format!("{} {}.{}", stem, counter, ext),
                None => format!("{} {}", stem, counter),
            }
        };

        let candidate_path = dir.join(&candidate_filename);

        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate_path)
        {
            Ok(mut file) => {
                if let Err(error) = write_data(&mut file, data) {
                    drop(file);
                    if let Err(cleanup_error) = std::fs::remove_file(&candidate_path) {
                        tracing::warn!(
                            error = %cleanup_error,
                            "Failed to remove partially written attachment"
                        );
                    }
                    return Err(error.into());
                }
                return Ok((candidate_path, candidate_filename));
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                counter += 1;
                continue;
            }
            Err(e) => return Err(e.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use assert_fs::TempDir;
    use assert_fs::fixture::PathChild;
    use assert_fs::prelude::*;

    use super::*;
    use crate::test_fixtures::UUID_1;

    #[test]
    fn create_folder_rejects_traversal() {
        let temp = TempDir::new().unwrap();
        temp.child("sessions").create_dir_all().unwrap();
        let core = FsSyncCore::new(temp.path().to_path_buf());

        let result = core.create_folder("../outside");

        assert!(
            matches!(result, Err(Error::Path(message)) if message == "folder_path_traversal_not_allowed")
        );
        temp.child("outside").assert(predicates::path::missing());
    }

    #[test]
    fn attachment_import_moves_the_file_in_and_hashes_it() {
        let temp = TempDir::new().unwrap();
        temp.child("sessions")
            .child(UUID_1)
            .create_dir_all()
            .unwrap();
        let source = temp.child("recording.mp4");
        source.write_str("hello").unwrap();

        let core = FsSyncCore::new(temp.path().to_path_buf());
        let imported = core
            .attachment_import(UUID_1, source.path(), "screen.mp4")
            .unwrap();

        assert_eq!(imported.attachment_id, "screen.mp4");
        assert_eq!(imported.size_bytes, 5);
        assert_eq!(
            imported.sha256,
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
        );
        assert_eq!(std::fs::read_to_string(&imported.path).unwrap(), "hello");
        source.assert(predicates::path::missing());

        // A copy leaves the source, and never replaces what is there.
        source.write_str("again").unwrap();
        let copied = core
            .attachment_copy(UUID_1, source.path(), "screen.mp4")
            .unwrap();
        assert_ne!(copied.attachment_id, "screen.mp4");
        assert_eq!(std::fs::read_to_string(&copied.path).unwrap(), "again");
        source.assert(predicates::path::exists());
    }

    #[test]
    fn attachment_save_dedup_naming() {
        let temp = TempDir::new().unwrap();
        temp.child("sessions")
            .child(UUID_1)
            .create_dir_all()
            .unwrap();

        let core = FsSyncCore::new(temp.path().to_path_buf());
        let first = core.attachment_save(UUID_1, b"hello", "file.txt").unwrap();
        let second = core.attachment_save(UUID_1, b"world", "file.txt").unwrap();

        assert_eq!(first.attachment_id, "file.txt");
        assert_eq!(second.attachment_id, "file 1.txt");
        temp.child("sessions")
            .child(UUID_1)
            .child("attachments")
            .child("file.txt")
            .assert(predicates::path::exists());
        temp.child("sessions")
            .child(UUID_1)
            .child("attachments")
            .child("file 1.txt")
            .assert(predicates::path::exists());
    }

    #[test]
    fn attachment_save_removes_a_partial_candidate_after_write_failure() {
        let temp = TempDir::new().unwrap();
        let attachments_dir = temp.path().join("attachments");
        std::fs::create_dir_all(&attachments_dir).unwrap();

        let result =
            write_unique_file_with(&attachments_dir, "file.txt", b"partial", |file, bytes| {
                use std::io::Write;

                file.write_all(&bytes[..3])?;
                Err(std::io::Error::new(
                    std::io::ErrorKind::StorageFull,
                    "disk full",
                ))
            });

        assert!(matches!(
            result,
            Err(Error::Io(error)) if error.kind() == std::io::ErrorKind::StorageFull
        ));
        assert!(!attachments_dir.join("file.txt").exists());
        let saved = write_unique_file(&attachments_dir, "file.txt", b"complete").unwrap();
        assert_eq!(saved.1, "file.txt");
    }

    #[test]
    fn attachment_read_returns_saved_bytes() {
        let temp = TempDir::new().unwrap();
        temp.child("sessions")
            .child(UUID_1)
            .create_dir_all()
            .unwrap();

        let core = FsSyncCore::new(temp.path().to_path_buf());
        core.attachment_save(UUID_1, b"hello", "image.png").unwrap();

        let bytes = core.attachment_read(UUID_1, "image.png").unwrap();

        assert_eq!(bytes, b"hello");
    }

    #[test]
    fn attachment_remove_missing_noop() {
        let temp = TempDir::new().unwrap();
        temp.child("sessions")
            .child(UUID_1)
            .create_dir_all()
            .unwrap();

        let core = FsSyncCore::new(temp.path().to_path_buf());
        core.attachment_remove(UUID_1, "missing.txt").unwrap();
    }

    #[test]
    fn attachment_save_rejects_invalid_session_id() {
        let temp = TempDir::new().unwrap();
        temp.child("sessions").create_dir_all().unwrap();
        let core = FsSyncCore::new(temp.path().to_path_buf());

        let result = core.attachment_save("../outside", b"hello", "file.txt");

        assert!(matches!(result, Err(Error::Path(message)) if message == "session_id_invalid"));
        temp.child("outside").assert(predicates::path::missing());
    }

    #[test]
    fn sanitize_filename_rejects_empty() {
        assert!(sanitize_filename("").is_err());
    }

    #[test]
    fn sanitize_filename_strips_directories() {
        let result = sanitize_filename("nested/path/file.txt").unwrap();
        assert_eq!(result, "file.txt");
    }

    #[test]
    fn folder_attachment_save_and_read() {
        let temp = TempDir::new().unwrap();
        temp.child("sessions").create_dir_all().unwrap();

        let core = FsSyncCore::new(temp.path().to_path_buf());
        let saved = core
            .folder_attachment_save("CS 101", b"syllabus", "syllabus.txt")
            .unwrap();

        assert_eq!(saved.attachment_id, "syllabus.txt");
        temp.child("sessions")
            .child("CS 101")
            .child("materials")
            .child("syllabus.txt")
            .assert(predicates::path::exists());

        let bytes = core
            .folder_attachment_read("CS 101", "syllabus.txt")
            .unwrap();
        assert_eq!(bytes, b"syllabus");

        let listed = core.folder_attachment_list("CS 101").unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].attachment_id, "syllabus.txt");
    }

    #[test]
    fn folder_attachment_save_rejects_root() {
        let temp = TempDir::new().unwrap();
        temp.child("sessions").create_dir_all().unwrap();
        let core = FsSyncCore::new(temp.path().to_path_buf());

        let result = core.folder_attachment_save("", b"hello", "file.txt");

        assert!(
            matches!(result, Err(Error::Path(message)) if message == "folder_materials_root_not_allowed")
        );
        temp.child("sessions")
            .child("materials")
            .assert(predicates::path::missing());
    }

    #[test]
    fn folder_attachment_save_rejects_traversal() {
        let temp = TempDir::new().unwrap();
        temp.child("sessions").create_dir_all().unwrap();
        let core = FsSyncCore::new(temp.path().to_path_buf());

        let result = core.folder_attachment_save("../outside", b"hello", "file.txt");

        assert!(
            matches!(result, Err(Error::Path(message)) if message == "folder_path_traversal_not_allowed")
        );
        temp.child("outside").assert(predicates::path::missing());
    }

    #[test]
    fn folder_attachment_remove_deletes_file() {
        let temp = TempDir::new().unwrap();
        temp.child("sessions").create_dir_all().unwrap();
        let core = FsSyncCore::new(temp.path().to_path_buf());
        core.folder_attachment_save("CS 101", b"syllabus", "syllabus.txt")
            .unwrap();

        core.folder_attachment_remove("CS 101", "syllabus.txt")
            .unwrap();

        temp.child("sessions")
            .child("CS 101")
            .child("materials")
            .child("syllabus.txt")
            .assert(predicates::path::missing());
    }

    #[test]
    fn folder_attachment_list_missing_dir_is_empty() {
        let temp = TempDir::new().unwrap();
        temp.child("sessions").create_dir_all().unwrap();
        let core = FsSyncCore::new(temp.path().to_path_buf());

        let listed = core.folder_attachment_list("CS 101").unwrap();
        assert!(listed.is_empty());
    }
}
