//! Folder changes on disk that can be put back, so a change to the database
//! that fails afterwards leaves both as they were.

use std::path::{Path, PathBuf};

use crate::path::{is_uuid, normalize_folder_path};
use crate::{Error, FsSyncCore, Result};

/// A material that got another name, because the folder it went to had one
/// with the same.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenamedMaterial {
    /// The folder it was in, before the move.
    pub folder_path: String,
    pub from: String,
    pub to: String,
}

/// What was moved, in order.
#[derive(Debug, Default)]
pub struct FolderMove {
    moved: Vec<(PathBuf, PathBuf)>,
    emptied: Vec<PathBuf>,
    pub renamed_materials: Vec<RenamedMaterial>,
}

impl FolderMove {
    fn rename(&mut self, from: &Path, to: &Path) -> Result<()> {
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::rename(from, to)?;
        self.moved.push((from.to_owned(), to.to_owned()));
        Ok(())
    }

    /// Puts everything back where it was.
    pub fn undo(self) {
        for dir in self.emptied.iter().rev() {
            if let Err(error) = std::fs::create_dir_all(dir) {
                tracing::error!(%error, ?dir, "could not put a folder back");
            }
        }
        for (from, to) in self.moved.iter().rev() {
            if let Err(error) = std::fs::rename(to, from) {
                tracing::error!(%error, ?from, "could not put a folder's files back");
            }
        }
    }
}

impl FsSyncCore {
    /// Moves the folder to `new_path`, where the two become one if a folder
    /// is there. A folder with nothing on disk has nothing to move.
    pub fn move_folder(&self, old_path: &str, new_path: &str) -> Result<FolderMove> {
        let old_path = named(old_path)?;
        let new_path = named(new_path)?;
        if old_path == new_path || new_path.starts_with(&format!("{old_path}/")) {
            return Err(Error::Path("folder_move_into_itself".into()));
        }
        let source = self.sessions_dir.join(&old_path);
        let target = self.sessions_dir.join(&new_path);
        let mut done = FolderMove::default();
        if !source.exists() {
            return Ok(done);
        }
        // On most Macs and Windows, a name that only changes its case is
        // already there.
        let same = target.exists() && source.canonicalize()? == target.canonicalize()?;
        let result = if same || !target.exists() {
            done.rename(&source, &target)
        } else {
            // Out of the way first: the target can be the folder it is in.
            let aside = self
                .sessions_dir
                .join(format!(".moving-{}", uuid::Uuid::new_v4()));
            done.rename(&source, &aside)
                .and_then(|()| join_dirs(&mut done, &aside, &target, &old_path))
        };
        match result {
            Ok(()) => Ok(done),
            Err(error) => {
                done.undo();
                Err(error)
            }
        }
    }

    /// Moves the notes on disk in the folder and its subfolders out of it,
    /// whatever folder the database has them in.
    pub fn empty_folder(&self, folder_path: &str) -> Result<FolderMove> {
        let folder = self.sessions_dir.join(named(folder_path)?);
        let mut done = FolderMove::default();
        match move_notes_out(&mut done, &folder, &self.sessions_dir) {
            Ok(()) => Ok(done),
            Err(error) => {
                done.undo();
                Err(error)
            }
        }
    }

    /// Whether `folder` is kept in the directory of `other` or inside it, as
    /// happens on most disks when their names only differ in case.
    pub fn is_inside(&self, folder: &str, other: &str) -> bool {
        let depth = other.split('/').count();
        let top: Vec<&str> = folder.split('/').take(depth).collect();
        top.len() == depth
            && same_dir(
                &self.sessions_dir.join(top.join("/")),
                &self.sessions_dir.join(other),
            )
    }

    /// Deletes the folder with its materials. Refuses while a note is in it.
    pub fn delete_folder(&self, folder_path: &str) -> Result<()> {
        let folder = self.sessions_dir.join(named(folder_path)?);
        if !folder.exists() {
            return Ok(());
        }
        if holds_notes(&folder)? {
            return Err(Error::Path("folder_has_notes".into()));
        }
        std::fs::remove_dir_all(&folder)?;
        Ok(())
    }
}

#[cfg(unix)]
fn same_dir(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (a.metadata(), b.metadata()) {
        (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
        _ => false,
    }
}

#[cfg(not(unix))]
fn same_dir(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

fn named(path: &str) -> Result<String> {
    let path = normalize_folder_path(path)?;
    if path.is_empty() {
        return Err(Error::Path("folder_root_not_allowed".into()));
    }
    Ok(path)
}

fn is_note_dir(path: &Path) -> bool {
    path.is_dir()
        && path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(is_uuid)
}

fn entries(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut paths = std::fs::read_dir(dir)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<std::io::Result<Vec<_>>>()?;
    paths.sort();
    Ok(paths)
}

fn join_dirs(done: &mut FolderMove, from: &Path, to: &Path, old_path: &str) -> Result<()> {
    for path in entries(from)? {
        let Some(name) = path.file_name() else {
            continue;
        };
        let target = to.join(name);
        if !target.exists() {
            done.rename(&path, &target)?;
        } else if path.is_dir() && target.is_dir() && !is_note_dir(&path) {
            let inside = format!("{old_path}/{}", name.to_string_lossy());
            join_dirs(done, &path, &target, &inside)?;
        } else {
            let free = free_name(to, &path)?;
            let material = path.is_file() && from.file_name().is_some_and(|dir| dir == "materials");
            if material {
                done.renamed_materials.push(RenamedMaterial {
                    folder_path: old_path
                        .rsplit_once('/')
                        .map_or("", |(folder, _)| folder)
                        .to_owned(),
                    from: name.to_string_lossy().into_owned(),
                    to: free
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                });
            }
            done.rename(&path, &free)?;
        }
    }
    std::fs::remove_dir(from)?;
    done.emptied.push(from.to_owned());
    Ok(())
}

/// A name for `path` that nothing in `dir` has.
fn free_name(dir: &Path, path: &Path) -> Result<PathBuf> {
    // Two folders of one note can't become one, nor sit side by side.
    if is_note_dir(path) {
        return Err(Error::Path("session_target_exists".into()));
    }
    let part = |part: Option<&std::ffi::OsStr>| {
        part.map(|part| part.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    let stem = part(path.file_stem());
    let extension = path
        .extension()
        .map(|extension| format!(".{}", extension.to_string_lossy()))
        .unwrap_or_default();
    let mut counter = 1;
    loop {
        let candidate = dir.join(format!("{stem} {counter}{extension}"));
        if !candidate.exists() {
            return Ok(candidate);
        }
        counter += 1;
    }
}

fn move_notes_out(done: &mut FolderMove, folder: &Path, to: &Path) -> Result<()> {
    if !folder.exists() {
        return Ok(());
    }
    for path in entries(folder)? {
        if is_note_dir(&path) {
            let target = to.join(path.file_name().unwrap_or_default());
            if target.exists() {
                return Err(Error::Path("session_target_exists".into()));
            }
            done.rename(&path, &target)?;
        } else if path.is_dir() {
            move_notes_out(done, &path, to)?;
        }
    }
    Ok(())
}

fn holds_notes(folder: &Path) -> Result<bool> {
    for path in entries(folder)? {
        if is_note_dir(&path) || (path.is_dir() && holds_notes(&path)?) {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use assert_fs::TempDir;

    use super::*;
    use crate::test_fixtures::{UUID_1, UUID_2};

    fn write(root: &Path, path: &str) {
        let path = root.join("sessions").join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, path.to_string_lossy().as_bytes()).unwrap();
    }

    fn files(root: &Path) -> Vec<String> {
        fn walk(dir: &Path, base: &Path, found: &mut Vec<String>) {
            for path in entries(dir).unwrap() {
                if path.is_dir() {
                    walk(&path, base, found);
                } else {
                    found.push(crate::path::to_relative_path(&path, base));
                }
            }
        }
        let base = root.join("sessions");
        let mut found = Vec::new();
        walk(&base, &base, &mut found);
        found
    }

    #[test]
    fn joining_folders_keeps_every_file_and_can_be_undone() {
        let temp = TempDir::new().unwrap();
        let core = FsSyncCore::new(temp.path().to_path_buf());
        write(temp.path(), &format!("Work/{UUID_1}/note.md"));
        write(temp.path(), "Work/materials/plan.pdf");
        write(temp.path(), &format!("Work/Work/{UUID_2}/note.md"));
        write(temp.path(), "Work/Work/materials/plan.pdf");
        let before = files(temp.path());

        // Into the folder it is in, which is also the one it becomes.
        core.move_folder("Work/Work", "Work").unwrap().undo();
        assert_eq!(files(temp.path()), before);

        let done = core.move_folder("Work/Work", "Work").unwrap();
        assert_eq!(
            done.renamed_materials,
            [RenamedMaterial {
                folder_path: "Work/Work".into(),
                from: "plan.pdf".into(),
                to: "plan 1.pdf".into(),
            }]
        );
        let mut expected = vec![
            format!("Work/{UUID_1}/note.md"),
            format!("Work/{UUID_2}/note.md"),
            "Work/materials/plan 1.pdf".into(),
            "Work/materials/plan.pdf".into(),
        ];
        expected.sort();
        let mut after = files(temp.path());
        after.sort();
        assert_eq!(after, expected);
        assert!(!temp.path().join("sessions/Work/Work").exists());
    }

    #[test]
    fn deleting_a_folder_never_takes_a_note_with_it() {
        let temp = TempDir::new().unwrap();
        let core = FsSyncCore::new(temp.path().to_path_buf());
        write(temp.path(), &format!("Work/Deep/{UUID_1}/audio.wav"));
        write(temp.path(), "Work/materials/plan.pdf");

        assert!(core.delete_folder("Work").is_err());
        core.empty_folder("Work").unwrap();
        core.delete_folder("Work").unwrap();

        assert_eq!(files(temp.path()), [format!("{UUID_1}/audio.wav")]);
    }

    #[test]
    fn folders_never_leave_the_notes_folder() {
        let temp = TempDir::new().unwrap();
        let core = FsSyncCore::new(temp.path().to_path_buf());
        write(temp.path(), "Work/materials/plan.pdf");
        std::fs::create_dir_all(temp.path().join("outside")).unwrap();

        for bad in ["", "../outside", "Work/Inside"] {
            assert!(core.move_folder("Work", bad).is_err(), "{bad}");
        }
        for bad in ["", "../outside"] {
            assert!(core.delete_folder(bad).is_err(), "{bad}");
        }
        assert!(temp.path().join("outside").exists());
    }
}
