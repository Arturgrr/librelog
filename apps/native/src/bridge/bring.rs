//! A copy of the library of the current app, added to the one of the preview.
//! The original is only read.

use std::path::{Path, PathBuf};

use anlg_backup::{Control, CreateOptions, RestoreOptions, Restored, Roots};
use gpui::{Global, SharedString};
use sqlx::Connection as _;

use super::{DATABASE, Fit, copy_database, fit, look, prepare};
use crate::{
    backup, flags,
    i18n::{fill, tr},
    identity::{CURRENT_APP, CURRENT_FOLDER, NIGHTLY, VERSION},
    store::Store,
    view_state,
};

/// Where the current app has the library of the person.
#[derive(Clone, Debug, PartialEq)]
pub struct Current {
    /// With the database, the captures and the annotations.
    base: PathBuf,
    /// With the settings of the channel that was opened last.
    own: PathBuf,
    roots: PathBuf,
    nightly: PathBuf,
}

/// The library that can be brought, when there is one on this computer.
#[derive(Clone, Default)]
pub struct CurrentLibrary(pub Option<Current>);

impl Global for CurrentLibrary {}

impl Current {
    pub fn find(data: &Path) -> Option<Self> {
        let base = data.join(CURRENT_FOLDER);
        let nightly = data.join(NIGHTLY);
        if !base.join(DATABASE).is_file() {
            return None;
        }
        let opened = |folder: &Path| {
            let file = std::fs::metadata(folder.join(flags::FILE));
            file.and_then(|file| file.modified()).ok()
        };
        let own = if opened(&nightly) > opened(&base) {
            nightly.clone()
        } else {
            base.clone()
        };
        Some(Self {
            roots: data.join(CURRENT_APP),
            own,
            base,
            nightly,
        })
    }

    pub fn folder(&self) -> &Path {
        &self.base
    }

    fn roots(&self) -> Roots {
        let dictations =
            [&self.roots, &self.nightly, &self.base].map(|folder| folder.join("dictation-history"));
        let kept = dictations.iter().find(|folder| folder.is_dir());
        Roots {
            vaults: vec![self.base.clone(), self.nightly.clone()],
            dictations: kept.unwrap_or(&dictations[0]).clone(),
            ..Roots::beside(&self.base)
        }
    }

    /// What copying it takes at most, while it is packed and unpacked.
    fn needs(&self) -> u64 {
        let database = ["", "-wal"]
            .map(|end| size_of(&self.base.join(format!("{DATABASE}{end}"))))
            .iter()
            .sum::<u64>();
        let roots = self.roots();
        let files = roots
            .vaults
            .iter()
            .map(|vault| vault.join("sessions"))
            .chain([roots.captures, roots.annotations, roots.dictations])
            .map(|folder| size_of(&folder))
            .sum::<u64>();
        4 * database + 2 * files
    }
}

/// Of a file, or of what is in a folder. Links are not followed.
fn size_of(path: &Path) -> u64 {
    let Ok(found) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if !found.is_dir() {
        return found.len();
    }
    let entries = std::fs::read_dir(path).into_iter().flatten().flatten();
    entries.map(|entry| size_of(&entry.path())).sum()
}

#[derive(Debug)]
pub enum NoCopy {
    /// A newer version of the current app uses it.
    Newer,
    /// Its database can't be read.
    Database(String),
    Backup(anlg_backup::Error),
}

impl From<anlg_backup::Error> for NoCopy {
    fn from(error: anlg_backup::Error) -> Self {
        Self::Backup(error)
    }
}

impl NoCopy {
    pub fn text(&self) -> SharedString {
        match self {
            Self::Newer => tr(
                "Your notes were last opened by a newer version of Librelog, which this one can't follow. Install the newer version.",
            ),
            Self::Database(why) => fill(
                tr("The database of your notes can't be opened: {why}"),
                "why",
                why,
            ),
            Self::Backup(anlg_backup::Error::Cancelled) => {
                tr("Stopped. What was already copied stays, and copying again brings the rest.")
            }
            Self::Backup(error) => backup::problem(error),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Brought {
    pub restored: Restored,
    pub left_out: Vec<anlg_backup::LeftOut>,
}

/// Adds what the preview doesn't have, and changes nothing that is there.
pub async fn bring(current: &Current, store: &Store, control: &Control) -> Result<Brought, NoCopy> {
    let unreadable = |error: String| NoCopy::Database(error);
    let database = current.base.join(DATABASE);
    let mut opened = look(&database)
        .await
        .map_err(|error| unreadable(error.to_string()))?;
    let fits = fit(&mut opened).await;
    let _ = opened.close().await;
    match fits.map_err(|error| unreadable(error.to_string()))? {
        Fit::Fits => {}
        Fit::Newer => return Err(NoCopy::Newer),
        Fit::Broken(version) => {
            return Err(unreadable(format!("the update {version} was cut short")));
        }
    }
    let place = store.profile();
    anlg_backup::require_space(place, current.needs())?;
    let work = tempfile::Builder::new()
        .prefix(".bringing-")
        .tempdir_in(place)
        .map_err(|source| anlg_backup::Error::Io {
            path: place.display().to_string(),
            source,
        })?;
    let copy = work.path().join(DATABASE);
    copy_database(&database, &copy)
        .await
        .map_err(|error| unreadable(error.to_string()))?;
    let copied = prepare(&copy)
        .await
        .map_err(|error| unreadable(format!("{error:#}")))?;
    copied.pool().close().await;

    let file = work.path().join("library");
    let options = CreateOptions {
        app_version: VERSION.into(),
        recordings: true,
        captures: true,
        dictations: true,
        sensitive: true,
    };
    let created = anlg_backup::create(
        &copy,
        &current.roots(),
        &file,
        options,
        control.part(50, 500),
    )
    .await?;
    let restored = backup::add(
        store,
        &file,
        RestoreOptions::default(),
        control.part(500, 1000),
    )
    .await?;
    if restored.cancelled {
        return Err(anlg_backup::Error::Cancelled.into());
    }
    // Without these only the pins and the look of the window are missing.
    if let Err(error) = flags::take_from(&current.own, place) {
        tracing::warn!(%error, "the pins of the current app were not copied");
    }
    if let Err(error) = view_state::take_from(&current.own, place) {
        tracing::warn!(%error, "how the window was left was not copied");
    }
    Ok(Brought {
        restored,
        left_out: created.manifest.left_out,
    })
}
