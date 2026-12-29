use std::{collections::BTreeSet, rc::Rc, sync::Arc, time::Instant};

use anlg_db_core::Db;
use futures::future::BoxFuture;
use gpui::{App, AppContext as _, Context, Entity, EventEmitter, Task};

use crate::{
    store::{self, Contents, SETTINGS_TABLES, Store},
    ui::template_icon::FolderIcons,
};

const TABLES: &[&str] = &[
    "sessions",
    "session_extra_folders",
    "action_items",
    "item_folders",
    "folders",
    "folder_attachments",
    "humans",
];

pub enum LibraryEvent {
    /// Something wrote a note's text.
    PagesChanged,
    /// Something wrote what was said in a meeting, or who said it.
    TranscriptsChanged,
    /// Something wrote the settings.
    SettingsChanged,
}

pub const TRANSCRIPT_TABLES: &[&str] = &[
    "transcripts",
    "transcript_highlights",
    "transcript_live_deltas",
    "transcript_versions",
    "session_participants",
    "humans",
    // Where a recording says that it is gone.
    "attachment_local_state",
];

/// What the lists show, kept as the database is.
pub struct Library {
    contents: Rc<Contents>,
    loaded: bool,
    refresh: Task<()>,
    _changes: Task<()>,
}

impl EventEmitter<LibraryEvent> for Library {}

impl Library {
    pub fn new(cx: &mut App) -> Entity<Self> {
        let mut changes = cx.global::<Store>().changes();
        cx.new(|cx| {
            let mut library = Self {
                contents: Rc::default(),
                loaded: false,
                refresh: Task::ready(()),
                _changes: cx.spawn(async move |library, cx| {
                    while let Some(tables) = changes.recv().await {
                        let updated = library
                            .update(cx, |library: &mut Self, cx| library.changed(&tables, cx));
                        if updated.is_err() {
                            return;
                        }
                    }
                }),
            };
            library.reload(cx);
            library
        })
    }

    pub fn contents(&self) -> Rc<Contents> {
        self.contents.clone()
    }

    pub fn loaded(&self) -> bool {
        self.loaded
    }

    fn changed(&mut self, tables: &BTreeSet<String>, cx: &mut Context<Self>) {
        // An empty name stands for writes that were too many to count.
        let all = tables.contains("");
        if all || tables.contains("session_documents") || tables.contains("sessions") {
            cx.emit(LibraryEvent::PagesChanged);
        }
        if all
            || TRANSCRIPT_TABLES
                .iter()
                .any(|table| tables.contains(*table))
        {
            cx.emit(LibraryEvent::TranscriptsChanged);
        }
        if all || SETTINGS_TABLES.iter().any(|table| tables.contains(*table)) {
            cx.emit(LibraryEvent::SettingsChanged);
        }
        if all || TABLES.iter().any(|table| tables.contains(*table)) {
            self.reload(cx);
        }
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let load = cx
            .global::<Store>()
            .spawn(|db| async move { store::load(&db).await });
        self.refresh = cx.spawn(async move |library, cx| {
            let contents = match load.await {
                Ok(Ok(contents)) => contents,
                Ok(Err(error)) => {
                    tracing::error!(%error, "could not load the notes");
                    return;
                }
                Err(_) => return,
            };
            let _ = library.update(cx, |library, cx| {
                library.loaded = true;
                if *library.contents != contents {
                    cx.set_global(FolderIcons(contents.folder_icons.clone()));
                    library.contents = Rc::new(contents);
                }
                cx.notify();
            });
        });
    }
}

type Load<T> = Rc<dyn Fn(Arc<Db>) -> BoxFuture<'static, anyhow::Result<T>>>;

/// What a screen reads from the database, read again when one of its tables
/// changes.
pub struct Live<T> {
    value: Rc<T>,
    loaded: bool,
    /// When reading the value began.
    read_at: Instant,
    load: Load<T>,
    refresh: Task<()>,
    _changes: Task<()>,
}

impl<T: Default + PartialEq + Send + 'static> Live<T> {
    pub fn new(
        tables: &'static [&'static str],
        load: impl Fn(Arc<Db>) -> BoxFuture<'static, anyhow::Result<T>> + 'static,
        cx: &mut App,
    ) -> Entity<Self> {
        let load: Load<T> = Rc::new(load);
        let mut changes = cx.global::<Store>().changes();
        cx.new(|cx| {
            let mut live = Self {
                value: Rc::default(),
                loaded: false,
                read_at: Instant::now(),
                load,
                refresh: Task::ready(()),
                _changes: cx.spawn(async move |live, cx| {
                    while let Some(changed) = changes.recv().await {
                        let ours = changed.contains("")
                            || tables.iter().any(|table| changed.contains(*table));
                        if ours && live.update(cx, Self::reload).is_err() {
                            return;
                        }
                    }
                }),
            };
            live.reload(cx);
            live
        })
    }

    /// Reads something else from now on. The value stays until it is there.
    pub fn read_with(
        &mut self,
        load: impl Fn(Arc<Db>) -> BoxFuture<'static, anyhow::Result<T>> + 'static,
        cx: &mut Context<Self>,
    ) {
        self.load = Rc::new(load);
        self.reload(cx);
    }

    pub fn value(&self) -> Rc<T> {
        self.value.clone()
    }

    pub fn loaded(&self) -> bool {
        self.loaded
    }

    pub fn read_at(&self) -> Instant {
        self.read_at
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let read_at = Instant::now();
        let load = cx.global::<Store>().spawn(|db| (self.load)(db));
        self.refresh = cx.spawn(async move |live, cx| {
            let value = match load.await {
                Ok(Ok(value)) => value,
                failed => {
                    tracing::error!(error = ?failed.map(|loaded| loaded.err()), "could not load");
                    return;
                }
            };
            let _ = live.update(cx, |live, cx| {
                live.read_at = read_at;
                if !live.loaded || *live.value != value {
                    live.loaded = true;
                    live.value = Rc::new(value);
                    cx.notify();
                }
            });
        });
    }
}
