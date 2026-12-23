//! Portable mode: with a file or folder named `portable` beside the program, everything Librelog
//! keeps goes to `data` beside it too, so it runs from a USB drive and leaves its files there.
//!
//! The folders themselves change in one place: the workspace's `dirs` (`crates/dirs`) asks this
//! crate, so Tauri, its plugins and every crate follow. Windows only.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Explorer hides extensions, so a `portable` made there is often `portable.txt`.
const MARKERS: [&str; 2] = ["portable", "portable.txt"];
/// Folders of the app that hold programs of its own, such as the command-line tool.
const PROGRAM_FOLDERS: [&str; 2] = ["cli", "bin"];
const PLACE_FILE: &str = "place.txt";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Portable {
    root: PathBuf,
}

/// The portable copy this process runs from; None in an installed one.
pub fn current() -> Option<&'static Portable> {
    static CURRENT: OnceLock<Option<Portable>> = OnceLock::new();
    CURRENT
        .get_or_init(|| {
            if !cfg!(windows) {
                return None;
            }
            Portable::of_program(&std::env::current_exe().ok()?)
        })
        .as_ref()
}

pub fn is_portable() -> bool {
    current().is_some()
}

impl Portable {
    /// The portable copy `program` belongs to, by the marker beside it.
    pub fn of_program(program: &Path) -> Option<Self> {
        let folder = program.parent()?;
        let above = folder
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| {
                PROGRAM_FOLDERS
                    .iter()
                    .any(|own| own.eq_ignore_ascii_case(name))
            })
            .and_then(|_| folder.parent());
        [Some(folder), above]
            .into_iter()
            .flatten()
            .find(|folder| MARKERS.iter().any(|marker| folder.join(marker).exists()))
            .map(|root| Self {
                root: root.to_path_buf(),
            })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Stands for the user's roaming application data: notes, settings, models.
    pub fn data_dir(&self) -> PathBuf {
        self.root.join("data")
    }

    /// Stands for the user's local application data: logs, caches, the web view's profile.
    pub fn local_dir(&self) -> PathBuf {
        self.data_dir().join("local")
    }

    pub fn temp_dir(&self) -> PathBuf {
        self.data_dir().join("temp")
    }

    /// Makes the folders and checks that they can be written, as a write-protected drive or a
    /// CD can't, then points this process and those it starts to the temporary folder there.
    /// Call it before anything else.
    pub fn prepare(&self) -> io::Result<()> {
        self.check_writable()?;
        if cfg!(windows) {
            for name in ["TMP", "TEMP"] {
                // SAFETY: Windows guards its environment itself, so other threads may read it.
                unsafe { std::env::set_var(name, self.temp_dir()) };
            }
        }
        Ok(())
    }

    fn check_writable(&self) -> io::Result<()> {
        std::fs::create_dir_all(self.local_dir())?;
        std::fs::create_dir_all(self.temp_dir())?;
        let probe = self
            .data_dir()
            .join(format!(".write-check-{}", std::process::id()));
        std::fs::write(&probe, b"ok")?;
        std::fs::remove_file(&probe)
    }

    /// Deletes what an earlier run left in the temporary folder over a day ago.
    pub fn clean_temp(&self) {
        let Ok(entries) = std::fs::read_dir(self.temp_dir()) else {
            return;
        };
        for entry in entries.flatten() {
            let old = entry
                .metadata()
                .and_then(|metadata| metadata.modified())
                .is_ok_and(|time| {
                    time.elapsed()
                        .is_ok_and(|age| age > std::time::Duration::from_secs(24 * 60 * 60))
                });
            if old {
                let path = entry.path();
                let _ = std::fs::remove_file(&path).or_else(|_| std::fs::remove_dir_all(&path));
            }
        }
    }

    /// Where the folder was when [`Self::remember_place`] last ran, if that was elsewhere: the
    /// drive letter changes from one computer to the next.
    pub fn moved_from(&self) -> Option<PathBuf> {
        let before = std::fs::read_to_string(self.data_dir().join(PLACE_FILE)).ok()?;
        let before = PathBuf::from(before.trim_end_matches(['\r', '\n']));
        (!before.as_os_str().is_empty() && before != self.root).then_some(before)
    }

    /// Call it once the paths saved under the earlier place were brought here.
    pub fn remember_place(&self) -> io::Result<()> {
        let Some(root) = self.root.to_str() else {
            return Ok(());
        };
        std::fs::write(self.data_dir().join(PLACE_FILE), root)
    }
}

/// The ways a path inside `folder` starts in saved text: inside JSON kept as a JSON string,
/// inside JSON, as Windows writes it and with forward slashes.
pub fn spellings(folder: &str) -> [String; 4] {
    let folder = folder.trim_end_matches(['\\', '/']);
    let separator = if folder.contains('\\') || folder.ends_with(':') {
        '\\'
    } else {
        std::path::MAIN_SEPARATOR
    };
    let native = format!("{folder}{separator}");
    [
        native.replace('\\', r"\\\\"),
        native.replace('\\', r"\\"),
        native.replace('\\', "/"),
        native,
    ]
}

/// `text` with every path inside `from` moved into `to`, whichever way it is written.
pub fn moved(text: &str, from: &str, to: &str) -> String {
    spellings(from)
        .iter()
        .zip(spellings(to))
        .fold(text.to_string(), |text, (from, to)| text.replace(from, &to))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: PathBuf) -> PathBuf {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"").unwrap();
        path
    }

    #[test]
    fn a_marker_beside_the_program_keeps_everything_beside_it() {
        let drive = tempfile::tempdir().unwrap();
        let app = write(drive.path().join("Librelog/librelog.exe"));
        let tool = write(drive.path().join("Librelog/cli/librelog-cli.exe"));
        assert_eq!(Portable::of_program(&app), None);

        write(drive.path().join("Librelog/portable.txt"));
        let root = drive.path().join("Librelog");
        let portable = Portable::of_program(&app).unwrap();
        assert_eq!(portable.root(), root);
        assert_eq!(Portable::of_program(&tool).as_ref(), Some(&portable));
        for folder in [
            portable.data_dir(),
            portable.local_dir(),
            portable.temp_dir(),
        ] {
            assert!(folder.starts_with(root.join("data")));
        }
        // Only the app's own folders look above themselves.
        let other = write(root.join("data/other.exe"));
        assert_eq!(Portable::of_program(&other), None);
    }

    #[test]
    fn a_folder_that_cannot_be_written_is_an_error() {
        let drive = tempfile::tempdir().unwrap();
        let portable = Portable {
            root: drive.path().to_path_buf(),
        };
        portable.check_writable().unwrap();
        assert_eq!(std::fs::read_dir(portable.data_dir()).unwrap().count(), 2);

        // A file where the data folder belongs fails on every system, also for root.
        let portable = Portable {
            root: write(drive.path().join("file")),
        };
        assert!(portable.check_writable().is_err());
    }

    #[test]
    fn a_new_place_is_noticed_until_it_is_remembered() {
        let drive = tempfile::tempdir().unwrap();
        let portable = Portable {
            root: drive.path().to_path_buf(),
        };
        portable.check_writable().unwrap();
        assert_eq!(portable.moved_from(), None);
        std::fs::write(portable.data_dir().join(PLACE_FILE), r"E:\Librelog").unwrap();
        assert_eq!(portable.moved_from(), Some(r"E:\Librelog".into()));
        portable.remember_place().unwrap();
        assert_eq!(portable.moved_from(), None);
    }

    #[test]
    fn saved_paths_follow_the_drive_letter() {
        let to_f = |text| moved(text, r"E:\Librelog", r"F:\Librelog");
        assert_eq!(to_f(r"E:\Librelog\data\a.wav"), r"F:\Librelog\data\a.wav");
        assert_eq!(
            to_f(r#"["E:\\Librelog\\data\\x","E:\\Librelog 2\\x"]"#),
            r#"["F:\\Librelog\\data\\x","E:\\Librelog 2\\x"]"#
        );
        assert_eq!(
            to_f(r#""[\"E:\\\\Librelog\\\\data\"]""#),
            r#""[\"F:\\\\Librelog\\\\data\"]""#
        );
        assert_eq!(to_f("E:/Librelog/data/a"), "F:/Librelog/data/a");
        assert_eq!(
            moved(r"E:\data\a", r"E:\", r"G:\Tools\"),
            r"G:\Tools\data\a"
        );
    }
}
