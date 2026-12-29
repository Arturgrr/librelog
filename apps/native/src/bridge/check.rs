//! Whether a folder of the current app can be opened by this one, asked before
//! anything is written in it.

use std::{
    fs::File,
    io,
    path::{Path, PathBuf},
};

use anyhow::Context as _;
use gpui::SharedString;
use serde_json::Value;

use super::{DATABASE, Fit, SETTINGS, copy_database, fit, look, prepare};
use crate::{
    flags,
    i18n::{fill, size_text, tr},
    identity::{CURRENT_APP, NIGHTLY, VERSION},
    instance,
    providers::{Kind, provider},
    store::{Keys, Settings},
    view_state,
};

/// What is kept of the folder as the current app left it.
pub const COPY: &str = "before-native";
const HALF_MADE: &str = "before-native.partial";
const MADE_BY: &str = "version.txt";
/// What the copy needs besides the database.
const SPARE: u64 = 50_000_000;

/// Says that the folder is in use to the other channels of the current app,
/// until it is dropped.
#[derive(Debug, Default)]
pub struct Guard {
    _locks: Vec<File>,
}

/// Why the folder can't be opened. Nothing was changed.
#[derive(Clone, Debug, PartialEq)]
pub enum Problem {
    /// Another copy of the app has it open.
    InUse(&'static str),
    NewerDatabase,
    Database(String),
    /// A file that can't be read, and why.
    File(&'static str, String),
    NewerWindow,
    Keychain(String),
    /// Notes with a recording that a crash cut and that waits to be finished.
    Recordings(usize),
    NoSpace {
        needed: u64,
        free: u64,
    },
    /// The copy could not be made.
    Copy(String),
}

impl Problem {
    pub fn text(&self) -> SharedString {
        match self {
            Self::InUse(app) => fill(
                tr("{app} is open and uses the same notes. Quit it completely and try again."),
                "app",
                app,
            ),
            Self::NewerDatabase => tr(
                "Your notes were last opened by a newer version of Librelog, which this one can't follow. Install the newer version.",
            ),
            Self::Database(why) => fill(
                tr("The database of your notes can't be opened: {why}"),
                "why",
                why,
            ),
            Self::File(name, why) => {
                let text = fill(tr("The file {file} can't be read: {why}"), "file", name);
                fill(text, "why", why)
            }
            Self::NewerWindow => tr(
                "How the window was left is from a newer version of Librelog. Install the newer version.",
            ),
            Self::Keychain(why) => fill(
                tr("The keys of your providers can't be read: {why}"),
                "why",
                why,
            ),
            Self::Recordings(count) => fill(
                tr(
                    "Recordings that were cut short and wait to be recovered: {count}. Open the previous version, which finishes them, and come back.",
                ),
                "count",
                &count.to_string(),
            ),
            Self::NoSpace { needed, free } => {
                let text = tr(
                    "There isn't room for a copy of your notes: it needs {needed} and there are {free} free.",
                );
                fill(
                    fill(text, "needed", &size_text(*needed)),
                    "free",
                    &size_text(*free),
                )
            }
            Self::Copy(why) => fill(
                tr("A copy of your notes could not be saved first: {why}"),
                "why",
                why,
            ),
        }
    }
}

/// Checks the folder and, the first time, keeps a copy of its database and of
/// the files of its settings. Only then may something be written in it.
pub async fn enter(folder: &Path, keys: &Keys) -> Result<Guard, Vec<Problem>> {
    if !folder.join(DATABASE).exists() {
        // Nothing of the current app is there.
        return Ok(Guard::default());
    }
    let guard = take(folder).map_err(|problem| vec![problem])?;
    let first = !folder.join(COPY).exists();
    let mut problems = read_files(folder);
    problems.extend(read_database(folder).await.err());
    if first {
        let waiting = waiting_recordings(&folder.join("sessions"));
        if waiting > 0 {
            problems.push(Problem::Recordings(waiting));
        }
    }
    if problems.is_empty()
        && first
        && let Err(problem) = keep_a_copy(folder, keys).await
    {
        let _ = std::fs::remove_dir_all(folder.join(HALF_MADE));
        problems.push(problem);
    }
    if problems.is_empty() {
        Ok(guard)
    } else {
        Err(problems)
    }
}

fn running(app: &str) -> String {
    format!("{app}.running.lock")
}

/// The locks that each channel of the current app holds while it is open.
fn take(folder: &Path) -> Result<Guard, Problem> {
    let mut locks = Vec::new();
    for (app, name) in [(CURRENT_APP, "Librelog"), (NIGHTLY, "Librelog Nightly")] {
        match instance::lock(&folder.join(running(app))) {
            // Stable's says to both that this one is open.
            Ok(Some(lock)) if app == CURRENT_APP => locks.push(lock),
            Ok(Some(_)) => {}
            Ok(None) => return Err(Problem::InUse(name)),
            Err(error) => return Err(Problem::Database(error.to_string())),
        }
    }
    Ok(Guard { _locks: locks })
}

fn json(folder: &Path, name: &'static str) -> Result<Option<Value>, Problem> {
    let broken = |why: String| Problem::File(name, why);
    match std::fs::read(folder.join(name)) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|error| broken(error.to_string())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(broken(error.to_string())),
    }
}

fn read_files(folder: &Path) -> Vec<Problem> {
    let mut problems = Vec::new();
    problems.extend(json(folder, SETTINGS).err());
    match json(folder, flags::FILE) {
        Ok(_) => problems.extend(
            flags::check(folder)
                .err()
                .map(|error| Problem::File(flags::FILE, error.to_string())),
        ),
        Err(problem) => problems.push(problem),
    }
    match view_state::read(folder) {
        Ok(_) => {}
        Err(view_state::Error::Newer(_)) => problems.push(Problem::NewerWindow),
        Err(error) => problems.push(Problem::File(view_state::FILE, error.to_string())),
    }
    problems
}

async fn read_database(folder: &Path) -> Result<(), Problem> {
    let broken = |error: sqlx::Error| Problem::Database(error.to_string());
    let mut database = look(&folder.join(DATABASE)).await.map_err(broken)?;
    match fit(&mut database).await.map_err(broken)? {
        Fit::Fits => Ok(()),
        Fit::Newer => Err(Problem::NewerDatabase),
        Fit::Broken(version) => Err(Problem::Database(format!(
            "the update {version} was cut short"
        ))),
    }
}

/// How many notes have pieces of a recording that was not finished.
fn waiting_recordings(folder: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return 0;
    };
    entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| {
            let folder = entry.path();
            let pieces = anlg_listener_core::actors::list_recovery_chunks(&folder);
            // What can't be read may be a recording too.
            usize::from(pieces.map_or(true, |pieces| !pieces.is_empty()))
                + waiting_recordings(&folder)
        })
        .sum()
}

async fn keep_a_copy(folder: &Path, keys: &Keys) -> Result<(), Problem> {
    let failed = |error: anyhow::Error| Problem::Copy(format!("{error:#}"));
    let size = |name: &str| std::fs::metadata(folder.join(name)).map_or(0, |file| file.len());
    // One is kept and one is tried out.
    let needed = 2 * (size(DATABASE) + size("app.db-wal")) + SPARE;
    if let Some(free) = anlg_backup::available_space(folder)
        && free < needed
    {
        return Err(Problem::NoSpace { needed, free });
    }
    let half = folder.join(HALF_MADE);
    let copy = |name: &str| -> io::Result<()> {
        match std::fs::copy(folder.join(name), half.join(name)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    };
    let made: anyhow::Result<PathBuf> = async {
        if half.exists() {
            std::fs::remove_dir_all(&half)?;
        }
        std::fs::create_dir(&half)?;
        let kept = half.join(DATABASE);
        copy_database(&folder.join(DATABASE), &kept).await?;
        for name in [SETTINGS, flags::FILE, view_state::FILE] {
            copy(name).with_context(|| name.to_owned())?;
        }
        std::fs::write(half.join(MADE_BY), VERSION)?;
        File::open(&kept)?.sync_all()?;
        let tried = half.join("try.db");
        std::fs::copy(&kept, &tried)?;
        Ok(tried)
    }
    .await;
    let tried = made.map_err(failed)?;
    try_out(&tried, keys).await?;
    for end in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(half.join(format!("try.db{end}")));
    }
    std::fs::rename(&half, folder.join(COPY)).map_err(|error| failed(error.into()))
}

/// Updates the copy as opening the folder will, and reads the settings and the
/// keys of the providers in use from it.
async fn try_out(copy: &Path, keys: &Keys) -> Result<(), Problem> {
    let broken = |error: anyhow::Error| Problem::Database(format!("{error:#}"));
    let db = prepare(copy).await.map_err(broken)?;
    let settings = Settings::load(&db).await.map_err(broken)?;
    db.pool().close().await;
    for (kind, setting) in [
        (Kind::Speech, "current_stt_provider"),
        (Kind::Text, "current_llm_provider"),
    ] {
        let id = settings.text(setting);
        if provider(kind, &id).is_none_or(|it| !it.needs_key(kind)) {
            continue;
        }
        let (keys, name) = (keys.clone(), format!("{}:{id}", kind.code()));
        let read = tokio::task::spawn_blocking(move || keys(&name)).await;
        match read {
            Ok(Ok(Some(_))) => {}
            // No setting says that a key was ever saved, and choosing a
            // provider without one is not a fault of the keychain.
            Ok(Ok(None)) => tracing::info!(id, "the provider in use has no key"),
            Ok(Err(error)) => return Err(Problem::Keychain(error.to_string())),
            Err(error) => return Err(Problem::Keychain(error.to_string())),
        }
    }
    Ok(())
}
