//! The editor's Save As: a PNG the editor made, written where the user
//! chose. It adds no entry; written over a capture's own file, it saves
//! that capture as Save does (a JPEG stays a JPEG) and refreshes its entry.

use std::path::Path;
use std::sync::Arc;

use anlg_capture_core::fs::write_atomic;

use crate::Error;
use crate::library::{from_base64, read_png};
use crate::session::Session;

impl Session {
    /// Writes a base64 PNG of at most 80 MB to `dest`, an absolute file path,
    /// replacing what is there. Blocks.
    pub fn export_png(self: &Arc<Self>, dest: &Path, png_base64: &str) -> Result<(), Error> {
        self.export_png_bytes(dest, from_base64(png_base64)?)
    }

    /// [`Session::export_png`] with the bytes of the PNG.
    pub fn export_png_bytes(self: &Arc<Self>, dest: &Path, png: Vec<u8>) -> Result<(), Error> {
        let capture = if dest.is_absolute() {
            self.entry_at(dest)?
        } else {
            None
        };
        match capture {
            Some(entry) if entry.kind == anlg_capture_core::Kind::Screenshot => {
                self.save_edited_png(&entry.id, png, true, false).map(drop)
            }
            Some(_) => Err(Error::OverRecording),
            None => write_png(dest, &png),
        }
    }
}

fn write_png(dest: &Path, png: &[u8]) -> Result<(), Error> {
    if !dest.is_absolute() || dest.file_name().is_none() || dest.is_dir() {
        return Err(Error::BadDestination);
    }
    read_png(png)?;
    write_atomic(dest, png, false)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png() -> Vec<u8> {
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::RgbaImage::new(2, 1)
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        bytes.into_inner()
    }

    #[test]
    fn export_png_writes_only_a_real_png_to_an_absolute_path() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("edited.png");

        assert!(matches!(
            write_png(Path::new("edited.png"), &png()),
            Err(Error::BadDestination)
        ));
        assert!(matches!(
            write_png(&dest, b"GIF89a"),
            Err(Error::BadImage(_))
        ));
        assert!(!dest.exists());

        write_png(&dest, &png()).unwrap();
        let written = std::fs::read(&dest).unwrap();
        assert!(written.starts_with(b"\x89PNG"));
    }
}
