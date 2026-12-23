//! Reading a backup, which may have been damaged or made by anybody: nothing
//! in it is believed before it is checked.

use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use zip::ZipArchive;

use crate::create::hex;
use crate::files::{self, PARTIAL};
use crate::manifest::{FileEntry, MANIFEST, MAX_MANIFEST_BYTES, Manifest};
use crate::{Control, Error, Result};

/// More than a packed database or text ever shrinks; a file that claims more
/// is made to fill the disk.
const MAX_RATIO: u64 = 200;
/// Below this size the ratio says nothing.
const RATIO_FLOOR: u64 = 64 * 1024 * 1024;

pub(crate) struct Archive {
    path: PathBuf,
    zip: ZipArchive<File>,
    pub manifest: Manifest,
}

impl Archive {
    pub fn open(path: &Path) -> Result<Self> {
        let mut file = File::open(path).map_err(Error::io(path))?;
        let mut magic = [0; 4];
        if file.read_exact(&mut magic).is_err() || &magic != b"PK\x03\x04" {
            return Err(Error::NotABackup);
        }
        // The list of files is at the end, so a file cut short has none.
        let mut zip = ZipArchive::new(file).map_err(|error| match error {
            zip::result::ZipError::Io(error)
                if error.kind() != std::io::ErrorKind::UnexpectedEof =>
            {
                Error::io(path)(error)
            }
            _ => Error::damaged("it ends too early"),
        })?;
        let mut bytes = Vec::new();
        {
            let entry = zip.by_name(MANIFEST).map_err(|_| Error::NotABackup)?;
            if entry.size() > MAX_MANIFEST_BYTES {
                return Err(Error::damaged("its manifest is too large"));
            }
            entry
                .take(MAX_MANIFEST_BYTES)
                .read_to_end(&mut bytes)
                .map_err(|error| Error::damaged(format!("manifest: {error}")))?;
        }
        let manifest = Manifest::parse(&bytes)?;
        let mut archive = Self {
            path: path.to_path_buf(),
            zip,
            manifest,
        };
        archive.check()?;
        Ok(archive)
    }

    /// The manifest and the list of files agree, no name leaves its folder
    /// and no size is a trap.
    fn check(&mut self) -> Result<()> {
        let mut names = std::collections::HashSet::new();
        let entries = std::iter::once(&self.manifest.database)
            .chain(&self.manifest.captures)
            .chain(&self.manifest.files);
        for entry in entries {
            if files::plain_path(&entry.path).is_none() || !names.insert(&entry.path) {
                return Err(Error::damaged(format!("unusable name {:?}", entry.path)));
            }
            let Ok(found) = self.zip.by_name(&entry.path) else {
                return Err(Error::damaged(format!("{} is missing", entry.path)));
            };
            if found.size() != entry.size {
                return Err(Error::damaged(format!("{} has another size", entry.path)));
            }
            if entry.size > RATIO_FLOOR && entry.size / MAX_RATIO > found.compressed_size() {
                return Err(Error::damaged(format!(
                    "{} unpacks to more than it should",
                    entry.path
                )));
            }
        }
        Ok(())
    }

    /// Unpacks `entry` into `out`, up to its size, and checks its SHA-256.
    pub fn unpack(
        &mut self,
        entry: &FileEntry,
        out: &mut impl Write,
        out_path: &Path,
        control: &Control,
        read_bytes: &mut dyn FnMut(u64),
    ) -> Result<()> {
        let mut source = self
            .zip
            .by_name(&entry.path)
            .map_err(|_| Error::damaged(format!("{} is missing", entry.path)))?
            // One byte more tells a longer file from a whole one.
            .take(entry.size.saturating_add(1));
        let mut hash = Sha256::new();
        let mut size = 0;
        let mut buffer = vec![0; 256 * 1024];
        loop {
            control.check()?;
            let read = match source.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => read,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(Error::damaged(format!("{}: {error}", entry.path))),
            };
            size += read as u64;
            if size > entry.size {
                return Err(Error::damaged(format!("{} is too long", entry.path)));
            }
            hash.update(&buffer[..read]);
            out.write_all(&buffer[..read])
                .map_err(Error::io(out_path))?;
            read_bytes(read as u64);
        }
        if size != entry.size || !hex(&hash.finalize()).eq_ignore_ascii_case(&entry.sha256) {
            return Err(Error::damaged(format!("{} was changed", entry.path)));
        }
        Ok(())
    }

    /// Restores `entry` as `folder`/`name` unless something is there. The
    /// file gets its name only once it is whole and checked. False when
    /// there was something.
    pub fn restore(
        &mut self,
        entry: &FileEntry,
        root: &Path,
        folder: &Path,
        name: &str,
        control: &Control,
        read_bytes: &mut dyn FnMut(u64),
    ) -> Result<bool> {
        if !files::is_plain_name(name) {
            return Err(Error::damaged(format!("unusable name {name:?}")));
        }
        ensure_folder(root, folder)?;
        let target = folder.join(name);
        if target.symlink_metadata().is_ok() {
            return Ok(false);
        }
        let mut partial = tempfile::Builder::new()
            .prefix(PARTIAL)
            .tempfile_in(folder)
            .map_err(Error::io(folder))?;
        self.unpack(entry, partial.as_file_mut(), &target, control, read_bytes)?;
        partial.as_file().sync_all().map_err(Error::io(&target))?;
        match partial.persist_noclobber(&target) {
            Ok(_) => Ok(true),
            Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
            // A volume that can't rename without replacing.
            Err(error) if target.symlink_metadata().is_err() => error
                .file
                .persist(&target)
                .map(|_| true)
                .map_err(|error| Error::io(&target)(error.error)),
            Err(error) => Err(Error::io(&target)(error.error)),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// Creates `folder` inside `root`, going through no link on the way: one
/// planted there would send files elsewhere.
fn ensure_folder(root: &Path, folder: &Path) -> Result<()> {
    std::fs::create_dir_all(root).map_err(Error::io(root))?;
    let inner = folder
        .strip_prefix(root)
        .map_err(|_| Error::damaged("a file outside its folder"))?;
    let mut path = root.to_path_buf();
    for name in inner.components() {
        path.push(name);
        match std::fs::create_dir(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(Error::io(&path)(error)),
        }
        let found = path.symlink_metadata().map_err(Error::io(&path))?;
        if !found.is_dir() {
            return Err(Error::damaged(format!(
                "{} is not a folder",
                path.display()
            )));
        }
    }
    Ok(())
}
