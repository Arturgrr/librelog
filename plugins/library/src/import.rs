//! Notes from other apps and from files: read, shown, and imported once
//! chosen.

use std::path::PathBuf;
use std::sync::{Arc, PoisonError};

use anlg_agent_access::{EarlierImport, ImportedMeeting, MeetingImport};
use anlg_backup::Failure;
use anlg_meeting_import::{
    Client, Error as ImportError, ImportedDictation, ImportedVocabulary, Listed, LocalApp, Service,
    Stop, TextReplacement,
};
use tauri::ipc::Channel;

use crate::{Error, Library};

/// The meetings the preview shows, in its order.
pub(crate) enum Preview {
    Files(Vec<ImportedMeeting>),
    Service(Service, Vec<Listed>),
}

#[derive(Clone, Copy, Debug, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ImportProgress {
    pub done: u32,
    /// Zero while it is not known.
    pub total: u32,
}

#[derive(Clone, Debug, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ImportItem {
    pub index: u32,
    /// `granola`, `fireflies`, `otter`, `notion`, `macwhisper`, `apple-notes`
    /// or `file`.
    pub source: String,
    pub title: String,
    /// Unix milliseconds.
    pub started_at: Option<i64>,
    pub folder: String,
    /// `None` until a service's meeting is read whole.
    pub transcript: Option<bool>,
    pub earlier: Option<EarlierImport>,
}

#[derive(Clone, Debug, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ImportPreview {
    pub items: Vec<ImportItem>,
    /// Files that could not be read.
    pub failures: Vec<Failure>,
    /// Files of other kinds, in the folders and ZIP files.
    pub skipped: u32,
}

#[derive(Clone, Debug, Default, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ImportReport {
    pub added: u32,
    pub already_here: u32,
    pub in_trash: u32,
    pub failures: Vec<Failure>,
    /// Stopped before the end; importing again adds the rest.
    pub stopped: bool,
}

fn count(number: usize) -> u32 {
    u32::try_from(number).unwrap_or(u32::MAX)
}

fn tell(events: &Channel<ImportProgress>, done: usize, total: usize) {
    // A window that is gone doesn't end the work.
    let _ = events.send(ImportProgress {
        done: count(done),
        total: count(total),
    });
}

impl Library {
    async fn show(
        &self,
        preview: Preview,
        failures: Vec<(String, String)>,
        skipped: u32,
    ) -> crate::Result<ImportPreview> {
        let keys: Vec<String> = match &preview {
            Preview::Files(meetings) => meetings.iter().map(ImportedMeeting::key).collect(),
            Preview::Service(_, listed) => listed.iter().map(Listed::key).collect(),
        };
        let former = |index: usize| match &preview {
            Preview::Files(meetings) => meetings[index].former_key.as_ref(),
            Preview::Service(..) => None,
        };
        let wanted: Vec<String> = keys
            .iter()
            .chain((0..keys.len()).filter_map(former))
            .cloned()
            .collect();
        let earlier = anlg_agent_access::earlier_imports(self.db.pool(), &wanted).await?;
        let items = keys
            .iter()
            .enumerate()
            .map(|(index, key)| {
                let earlier = earlier
                    .get(key)
                    .or_else(|| earlier.get(former(index)?))
                    .copied();
                match &preview {
                    Preview::Files(meetings) => ImportItem {
                        index: count(index),
                        source: meetings[index].source.clone(),
                        title: meetings[index].title.clone(),
                        started_at: meetings[index].started_at,
                        folder: meetings[index].folders.first().cloned().unwrap_or_default(),
                        transcript: Some(!meetings[index].turns.is_empty()),
                        earlier,
                    },
                    Preview::Service(_, listed) => ImportItem {
                        index: count(index),
                        source: listed[index].source.into(),
                        title: listed[index].title.clone(),
                        started_at: listed[index].started_at,
                        folder: String::new(),
                        transcript: None,
                        earlier,
                    },
                }
            })
            .collect();
        *self.preview.lock().unwrap_or_else(PoisonError::into_inner) = Some(preview);
        Ok(ImportPreview {
            items,
            failures: failures
                .into_iter()
                .map(|(what, reason)| Failure { what, reason })
                .collect(),
            skipped,
        })
    }
}

/// Reads files, folders and ZIP files. `None` when it was stopped.
#[tauri::command]
#[specta::specta]
pub(crate) async fn preview_import_files(
    library: tauri::State<'_, Arc<Library>>,
    paths: Vec<PathBuf>,
    events: Channel<ImportProgress>,
) -> Result<Option<ImportPreview>, String> {
    let stop = Stop::default();
    let _running = library.start({
        let stop = stop.clone();
        move || stop.stop()
    })?;
    let read = tauri::async_runtime::spawn_blocking(move || {
        anlg_meeting_import::read_files(&paths, &stop, |done, total| tell(&events, done, total))
    })
    .await
    .map_err(|error| error.to_string())?;
    match read {
        Ok(read) => Ok(Some(
            library
                .show(Preview::Files(read.meetings), read.failures, read.skipped)
                .await?,
        )),
        Err(ImportError::Cancelled) => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

/// Lists the meetings an API key can read. `None` when it was stopped.
#[tauri::command]
#[specta::specta]
pub(crate) async fn preview_import_service(
    library: tauri::State<'_, Arc<Library>>,
    service: Service,
    api_key: String,
    events: Channel<ImportProgress>,
) -> Result<Option<ImportPreview>, String> {
    let stop = Stop::default();
    let _running = library.start({
        let stop = stop.clone();
        move || stop.stop()
    })?;
    let client = Client::new(service, &api_key, stop).map_err(Error::from)?;
    match client.list(|found| tell(&events, found, 0)).await {
        Ok(listed) => Ok(Some(
            library
                .show(Preview::Service(service, listed), Vec::new(), 0)
                .await?,
        )),
        Err(ImportError::Cancelled) => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

/// Lists the notes of Apple's Notes app, once macOS allows reading them.
/// `None` when it was stopped.
#[tauri::command]
#[specta::specta]
pub(crate) async fn preview_apple_notes(
    library: tauri::State<'_, Arc<Library>>,
) -> Result<Option<ImportPreview>, String> {
    let stop = Stop::default();
    let _running = library.start({
        let stop = stop.clone();
        move || stop.stop()
    })?;
    match anlg_meeting_import::read_apple_notes(&stop).await {
        Ok(read) => Ok(Some(
            library
                .show(Preview::Files(read.notes), read.failures, 0)
                .await?,
        )),
        Err(ImportError::Cancelled) => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

/// The dictations another app keeps on this computer.
#[tauri::command]
#[specta::specta]
pub(crate) async fn read_app_dictations(
    library: tauri::State<'_, Arc<Library>>,
    app: LocalApp,
) -> Result<Vec<ImportedDictation>, String> {
    let stop = Stop::default();
    let _running = library.start({
        let stop = stop.clone();
        move || stop.stop()
    })?;
    Ok(anlg_meeting_import::read_dictations(app, &stop)
        .await
        .map_err(Error::from)?)
}

/// The words and replacements another app keeps on this computer.
#[tauri::command]
#[specta::specta]
pub(crate) async fn read_app_vocabulary(app: LocalApp) -> Result<ImportedVocabulary, String> {
    Ok(anlg_meeting_import::read_vocabulary(app)
        .await
        .map_err(Error::from)?)
}

/// The text replacements of macOS' keyboard settings.
#[tauri::command]
#[specta::specta]
pub(crate) async fn read_text_replacements() -> Result<Vec<TextReplacement>, String> {
    Ok(anlg_meeting_import::read_text_replacements()
        .await
        .map_err(Error::from)?)
}

/// Imports the chosen meetings of the preview, each whole or not at all.
/// `folder` holds them all, with their own folders inside it.
#[tauri::command]
#[specta::specta]
pub(crate) async fn import_previewed(
    library: tauri::State<'_, Arc<Library>>,
    indexes: Vec<u32>,
    folder: Option<String>,
    api_key: Option<String>,
    events: Channel<ImportProgress>,
) -> Result<ImportReport, String> {
    let stop = Stop::default();
    let _running = library.start({
        let stop = stop.clone();
        move || stop.stop()
    })?;
    let preview = library
        .preview
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
        .ok_or(Error::NoPreview)?;
    let client = match &preview {
        Preview::Files(_) => None,
        Preview::Service(service, _) => Some(
            Client::new(
                *service,
                api_key.as_deref().unwrap_or_default(),
                stop.clone(),
            )
            .map_err(Error::from)?,
        ),
    };
    let folder = folder.unwrap_or_default();
    let mut report = ImportReport::default();
    for (done, index) in indexes.iter().enumerate() {
        tell(&events, done, indexes.len());
        if stop.check().is_err() {
            report.stopped = true;
            break;
        }
        let index = *index as usize;
        let (title, read) = match &preview {
            Preview::Files(meetings) => match meetings.get(index) {
                Some(meeting) => (meeting.title.clone(), Ok(meeting.clone())),
                None => continue,
            },
            Preview::Service(_, listed) => match (listed.get(index), &client) {
                (Some(listed), Some(client)) => {
                    (listed.title.clone(), client.read(&listed.id).await)
                }
                _ => continue,
            },
        };
        let mut meeting = match read {
            Ok(meeting) => meeting,
            Err(ImportError::Cancelled) => {
                report.stopped = true;
                break;
            }
            Err(error) => {
                // The next ones would fail the same way.
                let ends = matches!(
                    error,
                    ImportError::Key(_) | ImportError::Limit(_) | ImportError::Network { .. }
                );
                report.failures.push(Failure {
                    what: title,
                    reason: error.to_string(),
                });
                if ends {
                    report.stopped = true;
                    break;
                }
                continue;
            }
        };
        if !folder.is_empty() {
            for own in &mut meeting.folders {
                *own = format!("{folder}/{own}");
            }
            if meeting.folders.is_empty() {
                meeting.folders.push(folder.clone());
            }
        }
        match anlg_agent_access::import_meeting(library.db.pool(), &meeting).await {
            Ok(MeetingImport::Added(_)) => report.added += 1,
            Ok(MeetingImport::Earlier(EarlierImport::Here)) => report.already_here += 1,
            Ok(MeetingImport::Earlier(EarlierImport::InTrash)) => report.in_trash += 1,
            Err(error) => report.failures.push(Failure {
                what: title,
                reason: error.to_string(),
            }),
        }
    }
    tell(&events, indexes.len(), indexes.len());
    Ok(report)
}
