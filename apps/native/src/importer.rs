//! Makes notes of recordings that were made elsewhere, one at a time.

use std::{path::PathBuf, time::Duration};

use anlg_agent_access::{
    ImportRecordingInput, ImportRecordingLinkInput, RECORDING_EXTENSIONS, WatchedFolderState,
    import_recording, import_recording_link, scan_watched_folder,
};
use gpui::{
    App, AppContext as _, AsyncApp, Context, Entity, EventEmitter, Global, SharedString, Task,
};

use crate::{
    i18n::{fill, tr},
    store::{self, Import, Store},
    summarizer::summarizer,
    transcriber::{AudioFile, Hearing, transcriber},
};

const TICK: Duration = Duration::from_secs(5);
/// The watched folder is looked at every so many ticks.
const SCAN_EVERY: usize = 3;
/// How long a summary may take before the next recording begins.
const SUMMARY_WAIT: Duration = Duration::from_secs(30 * 60);
const LOOK_AGAIN: Duration = Duration::from_millis(500);

pub enum ImporterEvent {
    Queued(SharedString),
    Failed(SharedString),
}

pub struct Importer {
    worker: String,
    /// Why the watched folder can't be read.
    folder_trouble: Option<SharedString>,
    working: bool,
    _ticks: Task<()>,
}

impl EventEmitter<ImporterEvent> for Importer {}

struct Importing(Entity<Importer>);

impl Global for Importing {}

pub fn importer(cx: &App) -> Entity<Importer> {
    cx.global::<Importing>().0.clone()
}

pub fn install(cx: &mut App) {
    let importer = cx.new(|cx| Importer {
        worker: uuid::Uuid::new_v4().to_string(),
        folder_trouble: None,
        working: false,
        _ticks: cx.spawn(async move |this, cx| {
            let mut seen = WatchedFolderState::default();
            for tick in 0_usize.. {
                let Ok(beat) = this.update(cx, |this: &mut Importer, cx| this.beat(cx)) else {
                    return;
                };
                beat.await;
                if tick % SCAN_EVERY == 0 {
                    let work = cx.update(|cx| {
                        let mut seen = std::mem::take(&mut seen);
                        cx.global::<Store>().spawn(move |db| async move {
                            let scanned = match store::watched_folder(&db).await {
                                Ok(Some(folder)) => {
                                    scan_watched_folder(db.pool(), &folder, &mut seen)
                                        .await
                                        .map_err(|error| error.to_string())
                                        .map(|_| ())
                                }
                                Ok(None) => Ok(()),
                                Err(error) => Err(error.to_string()),
                            };
                            (seen, scanned)
                        })
                    });
                    let Ok((kept, scanned)) = work.await else {
                        return;
                    };
                    seen = kept;
                    let _ = this.update(cx, |this, cx| {
                        let trouble = scanned.err().map(SharedString::from);
                        if this.folder_trouble != trouble {
                            this.folder_trouble = trouble;
                            cx.notify();
                        }
                    });
                }
                if this.update(cx, Importer::go_on).is_err() {
                    return;
                }
                cx.background_executor().timer(TICK).await;
            }
        }),
    });
    cx.set_global(Importing(importer));
}

/// Whether a file has sound that can become a transcript.
pub fn is_recording(path: &std::path::Path) -> bool {
    let extension = path.extension().and_then(|extension| extension.to_str());
    extension
        .is_some_and(|extension| RECORDING_EXTENSIONS.contains(&extension.to_lowercase().as_str()))
}

impl Importer {
    pub fn folder_trouble(&self) -> Option<&SharedString> {
        self.folder_trouble.as_ref()
    }

    /// The queue only takes recordings while an app says that it is there.
    fn beat(&self, cx: &mut Context<Self>) -> Task<()> {
        let store = cx.global::<Store>();
        let vault = store.profile().to_string_lossy().into_owned();
        let worker = self.worker.clone();
        let kept = store.spawn(move |db| async move {
            if let Err(error) = store::keep_importing(&db, &worker, &vault).await {
                tracing::error!(%error, "could not look after the imports");
            }
        });
        cx.spawn(async move |_, _| {
            let _ = kept.await;
        })
    }

    /// Queues each file as a note of its own.
    pub fn import(&mut self, files: Vec<PathBuf>, folder: Option<String>, cx: &mut Context<Self>) {
        let ready = self.beat(cx);
        cx.spawn(async move |this, cx| {
            ready.await;
            let work = cx.update(|cx| {
                cx.global::<Store>().spawn(move |db| async move {
                    let mut failed = Vec::new();
                    let total = files.len();
                    for file in files {
                        let input = ImportRecordingInput {
                            file_path: file.to_string_lossy().into_owned(),
                            title: None,
                            folder_path: folder.clone(),
                            request_key: None,
                        };
                        if let Err(error) = import_recording(db.pool(), input).await {
                            let name = file.file_name().unwrap_or_default();
                            failed.push((name.to_string_lossy().into_owned(), error.to_string()));
                        }
                    }
                    (total - failed.len(), failed)
                })
            });
            let Ok((queued, failed)) = work.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if queued > 0 {
                    cx.emit(ImporterEvent::Queued(if queued == 1 {
                        tr("1 recording queued. It becomes a note once it's transcribed.")
                    } else {
                        fill(
                            tr("{queued} recordings queued. Each becomes a note once it's transcribed."),
                            "queued",
                            &queued.to_string(),
                        )
                    }));
                }
                for (name, error) in failed {
                    let text = fill(tr("Could not import {name}: {0}"), "0", &error);
                    cx.emit(ImporterEvent::Failed(fill(text, "name", &name)));
                }
                this.go_on(cx);
            });
        })
        .detach();
    }

    /// Downloads what a link has and queues it.
    pub fn import_link(
        &mut self,
        url: String,
        folder: Option<String>,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), String>> {
        let ready = self.beat(cx);
        cx.spawn(async move |this, cx| {
            ready.await;
            let work = cx.update(|cx| {
                cx.global::<Store>().spawn(move |db| async move {
                    let input = ImportRecordingLinkInput {
                        url,
                        folder_path: folder,
                    };
                    import_recording_link(db.pool(), input).await
                })
            });
            match work.await {
                Ok(Ok(_)) => {}
                Ok(Err(error)) => return Err(error.to_string()),
                Err(error) => return Err(error.to_string()),
            }
            let _ = this.update(cx, |this, cx| {
                cx.emit(ImporterEvent::Queued(tr(
                    "Recording downloaded and queued. It becomes a note once it's transcribed.",
                )));
                this.go_on(cx);
            });
            Ok(())
        })
    }

    /// Takes the next recording, unless one is being worked on.
    fn go_on(&mut self, cx: &mut Context<Self>) {
        if self.working {
            return;
        }
        self.working = true;
        let worker = self.worker.clone();
        cx.spawn(async move |this, cx| {
            loop {
                let worker = worker.clone();
                let next = cx.update(|cx| {
                    cx.global::<Store>()
                        .spawn(move |db| async move { store::next_import(&db, &worker).await })
                });
                match next.await {
                    Ok(Ok(Some(import))) => work_on(import, cx).await,
                    Ok(Ok(None)) => break,
                    failed => {
                        tracing::error!(?failed, "could not take an import");
                        break;
                    }
                }
            }
            let _ = this.update(cx, |this, _| this.working = false);
        })
        .detach();
    }
}

async fn tell(import: &Import, status: &str, summary: &str, error: Option<&str>, cx: &AsyncApp) {
    let (id, status, summary) = (import.id.clone(), status.to_owned(), summary.to_owned());
    let error = error.map(str::to_owned);
    let told = cx.update(|cx| {
        cx.global::<Store>().spawn(move |db| async move {
            store::set_import(&db, &id, &status, &summary, error.as_deref()).await
        })
    });
    if let Ok(Err(error)) = told.await {
        tracing::error!(%error, "could not say how an import goes");
    }
}

async fn work_on(import: Import, cx: &AsyncApp) {
    let hearing = Hearing {
        file: Some(AudioFile {
            path: import.file.clone().into(),
            dates_note: false,
        }),
        ..Hearing::default()
    };
    let ended = cx.update(|cx| {
        transcriber(cx).update(cx, |transcriber, cx| {
            transcriber.hear(import.note.clone(), hearing, cx);
            transcriber.ended(&import.note)
        })
    });
    tell(&import, "transcribing", "pending", None, cx).await;
    if !ended.await.unwrap_or(false) {
        let why = "transcribing failed or was interrupted. Check the desktop app; completed meeting data was preserved.";
        tell(&import, "failed", "pending", Some(why), cx).await;
        return;
    }
    let state = async |cx: &AsyncApp| {
        let note = import.note.clone();
        let state = cx.update(|cx| {
            cx.global::<Store>().spawn(move |db| async move {
                anyhow::Ok((
                    store::auto_summary(&db).await?,
                    store::has_summary(&db, &note).await?,
                ))
            })
        });
        state.await.ok().and_then(Result::ok).unwrap_or_default()
    };
    if !state(cx).await.0 {
        tell(&import, "done", "skipped_auto_summary_off", None, cx).await;
        return;
    }
    tell(&import, "summarizing", "pending", None, cx).await;
    // It begins by itself a moment after the transcript.
    let mut waited = Duration::ZERO;
    let mut quiet = 0;
    while waited < SUMMARY_WAIT && quiet < 4 {
        cx.background_executor().timer(LOOK_AGAIN).await;
        waited += LOOK_AGAIN;
        let writing = cx.update(|cx| summarizer(cx).read(cx).writing(&import.note).is_some());
        quiet = if writing { 0 } else { quiet + 1 };
    }
    if state(cx).await.1 {
        tell(&import, "done", "done", None, cx).await;
    } else {
        tell(&import, "done", "skipped", None, cx).await;
    }
}
