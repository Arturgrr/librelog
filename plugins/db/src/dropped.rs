//! Recordings dropped on the app window. The main window keeps the webview's
//! own drag and drop, which the note editor needs, so a dropped file reaches
//! the app as bytes without its path. They are written here in chunks under
//! the file's own name, which becomes the note's title, then queued like an
//! imported recording, which takes its own copy.

use std::io::Write;
use std::path::{Path, PathBuf};

use base64::Engine;

/// Where dropped recordings wait to be queued.
pub(crate) fn root() -> PathBuf {
    std::env::temp_dir().join("librelog-dropped-recordings")
}

/// The file one upload writes: `<root>/<upload id>/<file name>`. The id must
/// be a UUID and the name a plain file name, so neither can reach outside
/// the upload's folder.
pub(crate) fn upload_path(
    root: &Path,
    upload_id: &str,
    file_name: &str,
) -> Result<PathBuf, String> {
    let id = uuid::Uuid::parse_str(upload_id).map_err(|_| "Invalid upload id".to_string())?;
    let plain = Path::new(file_name)
        .file_name()
        .is_some_and(|name| name == std::ffi::OsStr::new(file_name));
    if !plain || file_name.contains(['/', '\\']) {
        return Err("Invalid file name".to_string());
    }
    Ok(root.join(id.hyphenated().to_string()).join(file_name))
}

/// Appends one base64 chunk to the upload; the first chunk starts the file
/// over.
pub(crate) fn append_chunk(path: &Path, chunk_base64: &str, first: bool) -> Result<(), String> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(chunk_base64)
        .map_err(|error| error.to_string())?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(!first)
        .truncate(first)
        .open(path)
        .map_err(|error| error.to_string())?;
    file.write_all(&bytes).map_err(|error| error.to_string())
}

/// Removes the upload's folder once the import queue has its own copy.
pub(crate) fn discard(path: &Path) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "6f1c2c1e-6c1b-4b49-9d0b-2f4f0e6b1a11";

    #[test]
    fn upload_path_keeps_the_name_inside_the_upload_folder() {
        let root = Path::new("/drops");
        assert_eq!(
            upload_path(root, ID, "Weekly sync.m4a").unwrap(),
            root.join(ID).join("Weekly sync.m4a")
        );
        for name in ["", ".", "..", "../x.wav", "a/b.wav", "a\\b.wav"] {
            assert!(upload_path(root, ID, name).is_err(), "{name:?}");
        }
        assert!(upload_path(root, "../x", "a.wav").is_err());
    }

    #[test]
    fn chunks_append_and_the_first_starts_over() {
        let dir = tempfile::tempdir().unwrap();
        let path = upload_path(dir.path(), ID, "a.wav").unwrap();
        let b64 = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);

        append_chunk(&path, &b64(b"stale"), true).unwrap();
        append_chunk(&path, &b64(b"ab"), true).unwrap();
        append_chunk(&path, &b64(b"cd"), false).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"abcd");
        assert!(append_chunk(&path, "not base64!", false).is_err());

        discard(&path);
        assert!(!path.parent().unwrap().exists());
    }
}
