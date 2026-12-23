//! Writing a backup.

use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::files::{self, ATTACHMENTS};
use crate::manifest::{
    CAPTURES, DATABASE, FORMAT, FORMAT_VERSION, FileEntry, Kind, LeftOut, MANIFEST, Manifest,
};
use crate::snapshot::{self, Snapshot};
use crate::{Control, Error, Phase, Result, Roots};

#[derive(Clone, Debug)]
pub struct CreateOptions {
    pub app_version: String,
    /// Recordings of meetings and dictations.
    pub recordings: bool,
    /// Screenshots, screen recordings and screen annotations.
    pub captures: bool,
    pub dictations: bool,
    /// Meetings marked sensitive. The CLI leaves them out, as it does
    /// everywhere, since agents run it.
    pub sensitive: bool,
}

#[derive(Clone, Debug)]
pub struct Created {
    pub manifest: Manifest,
    /// The size of the file.
    pub bytes: u64,
}

struct Source {
    name: String,
    path: PathBuf,
    kind: Kind,
}

/// Writes a backup of the database at `database` and the files in `roots` to
/// `target`, replacing what is there only once the new file is complete.
pub async fn create(
    database: &Path,
    roots: &Roots,
    target: &Path,
    options: CreateOptions,
    control: Control,
) -> Result<Created> {
    let folder = target
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .to_path_buf();
    control.tell(Phase::Reading, 0, 0);
    let staging = tempfile::Builder::new()
        .prefix(".librelog-backup-")
        .tempdir_in(&folder)
        // A sandboxed app may write the file the person chose, not beside it.
        .or_else(|_| tempfile::tempdir())
        .map_err(Error::io(&folder))?;
    let library = staging.path().join(DATABASE);
    let snapshot =
        snapshot::take(database, &library, options.sensitive, options.dictations).await?;
    control.check()?;

    let roots = roots.clone();
    let target = target.to_path_buf();
    tokio::task::spawn_blocking(move || {
        // Dropped, and with it the partial file, however this ends.
        let staging = staging;
        write(
            &library,
            snapshot,
            &roots,
            staging.path(),
            &target,
            &options,
            &control,
        )
    })
    .await
    .map_err(|error| Error::damaged(format!("interrupted: {error}")))?
}

fn write(
    library: &Path,
    snapshot: Snapshot,
    roots: &Roots,
    staging: &Path,
    target: &Path,
    options: &CreateOptions,
    control: &Control,
) -> Result<Created> {
    let mut manifest = Manifest {
        format: FORMAT.into(),
        format_version: FORMAT_VERSION,
        created_at: snapshot.created_at.clone(),
        app_version: options.app_version.clone(),
        platform: std::env::consts::OS.into(),
        counts: snapshot.counts,
        left_out: snapshot.left_out.clone(),
        own_ids: snapshot.own_ids.clone(),
        database: FileEntry {
            path: DATABASE.into(),
            size: 0,
            sha256: String::new(),
            kind: Kind::Unknown,
        },
        captures: None,
        files: Vec::new(),
    };
    let mut unreadable = 0;
    let mut sources = gather(&snapshot, roots, options, &mut unreadable);
    let captures = if options.captures {
        captures(roots, &mut sources, &mut manifest)
    } else {
        Vec::new()
    };

    let size_of = |path: &Path| path.metadata().map_or(0, |found| found.len());
    let total = size_of(library)
        + sources
            .iter()
            .map(|source| size_of(&source.path))
            .sum::<u64>();
    crate::require_space(staging, total)?;

    let partial = staging.join("backup.partial");
    let file = File::options()
        .write(true)
        .create_new(true)
        .open(&partial)
        .map_err(Error::io(&partial))?;
    let mut archive = Writer {
        zip: ZipWriter::new(std::io::BufWriter::new(file)),
        partial: &partial,
        control,
        done: 0,
        total,
    };
    manifest.database = archive
        .add(DATABASE, library, Kind::Unknown)?
        .ok_or_else(|| Error::damaged("the database copy went away"))?;
    if !captures.is_empty() {
        let json = serde_json::to_vec(&captures).map_err(|e| Error::damaged(e.to_string()))?;
        manifest.captures = Some(archive.add_bytes(CAPTURES, &json)?);
    }
    for source in &sources {
        match archive.add(&source.name, &source.path, source.kind)? {
            Some(entry) => {
                match entry.kind {
                    Kind::Recording => manifest.counts.recordings += 1,
                    Kind::Attachment | Kind::Material => {
                        manifest.counts.attachments += 1;
                    }
                    _ => {}
                }
                manifest.files.push(entry);
            }
            // Deleted since it was listed, or this user may not read it.
            None => unreadable += 1,
        }
    }
    manifest.counts.annotations = u32::try_from(
        manifest
            .files
            .iter()
            .filter(|file| file.path.ends_with("/annotation.json"))
            .count(),
    )
    .unwrap_or(u32::MAX);
    if unreadable > 0 {
        manifest.left_out.push(LeftOut {
            what: "unreadableFiles".into(),
            count: unreadable,
        });
    }
    let json = serde_json::to_vec(&manifest).map_err(|e| Error::damaged(e.to_string()))?;
    archive.add_bytes(MANIFEST, &json)?;
    control.tell(Phase::Finishing, total, total);
    control.check()?;
    let file = archive
        .zip
        .finish()
        .map_err(|error| zip_error(&partial, error))?
        .into_inner()
        .map_err(|error| Error::io(&partial)(error.into_error()))?;
    file.sync_all().map_err(Error::io(&partial))?;
    drop(file);
    control.check()?;
    if std::fs::rename(&partial, target).is_err() {
        std::fs::copy(&partial, target).map_err(Error::io(target))?;
    }
    Ok(Created {
        bytes: size_of(target),
        manifest,
    })
}

fn gather(
    snapshot: &Snapshot,
    roots: &Roots,
    options: &CreateOptions,
    unreadable: &mut u32,
) -> Vec<Source> {
    let mut sources = Vec::new();
    let mut add = |name: String, path: PathBuf, kind: Kind| {
        if files::plain_path(&name).is_some() {
            sources.push(Source { name, path, kind });
        } else {
            *unreadable += 1;
        }
    };
    let notes = files::note_folders(&roots.vaults);
    for id in &snapshot.notes {
        let Some(folder) = notes.get(id) else {
            continue;
        };
        if options.recordings
            && let Some((name, path)) = files::recording(folder)
        {
            add(format!("notes/{id}/{name}"), path, Kind::Recording);
        }
        for (name, path) in files::files(&folder.join(ATTACHMENTS)) {
            add(
                format!("notes/{id}/{ATTACHMENTS}/{name}"),
                path,
                Kind::Attachment,
            );
        }
    }
    for (id, folder, relative) in &snapshot.materials {
        let path = format!("{folder}/{relative}");
        // The folder and file names stay in the database, since a name that
        // is fine here may not be elsewhere.
        if files::plain_path(id).is_none_or(|names| names.len() != 1)
            || path.split('/').any(|name| matches!(name, "" | "." | ".."))
        {
            continue;
        }
        if let Some(path) = roots
            .vaults
            .iter()
            .map(|vault| vault.join("sessions").join(&path))
            .find(|path| path.is_file())
        {
            add(format!("materials/{id}"), path, Kind::Material);
        }
    }
    if options.recordings {
        for name in &snapshot.dictations {
            let path = roots.dictations.join(name);
            if files::is_plain_name(name) && path.is_file() {
                add(format!("dictations/{name}"), path, Kind::Dictation);
            }
        }
    }
    if options.captures {
        for (name, bundle) in files::folders(&roots.annotations) {
            // Without its manifest it is still being made, or was given up.
            if !bundle.join("annotation.json").is_file() {
                continue;
            }
            annotation_files(&format!("annotations/{name}"), &bundle, 0, &mut add);
        }
    }
    let mut seen = std::collections::HashSet::new();
    sources.retain(|source| seen.insert(source.name.to_lowercase()));
    sources
}

fn annotation_files(
    name: &str,
    folder: &Path,
    depth: usize,
    add: &mut impl FnMut(String, PathBuf, Kind),
) {
    for (file, path) in files::files(folder) {
        add(format!("{name}/{file}"), path, Kind::Annotation);
    }
    if depth < 4 {
        for (inner, path) in files::folders(folder) {
            annotation_files(&format!("{name}/{inner}"), &path, depth + 1, add);
        }
    }
}

/// The captures in the library, whose files go along. One saved to a folder
/// of the person's own is their file, and not Librelog's to pack.
fn captures(
    roots: &Roots,
    sources: &mut Vec<Source>,
    manifest: &mut Manifest,
) -> Vec<anlg_capture_core::Entry> {
    let layout = anlg_capture_core::Layout::new(roots.captures.clone());
    // `Index::load` sets a damaged index aside, which is the app's to do.
    if !layout.index_path().is_file() {
        return Vec::new();
    }
    let entries = std::fs::read(layout.index_path())
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .and_then(|mut index| index.get_mut("entries").map(serde_json::Value::take))
        .and_then(|entries| match entries {
            serde_json::Value::Array(entries) => Some(entries),
            _ => None,
        })
        .unwrap_or_default();
    let mut kept = Vec::new();
    let mut elsewhere = 0;
    for entry in entries {
        let Ok(mut entry) = serde_json::from_value::<anlg_capture_core::Entry>(entry) else {
            continue;
        };
        let path = PathBuf::from(&entry.path);
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| files::is_plain_name(name))
            .map(str::to_owned);
        if !entry.in_library || !layout.in_library(&path) {
            elsewhere += 1;
            continue;
        }
        let (true, true, Some(name)) = (
            path.is_file(),
            anlg_capture_core::layout::is_capture_id(&entry.id),
            name,
        ) else {
            continue;
        };
        sources.push(Source {
            name: format!("captures/{}/{name}", entry.id),
            path,
            kind: Kind::Capture,
        });
        let thumbnail = layout.thumbnail_path(&entry.id);
        if thumbnail.is_file() {
            sources.push(Source {
                name: format!("thumbnails/{}.png", entry.id),
                path: thumbnail,
                kind: Kind::Capture,
            });
        }
        // Where it is on this computer is nobody else's business.
        entry.path = name;
        entry.thumbnail_path = String::new();
        kept.push(entry);
    }
    manifest.counts.captures = u32::try_from(kept.len()).unwrap_or(u32::MAX);
    if elsewhere > 0 {
        manifest.left_out.push(LeftOut {
            what: "capturesElsewhere".into(),
            count: elsewhere,
        });
    }
    kept
}

struct Writer<'a> {
    zip: ZipWriter<std::io::BufWriter<File>>,
    partial: &'a Path,
    control: &'a Control,
    done: u64,
    total: u64,
}

impl Writer<'_> {
    fn options(name: &str) -> SimpleFileOptions {
        let text = [".db", ".json", ".md", ".txt", ".csv", ".html", ".svg"]
            .iter()
            .any(|extension| name.ends_with(extension));
        SimpleFileOptions::default()
            .compression_method(if text {
                CompressionMethod::Deflated
            } else {
                CompressionMethod::Stored
            })
            // Sizes are only known once written, and one may pass 4 GB.
            .large_file(true)
            .unix_permissions(0o600)
    }

    /// Adds the file at `path`, or `None` when it can't be opened.
    fn add(&mut self, name: &str, path: &Path, kind: Kind) -> Result<Option<FileEntry>> {
        self.control.check()?;
        let Ok(mut file) = File::open(path) else {
            return Ok(None);
        };
        self.zip
            .start_file(name, Self::options(name))
            .map_err(|error| zip_error(self.partial, error))?;
        let mut hash = Sha256::new();
        let mut size = 0;
        let mut buffer = vec![0; 256 * 1024];
        loop {
            self.control.check()?;
            let read = match file.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => read,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    tracing::warn!(%error, path = %path.display(), "left out of the backup");
                    self.zip
                        .abort_file()
                        .map_err(|error| zip_error(self.partial, error))?;
                    return Ok(None);
                }
            };
            hash.update(&buffer[..read]);
            self.zip
                .write_all(&buffer[..read])
                .map_err(Error::io(self.partial))?;
            size += read as u64;
            self.done += read as u64;
            self.control
                .tell(Phase::Copying, self.done, self.total.max(self.done));
        }
        Ok(Some(FileEntry {
            path: name.into(),
            size,
            sha256: hex(&hash.finalize()),
            kind,
        }))
    }

    fn add_bytes(&mut self, name: &str, bytes: &[u8]) -> Result<FileEntry> {
        self.zip
            .start_file(name, Self::options(name))
            .map_err(|error| zip_error(self.partial, error))?;
        self.zip.write_all(bytes).map_err(Error::io(self.partial))?;
        Ok(FileEntry {
            path: name.into(),
            size: bytes.len() as u64,
            sha256: hex(&Sha256::digest(bytes)),
            kind: Kind::Unknown,
        })
    }
}

fn zip_error(path: &Path, error: zip::result::ZipError) -> Error {
    match error {
        zip::result::ZipError::Io(error) => Error::io(path)(error),
        error => Error::damaged(error.to_string()),
    }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
