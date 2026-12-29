//! Which app this is. Until it takes the place of the current one, it is a
//! preview beside it, with everything of its own; `LIBRELOG_NATIVE_REPLACES=1`
//! builds the one that takes its place.

use std::path::{Path, PathBuf};

/// Takes the place of the current app.
pub const REPLACES: bool = cfg!(replaces_current_app);

/// The one of the release, from `apps/desktop/package.json`.
pub const VERSION: &str = env!("LIBRELOG_VERSION");

pub const APP_ID: &str = if REPLACES {
    CURRENT_APP
} else {
    "com.arturgrr.librelog.native"
};

pub const NAME: &str = if REPLACES {
    "Librelog"
} else {
    "Librelog Native"
};

/// Of the links that open this app.
pub const SCHEME: &str = if REPLACES {
    "librelog"
} else {
    "librelog-native"
};

/// What says which version is out. The preview never reads the one of the
/// current app.
pub const FEED: &str = if REPLACES {
    "https://github.com/Arturgrr/librelog/releases/latest/download/latest.json"
} else {
    "https://github.com/Arturgrr/librelog/releases/latest/download/latest-native.json"
};

pub const CURRENT_APP: &str = "com.arturgrr.librelog";
/// Has its own files and the database of the current app.
pub const NIGHTLY: &str = "com.arturgrr.librelog.nightly";

/// The ids of the current app, one for each channel.
pub const CURRENT_APPS: &[&str] = &[
    CURRENT_APP,
    NIGHTLY,
    "com.arturgrr.librelog.staging",
    "com.arturgrr.librelog.dev",
    "com.arturgrr.librelog.desktop",
];

/// Where a release of the current app keeps its data, inside the data folder of
/// the person. What belongs to the id, such as the recordings of dictations,
/// is in a folder with that name.
pub const CURRENT_FOLDER: &str = "librelog";

/// The folder of this app inside the data folder of the person.
pub fn folder(data: &Path) -> PathBuf {
    data.join(if REPLACES { CURRENT_FOLDER } else { APP_ID })
}

/// The folders that the current app uses.
pub fn current_folders(data: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    std::iter::once(&CURRENT_FOLDER)
        .chain(CURRENT_APPS)
        .map(|name| data.join(name))
}

/// What belongs to the id and not to the library of the current app, such as
/// the recordings of dictations, for the folder that is open.
pub fn own_files(profile: &Path) -> PathBuf {
    files_of(profile, REPLACES)
}

fn files_of(profile: &Path, replaces: bool) -> PathBuf {
    if replaces && profile.ends_with(CURRENT_FOLDER) {
        profile.with_file_name(CURRENT_APP)
    } else {
        profile.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_belongs_to_the_id_is_beside_the_library_only_in_its_place() {
        let library = Path::new("/data/librelog");
        assert_eq!(
            files_of(library, true),
            Path::new("/data/com.arturgrr.librelog")
        );
        assert_eq!(files_of(library, false), library);
        let copy = Path::new("/tmp/copy");
        assert_eq!(files_of(copy, true), copy);
    }
}
