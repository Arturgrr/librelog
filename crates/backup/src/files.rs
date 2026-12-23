//! Names and folders: which files belong to a note, and which names a file
//! from an archive may take.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The recording of a note, in the order the app looks for it.
pub(crate) const RECORDINGS: [&str; 3] = ["audio.mp3", "audio.wav", "audio.ogg"];
pub(crate) const ATTACHMENTS: &str = "attachments";
/// The start of the name a file has while it is being restored.
pub(crate) const PARTIAL: &str = ".librelog-restore-";

/// Whether `name` can be one file or folder name on every system: nothing
/// that leaves its folder, names a device or a stream, or can't be shown.
pub(crate) fn is_plain_name(name: &str) -> bool {
    const DEVICES: [&str; 4] = ["con", "prn", "aux", "nul"];
    let stem = name.split('.').next().unwrap_or_default().to_lowercase();
    let numbered = |prefix: &str| {
        stem.strip_prefix(prefix)
            .is_some_and(|rest| rest.len() == 1 && rest.chars().all(|c| c.is_ascii_digit()))
    };
    !name.is_empty()
        && name.len() <= 255
        && !name.starts_with('.')
        && !name.ends_with(['.', ' '])
        && !name.contains(['/', '\\', ':', '<', '>', '"', '|', '?', '*'])
        && !name.chars().any(char::is_control)
        && !DEVICES.contains(&stem.as_str())
        && !numbered("com")
        && !numbered("lpt")
}

pub(crate) fn is_uuid(name: &str) -> bool {
    uuid::Uuid::try_parse(name).is_ok()
}

/// `path` as its names, when each is a plain one.
pub(crate) fn plain_path(path: &str) -> Option<Vec<&str>> {
    let names: Vec<&str> = path.split('/').collect();
    names
        .iter()
        .all(|name| is_plain_name(name))
        .then_some(names)
}

/// The folder of every note in the vaults, by the note's id. Older versions
/// kept them inside folders of their own.
pub(crate) fn note_folders(vaults: &[PathBuf]) -> HashMap<String, PathBuf> {
    fn walk(dir: &Path, depth: usize, found: &mut HashMap<String, PathBuf>) {
        for (name, path) in folders(dir) {
            if is_uuid(&name) {
                found.entry(name).or_insert(path);
            } else if depth < 32 {
                walk(&path, depth + 1, found);
            }
        }
    }
    let mut found = HashMap::new();
    for vault in vaults {
        walk(&vault.join("sessions"), 0, &mut found);
    }
    found
}

fn entries(dir: &Path, wanted: fn(&std::fs::FileType) -> bool) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<_> = entries
        .filter_map(Result::ok)
        // The type of the entry itself: a link is neither a file nor a folder.
        .filter(|entry| entry.file_type().is_ok_and(|kind| wanted(&kind)))
        .filter_map(|entry| Some((entry.file_name().into_string().ok()?, entry.path())))
        .filter(|(name, _)| !name.starts_with('.'))
        .collect();
    found.sort();
    found
}

/// The folders directly in `dir`, by name; hidden ones and links are not.
pub(crate) fn folders(dir: &Path) -> Vec<(String, PathBuf)> {
    entries(dir, std::fs::FileType::is_dir)
}

/// The files directly in `dir`, by name; hidden ones and links are not.
pub(crate) fn files(dir: &Path) -> Vec<(String, PathBuf)> {
    entries(dir, std::fs::FileType::is_file)
}

pub(crate) fn recording(note: &Path) -> Option<(String, PathBuf)> {
    RECORDINGS
        .iter()
        .map(|name| ((*name).to_owned(), note.join(name)))
        .find(|(_, path)| path.symlink_metadata().is_ok_and(|found| found.is_file()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_names_that_stay_in_their_folder_on_every_system_are_plain() {
        for bad in [
            "", ".", "..", ".hidden", "a/b", "a\\b", "C:", "x:stream", "nul", "COM1.txt", "end.",
            "end ", "a\0b", "a\nb",
        ] {
            assert!(!is_plain_name(bad), "{bad:?}");
        }
        for good in ["audio.mp3", "Reunião – ação.png", "console.log", "a..b"] {
            assert!(is_plain_name(good), "{good:?}");
        }
        assert!(plain_path("notes/../x").is_none());
        assert!(plain_path("/etc/passwd").is_none());
    }
}
