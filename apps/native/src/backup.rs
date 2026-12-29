//! Saves the whole library to one file and brings back from one what is
//! missing. One at a time, and it goes on when its page closes.

use std::path::{Path, PathBuf};

use anlg_backup::{
    Control, CreateOptions, Error, LeftOut, Manifest, Phase, Plan, Progress, RestoreOptions,
    Restored,
};
use anyhow::Context as _;
use futures::{
    StreamExt as _,
    channel::mpsc,
    future::{self, Either},
};
use gpui::{App, AppContext as _, Context, Entity, Global, SharedString, Task};

use crate::{
    bridge::{self, Brought, Current, NoCopy},
    i18n::{fill, tr},
    store::Store,
};

pub const EXTENSION: &str = "librelog-backup";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Work {
    Saving,
    Reading,
    Restoring,
    /// Copying the library of the current app.
    Bringing,
}

pub struct Running {
    pub work: Work,
    /// From 0 to 1.
    pub done: f32,
    pub finishing: bool,
    pub stopping: bool,
    control: Control,
}

/// How the last backup ended.
#[derive(Clone, Debug)]
pub enum Outcome {
    Saved {
        notes: u32,
        bytes: u64,
        left_out: Vec<LeftOut>,
    },
    Stopped,
    Failed(SharedString),
}

/// What a file holds, and what bringing it back would add.
#[derive(Clone, Debug)]
pub struct Preview {
    pub manifest: Manifest,
    pub bytes: u64,
    pub plan: Plan,
}

#[derive(Default)]
pub struct Backups {
    pub running: Option<Running>,
    pub outcome: Option<Outcome>,
    /// How copying the library of the current app ended.
    pub brought: Option<Result<Brought, SharedString>>,
}

struct Installed(Entity<Backups>);

impl Global for Installed {}

pub fn backups(cx: &mut App) -> Entity<Backups> {
    if cx.try_global::<Installed>().is_none() {
        let backups = cx.new(|_| Backups::default());
        cx.set_global(Installed(backups));
    }
    cx.global::<Installed>().0.clone()
}

impl Backups {
    /// Runs one at a time. Without the answer it was not the only one.
    fn run<T: Send + 'static, E: From<Error> + Send + 'static, F>(
        &mut self,
        work: Work,
        start: impl FnOnce(Store, Control) -> F,
        cx: &mut Context<Self>,
    ) -> Task<Result<T, E>>
    where
        F: Future<Output = Result<T, E>> + Send + 'static,
    {
        if self.running.is_some() {
            return Task::ready(Err(Error::Busy.into()));
        }
        let (sender, mut steps) = mpsc::unbounded::<Progress>();
        let control = Control::new(move |progress| {
            let _ = sender.unbounded_send(progress);
        });
        self.running = Some(Running {
            work,
            done: 0.,
            finishing: false,
            stopping: false,
            control: control.clone(),
        });
        cx.notify();
        let store = cx.global::<Store>().clone();
        let job = start(store.clone(), control);
        let mut job = store.spawn(|_| job);
        cx.spawn(async move |this, cx| {
            let outcome = loop {
                match future::select(steps.next(), &mut job).await {
                    Either::Left((step, _)) => {
                        let Some(step) = step else {
                            continue;
                        };
                        let _ = this.update(cx, |this, cx| this.heard(step, cx));
                    }
                    Either::Right((outcome, _)) => break outcome,
                }
            };
            let outcome = outcome.unwrap_or_else(|error| {
                Err(Error::Io {
                    path: String::new(),
                    source: std::io::Error::other(error),
                }
                .into())
            });
            let _ = this.update(cx, |this, cx| {
                this.running = None;
                cx.notify();
            });
            outcome
        })
    }

    fn heard(&mut self, step: Progress, cx: &mut Context<Self>) {
        if let Some(running) = &mut self.running {
            let total = step.total_bytes.max(1) as f32;
            running.done = (step.done_bytes as f32 / total).clamp(0., 1.);
            running.finishing = step.phase == Phase::Finishing;
            cx.notify();
        }
    }

    pub fn stop(&mut self, cx: &mut Context<Self>) {
        if let Some(running) = &mut self.running {
            running.stopping = true;
            running.control.cancel();
            cx.notify();
        }
    }

    pub fn save(
        &mut self,
        target: PathBuf,
        recordings: bool,
        captures: bool,
        cx: &mut Context<Self>,
    ) {
        self.outcome = None;
        let saved = self.run(
            Work::Saving,
            |store, control| async move {
                let options = CreateOptions {
                    app_version: crate::identity::VERSION.into(),
                    recordings,
                    captures,
                    dictations: true,
                    sensitive: true,
                };
                let roots = store.roots();
                anlg_backup::create(&store.database(), &roots, &target, options, control).await
            },
            cx,
        );
        cx.spawn(async move |this, cx| {
            let outcome = match saved.await {
                Ok(created) => Outcome::Saved {
                    notes: created.manifest.counts.notes,
                    bytes: created.bytes,
                    left_out: created.manifest.left_out,
                },
                Err(Error::Cancelled) => Outcome::Stopped,
                Err(error) => Outcome::Failed(problem(&error)),
            };
            let _ = this.update(cx, |this, cx| {
                this.outcome = Some(outcome);
                cx.notify();
            });
        })
        .detach();
    }

    /// Compares a file with what is here.
    pub fn preview(
        &mut self,
        file: PathBuf,
        cx: &mut Context<Self>,
    ) -> Task<Result<Preview, Error>> {
        self.run(
            Work::Reading,
            |store, control| async move {
                let manifest = anlg_backup::inspect(&file)?;
                let bytes = std::fs::metadata(&file).map_or(0, |file| file.len());
                let roots = store.roots();
                let options = RestoreOptions::default();
                let db = store.db();
                let plan = anlg_backup::plan(db.pool(), &roots, &file, options, control).await?;
                Ok(Preview {
                    manifest,
                    bytes,
                    plan,
                })
            },
            cx,
        )
    }

    /// Adds what is missing, and changes or deletes nothing.
    pub fn restore(
        &mut self,
        file: PathBuf,
        cx: &mut Context<Self>,
    ) -> Task<Result<Restored, Error>> {
        self.run(
            Work::Restoring,
            |store, control| async move {
                add(&store, &file, RestoreOptions::default(), control).await
            },
            cx,
        )
    }

    /// Adds a copy of the library of the current app, which stays as it is.
    pub fn bring(&mut self, current: Current, cx: &mut Context<Self>) {
        self.brought = None;
        let brought = self.run(
            Work::Bringing,
            |store, control| async move { bridge::bring(&current, &store, &control).await },
            cx,
        );
        cx.spawn(async move |this, cx| {
            let brought = brought.await.map_err(|error: NoCopy| error.text());
            let _ = this.update(cx, |this, cx| {
                this.brought = Some(brought);
                cx.notify();
            });
        })
        .detach();
    }
}

pub(crate) async fn add(
    store: &Store,
    file: &Path,
    options: RestoreOptions,
    control: Control,
) -> Result<Restored, Error> {
    let db = store.db();
    let roots = store.roots();
    let restored = anlg_backup::restore(db.pool(), &roots, file, options, control).await?;
    // A backup from before tags became folders brings tags.
    let filed = anlg_db_app::file_tags_into_folders(db.pool()).await;
    if let Err(error) = filed.context("file the tags into folders") {
        tracing::error!(%error, "a restored backup keeps its tags");
    }
    crate::store::folders::tell(&db);
    for failure in &restored.failures {
        tracing::warn!(reason = %failure.reason, "not restored from the backup");
    }
    Ok(restored)
}

/// Says what went wrong, in the language of the app.
pub fn problem(error: &Error) -> SharedString {
    match error {
        Error::Cancelled => tr("The backup was stopped."),
        Error::NotABackup => tr("This is not a Librelog backup."),
        Error::Damaged(reason) => fill(
            tr("The backup is incomplete or damaged: {reason}"),
            "reason",
            reason,
        ),
        Error::NewerFormat { .. } => tr(
            "This backup was made by a newer version of Librelog. Update Librelog to restore it.",
        ),
        Error::Busy => tr("Another backup, restore or import is running. Wait for it to finish."),
        other => other.to_string().into(),
    }
}
