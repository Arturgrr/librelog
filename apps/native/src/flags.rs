//! What the app remembers of itself in `store.json`, where the current app has
//! it: whether the first setup is done, the pinned notes and the ones opened
//! last.

use std::{io, path::Path, sync::Mutex};

use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};

pub const FILE: &str = "store.json";
const SCOPE: &str = "desktop";
/// Where the current app keeps what it knows of its versions.
pub const UPDATES: &str = "updater2";

pub const SETUP_NEEDED: &str = "OnboardingNeeded2";
pub const PINNED: &str = "PinnedTabs";
pub const RECENT: &str = "RecentlyOpenedSessions";

static WRITING: Mutex<()> = Mutex::new(());

fn read(profile: &Path) -> io::Result<Map<String, Value>> {
    match std::fs::read(profile.join(FILE)) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Map::new()),
        Err(error) => Err(error),
    }
}

/// The scope is a JSON text inside the JSON of the file.
fn scope(file: &Map<String, Value>, name: &str) -> io::Result<Map<String, Value>> {
    match file.get(name).and_then(Value::as_str) {
        Some(text) => Ok(serde_json::from_str(text)?),
        None => Ok(Map::new()),
    }
}

/// Whether what the app remembers can be read.
pub fn check(profile: &Path) -> io::Result<()> {
    scope(&read(profile)?, SCOPE).map(drop)
}

/// Takes the pins and the notes opened last of `from`, where this profile has
/// none.
pub fn take_from(from: &Path, profile: &Path) -> io::Result<()> {
    let theirs = scope(&read(from)?, SCOPE)?;
    let own = scope(&read(profile)?, SCOPE)?;
    for key in [PINNED, RECENT] {
        if let Some(value) = theirs.get(key).filter(|_| !own.contains_key(key)) {
            set(profile, key, value)?;
        }
    }
    Ok(())
}

/// Nothing when it was never set, or can't be read.
pub fn get<T: DeserializeOwned>(profile: &Path, key: &str) -> Option<T> {
    get_in(profile, SCOPE, key)
}

pub fn get_in<T: DeserializeOwned>(profile: &Path, name: &str, key: &str) -> Option<T> {
    let found = read(profile).and_then(|file| Ok(scope(&file, name)?.remove(key)));
    match found {
        Ok(value) => serde_json::from_value(value?).ok(),
        Err(error) => {
            tracing::warn!(%error, "could not read what the app remembers");
            None
        }
    }
}

/// A file that can't be read is left as it is.
pub fn set(profile: &Path, key: &str, value: impl Serialize) -> io::Result<()> {
    set_in(profile, SCOPE, [(key, serde_json::to_value(value)?)])
}

pub fn set_in<const N: usize>(
    profile: &Path,
    name: &str,
    values: [(&str, Value); N],
) -> io::Result<()> {
    let _one_at_a_time = WRITING.lock();
    let mut file = read(profile)?;
    let mut scope = scope(&file, name)?;
    scope.extend(values.map(|(key, value)| (key.to_owned(), value)));
    file.insert(name.into(), serde_json::to_string(&scope)?.into());
    let text = serde_json::to_string_pretty(&file)?;
    anlg_storage::fs::atomic_write(&profile.join(FILE), &text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_current_app_wrote_is_read_and_kept() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join(FILE);
        std::fs::write(
            &file,
            r#"{"other":1,"desktop":"{\"OnboardingNeeded2\":false,\"DismissedToasts\":[\"a\"]}"}"#,
        )
        .unwrap();
        assert_eq!(get(folder.path(), SETUP_NEEDED), Some(false));
        assert_eq!(get::<String>(folder.path(), PINNED), None);

        set(folder.path(), PINNED, "[]").unwrap();
        let written = std::fs::read_to_string(&file).unwrap();
        let written: Value = serde_json::from_str(&written).unwrap();
        assert_eq!(written["other"], 1);
        let scope: Value = serde_json::from_str(written["desktop"].as_str().unwrap()).unwrap();
        assert_eq!(scope["DismissedToasts"][0], "a");
        assert_eq!(scope["OnboardingNeeded2"], false);
        assert_eq!(scope["PinnedTabs"], "[]");
    }

    #[test]
    fn a_damaged_file_is_not_replaced() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join(FILE);
        std::fs::write(&file, "{").unwrap();
        assert_eq!(get::<bool>(folder.path(), SETUP_NEEDED), None);
        assert!(set(folder.path(), SETUP_NEEDED, false).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{");
    }
}
