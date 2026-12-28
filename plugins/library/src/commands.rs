use std::path::PathBuf;
use std::sync::Arc;

use anlg_backup::{Control, Counts, Failure, LeftOut, Manifest, Plan, Progress};
use tauri::ipc::Channel;

use crate::{Error, Library};

/// What goes into a backup, or comes out of one.
#[derive(Clone, Copy, Debug, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct BackupOptions {
    /// Recordings of meetings and dictations.
    pub recordings: bool,
    /// Screenshots, screen recordings and screen annotations.
    pub captures: bool,
}

#[derive(Clone, Debug, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct BackupSummary {
    pub created_at: String,
    pub app_version: String,
    pub platform: String,
    pub counts: Counts,
    pub left_out: Vec<LeftOut>,
    /// The size of the file.
    pub bytes: u64,
}

impl BackupSummary {
    fn new(manifest: Manifest, bytes: u64) -> Self {
        Self {
            created_at: manifest.created_at,
            app_version: manifest.app_version,
            platform: manifest.platform,
            counts: manifest.counts,
            left_out: manifest.left_out,
            bytes,
        }
    }
}

#[derive(Clone, Debug, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct BackupPreview {
    pub backup: BackupSummary,
    pub plan: Plan,
}

#[derive(Clone, Debug, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RestoreReport {
    pub added: Counts,
    /// Notes of the backup that were deleted here and stay deleted.
    pub deleted_here: u32,
    pub failures: Vec<Failure>,
    /// Stopped before the end; restoring again adds the rest.
    pub stopped: bool,
}

fn control(events: Channel<Progress>) -> Control {
    // A window that is gone doesn't end the work.
    Control::new(move |progress| {
        let _ = events.send(progress);
    })
}

/// `None` when it was stopped.
#[tauri::command]
#[specta::specta]
pub(crate) async fn create_backup(
    library: tauri::State<'_, Arc<Library>>,
    path: PathBuf,
    options: BackupOptions,
    events: Channel<Progress>,
) -> Result<Option<BackupSummary>, String> {
    let control = control(events);
    let _running = library.start({
        let control = control.clone();
        move || control.cancel()
    })?;
    let created = anlg_backup::create(
        &library.options.database,
        &library.roots(),
        &path,
        anlg_backup::CreateOptions {
            app_version: option_env!("APP_VERSION")
                .unwrap_or(env!("CARGO_PKG_VERSION"))
                .to_string(),
            recordings: options.recordings,
            captures: options.captures,
            dictations: true,
            sensitive: true,
        },
        control,
    )
    .await;
    match created {
        Ok(created) => Ok(Some(BackupSummary::new(created.manifest, created.bytes))),
        Err(anlg_backup::Error::Cancelled) => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

fn restore_options(options: BackupOptions) -> anlg_backup::RestoreOptions {
    anlg_backup::RestoreOptions {
        recordings: options.recordings,
        captures: options.captures,
        ..Default::default()
    }
}

/// What the file holds and what restoring would add. `None` when it was
/// stopped.
#[tauri::command]
#[specta::specta]
pub(crate) async fn preview_backup(
    library: tauri::State<'_, Arc<Library>>,
    path: PathBuf,
    options: BackupOptions,
    events: Channel<Progress>,
) -> Result<Option<BackupPreview>, String> {
    let control = control(events);
    let _running = library.start({
        let control = control.clone();
        move || control.cancel()
    })?;
    let manifest = anlg_backup::inspect(&path).map_err(Error::from)?;
    let bytes = std::fs::metadata(&path).map_or(0, |file| file.len());
    let plan = anlg_backup::plan(
        library.db.pool(),
        &library.roots(),
        &path,
        restore_options(options),
        control,
    )
    .await;
    match plan {
        Ok(plan) => Ok(Some(BackupPreview {
            backup: BackupSummary::new(manifest, bytes),
            plan,
        })),
        Err(anlg_backup::Error::Cancelled) => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

/// Adds what is missing, and changes or deletes nothing.
#[tauri::command]
#[specta::specta]
pub(crate) async fn restore_backup(
    library: tauri::State<'_, Arc<Library>>,
    path: PathBuf,
    options: BackupOptions,
    events: Channel<Progress>,
) -> Result<RestoreReport, String> {
    let control = control(events);
    let _running = library.start({
        let control = control.clone();
        move || control.cancel()
    })?;
    let restored = anlg_backup::restore(
        library.db.pool(),
        &library.roots(),
        &path,
        restore_options(options),
        control,
    )
    .await
    .map_err(Error::from)?;
    // A backup from before tags became folders brings tags.
    anlg_db_app::file_tags_into_folders(library.db.pool())
        .await
        .map_err(|error| error.to_string())?;
    for failure in &restored.failures {
        tracing::warn!(reason = %failure.reason, "not restored from the backup");
    }
    Ok(RestoreReport {
        added: restored.added,
        deleted_here: restored.deleted_here,
        failures: restored.failures,
        stopped: restored.cancelled,
    })
}

/// Stops the backup, restore or import that is running.
#[tauri::command]
#[specta::specta]
pub(crate) fn stop(library: tauri::State<'_, Arc<Library>>) {
    library.stop();
}
