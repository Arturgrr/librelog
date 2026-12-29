//! Screenshots and recordings of the screen: taken by their shortcuts, kept in
//! a library, shown on cards and attached to the meeting that is recorded. What
//! happens next is decided by `anlg_capture_runtime`; this carries it out.

#[cfg(target_os = "linux")]
pub mod area;
#[cfg(target_os = "linux")]
pub mod cards;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod computer;
mod outside;
mod system_keys;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
#[cfg(test)]
mod tests;
#[cfg(target_os = "linux")]
mod windows;
mod words;

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

pub use anlg_annotate_engine::Listed;
use anlg_capture_engine::{
    self as engine, AnnotationCard, AnnotationCardAction, CaptureEvent, CaptureOutcome,
    RecordingStart, VideoEdit, VideoExport, VideoProject,
};
pub use anlg_capture_engine::{CaptureEntry, CaptureKind};
pub use anlg_capture_runtime::Phase;
use anlg_capture_runtime::{
    self as core, Action, BarOptions, Captured, Effect, Event, Failure, Kind, LibraryItem, Mode,
    Opened, Output, Step,
};
use anlg_db_core::Db;
use anlg_fs_sync_core::FsSyncCore;
use anlg_global_shortcuts::CaptureAction;
use anlg_note_library::captures::{
    self as attached, AnnotationFiles, Attachable, CaptureKind as AttachedKind,
};
use futures::{
    FutureExt as _, StreamExt as _,
    channel::{
        mpsc::{UnboundedSender, unbounded},
        oneshot,
    },
    future::BoxFuture,
};
use gpui::{
    AnyWindowHandle, App, AppContext as _, Context, Entity, EventEmitter, Global, SharedString,
    Task,
};
use tokio::runtime::{Handle, Runtime};

#[cfg(any(target_os = "linux", target_os = "macos"))]
use computer::Computer;
pub use outside::{Answer, Outside};
pub use system_keys::{SystemKeys, SystemKeysWork, system_keys, turn_captures_off};
pub use words::{act as act_name, in_language, kind as kind_name, show_in_files};

use crate::{
    annotate::{self, Annotated, annotate},
    hotkeys::Hotkeys,
    i18n::tr,
    recorder::{self, recorder},
    store::{self, CaptureChoices, CaptureKeys, SETTINGS_TABLES, Store},
    views::{
        capture_editor::{self, Source, Target, open_editor_window},
        video_editor::open_video_window,
    },
};

/// The settings are looked at again this long after a change.
const SETTLE: Duration = Duration::from_millis(200);

pub enum CaptureNews {
    Notice(Toast),
    /// The library is not what it was. The file of `edited` has other content.
    Changed {
        edited: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Toast {
    pub text: SharedString,
    pub failed: bool,
    pub act: Option<Act>,
}

/// What the button of a toast does.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Reveal(PathBuf),
    OpenScreenSettings,
}

/// What the parts that work on their own tell the one that decides.
pub enum Message {
    Core(Event),
    Engine(CaptureEvent),
    Shortcut(anlg_global_shortcuts::Event),
    /// Why the shortcuts don't work.
    NotHeld(String),
    Choices(Arc<CaptureChoices>),
    Say(Toast),
    /// One to open in the editor.
    Edit(CaptureEntry),
    Open(PathBuf),
    Reveal(PathBuf),
    /// Whatever became of attaching this one.
    Attached(String),
}

type Messages = UnboundedSender<Message>;
type Work = BoxFuture<'static, ()>;

/// A capture or an annotation, as the library lists them.
pub type Item = LibraryItem<CaptureEntry, Listed>;

pub struct Captures {
    runtime: Runtime,
    outside: Arc<dyn Outside>,
    messages: Messages,
    db: Arc<Db>,
    files: Arc<FsSyncCore>,
    core: core::Runtime,
    phase: Phase,
    choices: Option<Arc<CaptureChoices>>,
    held: CaptureKeys,
    meeting: Option<String>,
    /// What changes the copies in meetings, one at a time, so that an edit finds
    /// what was attached just before.
    copies: UnboundedSender<Work>,
    attaching: HashSet<String>,
    editors: HashMap<String, AnyWindowHandle>,
    loading: Task<()>,
    _messages: Task<()>,
}

impl EventEmitter<CaptureNews> for Captures {}

struct Capturing(Entity<Captures>);

impl Global for Capturing {}

pub fn captures(cx: &App) -> Entity<Captures> {
    cx.global::<Capturing>().0.clone()
}

/// Whether the screen can be captured on this computer.
pub fn available() -> bool {
    cfg!(any(target_os = "linux", target_os = "macos"))
}

/// Where the captures of a profile are.
pub fn folder(store: &Store) -> PathBuf {
    let folder = store.profile().join("captures");
    std::path::absolute(&folder).unwrap_or(folder)
}

/// Listens to the shortcuts of captures while the settings have them on. Has to
/// come after the recorder of meetings and the annotations.
pub fn install(
    outside: impl FnOnce(&Handle, Messages) -> Arc<dyn Outside>,
    cx: &mut App,
) -> anyhow::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("librelog-captures")
        .enable_all()
        .build()?;
    let store = cx.global::<Store>().clone();
    let (messages, mut heard) = unbounded();
    let outside = outside(runtime.handle(), messages.clone());
    system_keys::install(outside.clone(), runtime.handle().clone(), cx);
    let (copies, mut asked) = unbounded::<Work>();
    runtime.spawn(async move {
        while let Some(work) = asked.next().await {
            work.await;
        }
    });
    let captures = cx.new(|cx| {
        cx.on_app_quit(|this: &mut Captures, cx| this.finish(cx))
            .detach();
        cx.observe(&recorder(cx), |this: &mut Captures, _, cx| {
            this.follow_meeting(cx);
        })
        .detach();
        cx.subscribe(&annotate(cx), |this: &mut Captures, _, event, cx| {
            if let Annotated::Made { id, meeting } = event {
                this.show_annotation(id.clone(), meeting.clone(), cx);
            }
        })
        .detach();
        let mut changes = store.changes();
        cx.spawn(async move |this, cx| {
            while let Some(tables) = changes.recv().await {
                if SETTINGS_TABLES.iter().any(|table| tables.contains(*table))
                    && this.update(cx, |this, cx| this.load(cx)).is_err()
                {
                    return;
                }
            }
        })
        .detach();
        let mut this = Captures {
            runtime,
            outside,
            messages,
            db: store.db(),
            files: store.files(),
            core: core::Runtime::default(),
            phase: Phase::Idle,
            choices: None,
            held: CaptureKeys::default(),
            meeting: None,
            copies,
            attaching: HashSet::new(),
            editors: HashMap::new(),
            loading: Task::ready(()),
            _messages: cx.spawn(async move |this, cx| {
                while let Some(message) = heard.next().await {
                    if this.update(cx, |this, cx| this.take(message, cx)).is_err() {
                        return;
                    }
                }
            }),
        };
        this.load(cx);
        this
    });
    cx.set_global(Capturing(captures));
    Ok(())
}

/// The computer that this runs on, for [`install`].
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub fn computer(
    hotkeys: &Arc<Hotkeys>,
    cx: &App,
) -> impl FnOnce(&Handle, Messages) -> Arc<dyn Outside> + use<> {
    let (hotkeys, root) = (hotkeys.clone(), folder(cx.global::<Store>()));
    #[cfg(target_os = "linux")]
    let windows = Arc::new(windows::AppWindows::new(cx));
    #[cfg(target_os = "macos")]
    let annotations = annotate(cx).read(cx).outside();
    move |runtime, messages| {
        Computer::new(
            root,
            &hotkeys,
            runtime,
            messages,
            #[cfg(target_os = "linux")]
            windows,
            #[cfg(target_os = "macos")]
            annotations,
        )
    }
}

impl Captures {
    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// Whether captures and annotations are put in folders.
    pub fn has_folders(&self) -> bool {
        self.choices.as_ref().is_some_and(|choices| choices.folders)
    }

    /// Does what a shortcut would. Nothing happens while captures are off.
    pub fn capture(&mut self, action: Action, cx: &mut Context<Self>) {
        if self.runs() {
            self.send(Event::Shortcut(action), cx);
        }
    }

    /// The captures and the annotations together, the newest first.
    pub fn list(&self, cx: &App) -> Task<Result<Vec<Item>, SharedString>> {
        let captures = self.runtime.spawn(self.outside.list());
        let annotations = annotate::available().then(|| annotate(cx).read(cx).list(cx));
        cx.background_spawn(async move {
            let captures = done(captures).await?;
            let annotations = match annotations {
                Some(annotations) => annotations.await.unwrap_or_else(|error| {
                    tracing::warn!(%error, "could not list the annotations");
                    Vec::new()
                }),
                None => Vec::new(),
            };
            Ok(core::merge_captures(
                captures,
                annotations,
                |capture| capture.created_ms,
                |annotation| annotation.created_at_ms as i64,
            ))
        })
    }

    pub fn copy(&self, id: String, cx: &App) -> Task<Result<(), SharedString>> {
        self.ask(self.outside.copy(id), cx)
    }

    pub fn copy_text(&self, text: String, cx: &App) -> Task<Result<(), SharedString>> {
        self.ask(self.outside.copy_text(text), cx)
    }

    pub fn delete(&self, id: String, cx: &Context<Self>) -> Task<Result<(), SharedString>> {
        let deleted = self.ask(self.outside.delete(id), cx);
        cx.spawn(async move |this, cx| {
            deleted.await?;
            let _ = this.update(cx, |_, cx| cx.emit(CaptureNews::Changed { edited: None }));
            Ok(())
        })
    }

    /// Shows a file in the system's file manager.
    pub fn reveal(&self, path: &Path, cx: &App) -> Result<(), SharedString> {
        self.with_file(path, || self.outside.reveal(path, cx))
    }

    /// Opens a file in the app the system has for it.
    pub fn open(&self, path: &Path, cx: &App) -> Result<(), SharedString> {
        self.with_file(path, || self.outside.open(path, cx))
    }

    fn with_file(&self, path: &Path, act: impl FnOnce()) -> Result<(), SharedString> {
        if !path.exists() {
            return Err(tr("The file is no longer available."));
        }
        act();
        Ok(())
    }

    /// Makes an annotation of a recording, with the clicks that are kept with it.
    pub fn annotate_video(
        &self,
        entry: &CaptureEntry,
        cx: &Context<Self>,
    ) -> Task<Result<(), SharedString>> {
        let clicks = self.ask(self.outside.clicks(entry.id.clone()), cx);
        let path = entry.path.clone();
        cx.spawn(async move |_, cx| {
            let clicks = clicks.await?;
            let clicks = clicks
                .into_iter()
                .map(|click| anlg_annotate_runtime::VideoClick {
                    t_ms: click.t_ms,
                    x: click.x,
                    y: click.y,
                })
                .collect();
            cx.update(|cx| {
                annotate(cx).update(cx, |annotate, cx| annotate.import_video(path, clicks, cx));
            });
            Ok(())
        })
    }

    /// The card of a capture that was taken off its meeting offers the pin again.
    pub fn detached(&self, id: String) {
        let done = self.outside.set_attached(id, false);
        self.runtime.spawn(async move {
            if let Err(error) = done.await {
                tracing::debug!(error, "the card of a detached capture");
            }
        });
    }

    /// Whether a capture has an editor here.
    pub fn may_edit(&self, kind: CaptureKind) -> bool {
        match kind {
            CaptureKind::Screenshot => true,
            CaptureKind::Video => self.outside.edits_videos(),
            CaptureKind::Gif => false,
        }
    }

    pub fn choices(&self) -> Option<&CaptureChoices> {
        self.choices.as_deref()
    }

    pub fn video_project(&self, id: String, cx: &App) -> Task<Result<VideoProject, SharedString>> {
        self.ask(self.outside.video_project(id), cx)
    }

    pub fn save_video_edit(
        &self,
        id: String,
        edit: VideoEdit,
        cx: &App,
    ) -> Task<Result<(), SharedString>> {
        self.ask(self.outside.save_video_edit(id, edit), cx)
    }

    /// Goes on, and shows in the library, also if nobody waits for it anymore.
    pub fn export_video(
        &self,
        id: String,
        request: VideoExport,
        cx: &Context<Self>,
    ) -> Task<Result<Option<CaptureEntry>, SharedString>> {
        let made = self.ask(self.outside.export_video(id, request), cx);
        let (tell, told) = oneshot::channel();
        cx.spawn(async move |this, cx| {
            let made = made.await;
            if matches!(made, Ok(Some(_))) {
                let _ = this.update(cx, |_, cx| cx.emit(CaptureNews::Changed { edited: None }));
            }
            let _ = tell.send(made);
        })
        .detach();
        cx.background_spawn(async move {
            told.await
                .unwrap_or_else(|error| Err(error.to_string().into()))
        })
    }

    pub fn export_progress(&self, cx: &App) -> Task<Result<Option<f64>, SharedString>> {
        self.ask(self.outside.export_progress(), cx)
    }

    pub fn cancel_export(&self, cx: &App) -> Task<Result<(), SharedString>> {
        self.ask(self.outside.cancel_export(), cx)
    }

    pub fn close_card(&self, id: String) {
        let closed = self.outside.close_card(id);
        self.say_if_failed(closed);
    }

    /// Opens a capture in its editor, or shows the window that has it.
    pub fn edit(&mut self, entry: CaptureEntry, cx: &mut Context<Self>) -> anyhow::Result<()> {
        if let Some(editor) = self.editors.get(&entry.id)
            && editor
                .update(cx, |_, window, _| window.activate_window())
                .is_ok()
        {
            return Ok(());
        }
        if entry.kind == CaptureKind::Video {
            let editor = open_video_window(&entry, cx)?;
            self.editors.insert(entry.id, editor.into());
            return Ok(());
        }
        let close_after_copy = self
            .choices
            .as_ref()
            .is_some_and(|choices| choices.close_after_copy);
        let source = Source {
            path: entry.path.clone().into(),
            scale: if entry.scale > 0. { entry.scale } else { 1. },
            close_after_copy,
        };
        let (this, id) = (cx.weak_entity(), entry.id.clone());
        let target: Target = Rc::new(move |output, cx| {
            this.update(cx, |this, cx| {
                this.put(id.clone(), close_after_copy, output, cx)
            })
            .unwrap_or_else(|error| Task::ready(Err(error.to_string().into())))
        });
        let editor = open_editor_window(source, target, cx)?;
        self.editors.insert(entry.id, editor.into());
        Ok(())
    }

    /// Does what the editor asks with the picture of a capture.
    fn put(
        &mut self,
        id: String,
        close_after_copy: bool,
        output: capture_editor::Output,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), SharedString>> {
        let (outside, messages) = (self.outside.clone(), self.messages.clone());
        // The one whose file is another now.
        let work: Answer<Option<String>> = match output {
            capture_editor::Output::Copy { picture, edited } => async move {
                outside.copy_picture(picture.clone()).await?;
                if !close_after_copy {
                    return Ok(None);
                }
                // The editor goes, and its marks with it: what was copied is
                // kept beside the capture, which stays as it was.
                let kept = if edited {
                    let png = tokio::task::spawn_blocking(move || {
                        anlg_capture_editor::to_png(&picture).map_err(|error| error.to_string())
                    });
                    let png = png.await.map_err(|error| error.to_string())??;
                    Some(outside.save(id.clone(), png, false).await?.id)
                } else {
                    None
                };
                outside.close_card(id).await?;
                Ok(kept)
            }
            .boxed(),
            capture_editor::Output::Save { png } => {
                async move { Ok(Some(outside.save(id, png, true).await?.id)) }.boxed()
            }
            // Written over a capture, that one changes.
            capture_editor::Output::SaveAs { png, to } => async move {
                outside.export(to.clone(), png).await?;
                let over = outside.list().await?.into_iter();
                Ok(over
                    .map(|entry| (entry.id, entry.path))
                    .find(|(_, path)| Path::new(path) == to)
                    .map(|(id, _)| id))
            }
            .boxed(),
            // A copy: the capture keeps its own picture, and an app that saves
            // over what it opened changes only this one.
            capture_editor::Output::Open { png } => async move {
                let merged = outside.save(id, png, false).await?;
                let _ = messages.unbounded_send(Message::Open(merged.path.into()));
                Ok(Some(merged.id))
            }
            .boxed(),
        };
        let work = self.ask(work, cx);
        cx.spawn(async move |this, cx| {
            if let Some(edited) = work.await? {
                let _ = this.update(cx, |this, cx| this.edited(edited, cx));
            }
            Ok(())
        })
    }

    /// Finishes what records, before the app ends.
    pub fn finish(&self, cx: &App) -> Task<()> {
        let done = self.runtime.spawn(self.outside.shutdown());
        cx.background_spawn(async move {
            if let Err(error) = done.await {
                tracing::error!(%error, "a capture was not finished");
            }
        })
    }

    /// What the button of a toast does.
    pub fn act(&mut self, act: Act, cx: &mut Context<Self>) {
        match act {
            Act::Reveal(path) => {
                if let Err(why) = self.reveal(&path, cx) {
                    cx.emit(CaptureNews::Notice(words::fail(why)));
                }
            }
            Act::OpenScreenSettings => {
                let opened = self.outside.open_screen_settings();
                self.say_if_failed(opened);
            }
        }
    }

    /// Runs what the engine does, for a view that says how it went.
    fn ask<T: Send + 'static>(&self, answer: Answer<T>, cx: &App) -> Task<Result<T, SharedString>> {
        let answer = self.runtime.spawn(answer);
        cx.background_spawn(done(answer))
    }

    fn say_if_failed(&self, work: Answer<()>) {
        let messages = self.messages.clone();
        self.runtime.spawn(async move {
            if let Err(error) = work.await {
                let _ = messages.unbounded_send(Message::Say(words::problem(&error)));
            }
        });
    }

    fn runs(&self) -> bool {
        let on = self.choices.as_ref().is_some_and(|choices| choices.on);
        core::runs(on, self.phase)
    }

    /// Reads the settings again, a moment after they change.
    fn load(&mut self, cx: &mut Context<Self>) {
        if !available() {
            return;
        }
        let (db, messages) = (self.db.clone(), self.messages.clone());
        let runtime = self.runtime.handle().clone();
        let wait = if self.choices.is_some() {
            SETTLE
        } else {
            Duration::ZERO
        };
        self.loading = cx.spawn(async move |_, cx| {
            cx.background_executor().timer(wait).await;
            let loaded = runtime.spawn(async move { CaptureChoices::load(&db).await });
            match loaded.await.map_err(anyhow::Error::from).flatten() {
                Ok(choices) => {
                    let _ = messages.unbounded_send(Message::Choices(Arc::new(choices)));
                }
                Err(error) => tracing::error!(%error, "could not read how to capture the screen"),
            }
        });
    }

    fn choose(&mut self, choices: Arc<CaptureChoices>, cx: &mut Context<Self>) {
        let settings = choices.settings.clone();
        let first = self.choices.replace(choices).is_none();
        self.send(Event::Settings(settings), cx);
        if first {
            self.send(Event::Recover, cx);
        }
        self.hold_keys();
        cx.notify();
    }

    /// Keeps the keys until what records has ended, also once it is turned off.
    fn hold_keys(&mut self) {
        let keys = match &self.choices {
            Some(choices) if self.runs() => choices.keys.clone(),
            _ => CaptureKeys::default(),
        };
        if self.held != keys {
            self.held = keys.clone();
            self.outside.hold(keys);
        }
    }

    fn follow_meeting(&mut self, cx: &App) {
        let meeting = meeting_now(cx);
        if self.meeting != meeting {
            self.meeting = meeting.clone();
            self.outside.set_meeting(meeting);
        }
    }

    fn edited(&mut self, id: String, cx: &mut Context<Self>) {
        cx.emit(CaptureNews::Changed {
            edited: Some(id.clone()),
        });
        let (db, files) = (self.db.clone(), self.files.clone());
        let (outside, messages) = (self.outside.clone(), self.messages.clone());
        self.queue(async move {
            let find = || async {
                let listed = outside.list().await?;
                Ok(listed.into_iter().find(|it| it.id == id).map(attachable))
            };
            if let Err(error) = attached::refresh_captures(db.pool(), &files, &id, find).await {
                let title = tr("Could not update the copy in the meeting");
                let toast = words::could_not(title, &error.to_string());
                let _ = messages.unbounded_send(Message::Say(toast));
            }
        });
    }

    fn queue(&self, work: impl Future<Output = ()> + Send + 'static) {
        let _ = self.copies.unbounded_send(work.boxed());
    }

    /// Puts a capture in the note of a meeting, for the pin of its card.
    fn attach(
        &mut self,
        id: String,
        meeting: String,
        find: impl Future<Output = Result<Attachable, SharedString>> + Send + 'static,
    ) {
        if !self.attaching.insert(id.clone()) {
            return;
        }
        let (db, files) = (self.db.clone(), self.files.clone());
        let (outside, messages) = (self.outside.clone(), self.messages.clone());
        self.queue(async move {
            let attached = async {
                let item = find.await?;
                attached::attach_capture(db.pool(), &files, &meeting, &item)
                    .await
                    .map_err(|error| in_language(&error.to_string()))?;
                let marked = outside.set_attached(id.clone(), true).await;
                marked.map_err(|error| in_language(&error))
            };
            let toast = match attached.await {
                Ok(()) => words::say(tr("Attached to the meeting")),
                Err(why) => words::could_not(tr("Could not attach it to the meeting"), &why),
            };
            let _ = messages.unbounded_send(Message::Attached(id));
            let _ = messages.unbounded_send(Message::Say(toast));
        });
    }

    /// One annotation, wherever it is wanted from.
    fn annotation(&self, id: String, cx: &App) -> Task<Result<Listed, SharedString>> {
        let listed = annotate(cx).read(cx).list(cx);
        cx.background_spawn(async move {
            let listed = listed
                .await
                .map_err(|error| in_language(&error.to_string()))?;
            listed
                .into_iter()
                .find(|annotation| annotation.id == id)
                .ok_or_else(|| tr("The annotation no longer exists."))
        })
    }

    /// A finished annotation leaves a card as a capture does.
    fn show_annotation(&mut self, id: String, meeting: Option<String>, cx: &mut Context<Self>) {
        cx.emit(CaptureNews::Changed { edited: None });
        let shows = |choices: &Arc<CaptureChoices>| choices.settings.show_card;
        if !available() || !self.choices.as_ref().is_some_and(shows) {
            return;
        }
        let meeting = meeting.or_else(|| self.meeting.clone());
        let (found, outside) = (self.annotation(id, cx), self.outside.clone());
        let runtime = self.runtime.handle().clone();
        cx.background_spawn(async move {
            let Ok(annotation) = found.await else {
                return;
            };
            let shown = outside.show_annotation(AnnotationCard {
                id: annotation.id,
                path: annotation.contact_sheet,
                duration_ms: annotation.duration_ms as u64,
                meeting,
                labels: words::screenshot_labels(),
            });
            if let Ok(Err(error)) = runtime.spawn(shown).await {
                tracing::warn!(error, "the card of an annotation");
            }
        })
        .detach();
    }

    fn annotation_card(
        &mut self,
        id: String,
        action: AnnotationCardAction,
        meeting: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let found = self.annotation(id.clone(), cx);
        if action == AnnotationCardAction::Attach {
            if let Some(meeting) = meeting {
                self.attach(id, meeting, async move {
                    Ok(annotation_attachable(found.await?))
                });
            }
            return;
        }
        let (outside, messages) = (self.outside.clone(), self.messages.clone());
        self.runtime.spawn(async move {
            let done = async {
                let annotation = found.await?;
                let sheet = annotation.contact_sheet.into();
                match action {
                    AnnotationCardAction::Copy => {
                        let copied = outside.copy_text(annotation.summary).await;
                        copied.map_err(|error| in_language(&error))?;
                    }
                    AnnotationCardAction::Show => {
                        let _ = messages.unbounded_send(Message::Reveal(sheet));
                    }
                    AnnotationCardAction::Open | AnnotationCardAction::Attach => {
                        let _ = messages.unbounded_send(Message::Open(sheet));
                    }
                }
                Ok(())
            };
            if let Err(why) = done.await {
                let _ = messages.unbounded_send(Message::Say(words::fail(why)));
            }
        });
    }

    fn take(&mut self, message: Message, cx: &mut Context<Self>) {
        match message {
            Message::Core(event) => self.send(event, cx),
            Message::Engine(event) => self.hear(event, cx),
            Message::Shortcut(anlg_global_shortcuts::Event::Capture(action)) => {
                let action = match action {
                    CaptureAction::Area => Action::Screenshot(Mode::Area),
                    CaptureAction::Fullscreen => Action::Screenshot(Mode::Fullscreen),
                    CaptureAction::Window => Action::Screenshot(Mode::Window),
                    CaptureAction::Record => Action::Record(Output::Mp4),
                    CaptureAction::Gif => Action::Record(Output::Gif),
                    CaptureAction::Replay | CaptureAction::Memory => return,
                };
                self.capture(action, cx);
            }
            Message::Shortcut(_) => {}
            Message::NotHeld(problem) => {
                cx.emit(CaptureNews::Notice(words::problem(&problem)));
            }
            Message::Choices(choices) => self.choose(choices, cx),
            Message::Say(toast) => cx.emit(CaptureNews::Notice(toast)),
            Message::Edit(entry) => {
                if let Err(error) = self.edit(entry, cx) {
                    let failure = Failure::Error(error.to_string());
                    self.send(Event::OpenFailed(failure), cx);
                }
            }
            Message::Open(path) => {
                if let Err(why) = self.open(&path, cx) {
                    cx.emit(CaptureNews::Notice(words::fail(why)));
                }
            }
            Message::Reveal(path) => self.act(Act::Reveal(path), cx),
            Message::Attached(id) => {
                self.attaching.remove(&id);
            }
        }
    }

    fn hear(&mut self, event: CaptureEvent, cx: &mut Context<Self>) {
        let event = match event {
            CaptureEvent::Captured { entry } => {
                cx.emit(CaptureNews::Changed { edited: None });
                Event::Captured {
                    captured: Captured {
                        kind: kind_of(entry.kind),
                        id: entry.id,
                        path: entry.path,
                        in_library: entry.in_library,
                    },
                    in_front: cx.active_window().is_some(),
                }
            }
            CaptureEvent::RecordingStarted { .. } => Event::RecordingStarted,
            CaptureEvent::RecordingStopped { reason } => Event::RecordingEnded {
                discarded: reason == "discarded",
            },
            CaptureEvent::Failed { message } => Event::Failed(Failure::of(&message)),
            CaptureEvent::CardAction { id, action } => match action {
                engine::CardActionKind::Edit => Event::CardEdit { id },
                engine::CardActionKind::Open => Event::CardOpen { id },
            },
            CaptureEvent::Attach { entry, meeting } => {
                let id = entry.id.clone();
                self.attach(id, meeting, async move { Ok(attachable(entry)) });
                return;
            }
            CaptureEvent::AnnotationCard {
                id,
                action,
                meeting,
            } => {
                self.annotation_card(id, action, meeting, cx);
                return;
            }
        };
        self.send(event, cx);
    }

    fn send(&mut self, event: Event, cx: &mut Context<Self>) {
        for effect in self.core.dispatch(event) {
            self.carry_out(effect, cx);
        }
    }

    /// Does a step of a capture. It always answers, whatever happens.
    fn step<T: Send + 'static>(
        &self,
        step: Step,
        work: impl Future<Output = Result<T, String>> + Send + 'static,
        then: impl FnOnce(T) -> Event + Send + 'static,
    ) {
        let (work, messages) = (self.runtime.spawn(work), self.messages.clone());
        self.runtime.spawn(async move {
            let done = work.await.unwrap_or_else(|error| Err(error.to_string()));
            let _ = messages.unbounded_send(Message::Core(match done {
                Ok(done) => then(done),
                Err(error) => Event::StepFailed {
                    step,
                    failure: Failure::of(&error),
                },
            }));
        });
    }

    fn carry_out(&mut self, effect: Effect, cx: &mut Context<Self>) {
        let outside = self.outside.clone();
        match effect {
            Effect::Phase(phase) => {
                self.phase = phase;
                self.hold_keys();
                cx.notify();
            }
            Effect::ProbeScreenRecording { step } => {
                self.step(step, outside.screen_access(), move |access| {
                    Event::ScreenRecording { step, access }
                });
            }
            Effect::RequestScreenRecording { step } => {
                let asked = async move {
                    outside.ask_for_screen().await?;
                    outside.screen_access().await
                };
                self.step(step, asked, move |access| Event::ScreenRecording {
                    step,
                    access,
                });
            }
            Effect::CheckMicrophone { step } => {
                let heard = async move { Ok(outside.may_hear().await) };
                self.step(step, heard, move |allowed| Event::Microphone {
                    step,
                    allowed,
                });
            }
            Effect::Screenshot { step, request } => {
                let taken = outside.screenshot(screenshot_request(request));
                self.step(step, taken, move |outcome| Event::Screenshot {
                    step,
                    switched: match outcome {
                        CaptureOutcome::Switched { to } => output_of(to),
                        CaptureOutcome::Captured { .. } | CaptureOutcome::Cancelled => None,
                    },
                });
            }
            Effect::Record { step, request } => {
                let started = outside.record(recording_request(request));
                self.step(step, started, move |start| Event::Opened {
                    step,
                    opened: match start {
                        RecordingStart::Recording { options, .. } => {
                            Opened::Recording(options.map(|it| BarOptions {
                                microphone: it.microphone,
                                system_audio: it.system_audio,
                                camera: it.camera,
                                countdown_s: it.countdown_s,
                            }))
                        }
                        RecordingStart::Cancelled => Opened::Cancelled,
                        RecordingStart::Switched { .. } => Opened::Switched,
                    },
                });
            }
            Effect::Stop { step } => {
                self.step(step, outside.stop(), move |()| Event::Stopped { step });
            }
            Effect::CancelRecording => {
                let messages = self.messages.clone();
                self.runtime.spawn(async move {
                    if let Err(error) = outside.cancel().await {
                        let failed = Event::Failed(Failure::of(&error));
                        let _ = messages.unbounded_send(Message::Core(failed));
                    }
                });
            }
            Effect::Status { step } => {
                let phase = async move { Ok(outside.phase()) };
                self.step(step, phase, move |phase| Event::Status { step, phase });
            }
            Effect::SaveOptions(options) => {
                let db = self.db.clone();
                self.runtime.spawn(async move {
                    if let Err(error) = store::save_capture_options(&db, options).await {
                        tracing::error!(%error, "could not keep the choices of a recording");
                    }
                });
            }
            Effect::OpenEditor { id } => self.find(id, Message::Edit),
            Effect::OpenCapture { id } => {
                self.find(id, |entry| Message::Open(entry.path.into()));
            }
            Effect::Notify(notice) => cx.emit(CaptureNews::Notice(words::notice(notice))),
        }
    }

    /// Looks a capture up to open it, which may be gone by now.
    fn find(&self, id: String, then: impl FnOnce(CaptureEntry) -> Message + Send + 'static) {
        let (listed, messages) = (self.outside.list(), self.messages.clone());
        self.runtime.spawn(async move {
            let found = listed.await.and_then(|listed| {
                listed
                    .into_iter()
                    .find(|entry| entry.id == id)
                    .ok_or_else(|| tr("This one is no longer in your captures.").to_string())
            });
            let _ = messages.unbounded_send(match found {
                Ok(entry) => then(entry),
                Err(error) => Message::Core(Event::OpenFailed(Failure::of(&error))),
            });
        });
    }
}

async fn done<T>(work: tokio::task::JoinHandle<Result<T, String>>) -> Result<T, SharedString> {
    let done = work.await.unwrap_or_else(|error| Err(error.to_string()));
    done.map_err(|error| in_language(&error))
}

/// The note of the meeting that is being recorded.
fn meeting_now(cx: &App) -> Option<String> {
    let recorder = recorder(cx).read(cx);
    if recorder.phase() != recorder::Phase::Recording {
        return None;
    }
    recorder.note().map(str::to_owned)
}

pub fn kind_of(kind: CaptureKind) -> Kind {
    match kind {
        CaptureKind::Screenshot => Kind::Screenshot,
        CaptureKind::Video => Kind::Video,
        CaptureKind::Gif => Kind::Gif,
    }
}

/// None for a screenshot, which is not recorded.
fn output_of(kind: CaptureKind) -> Option<Output> {
    match kind {
        CaptureKind::Screenshot => None,
        CaptureKind::Video => Some(Output::Mp4),
        CaptureKind::Gif => Some(Output::Gif),
    }
}

fn mode_of(mode: Mode) -> engine::CaptureMode {
    match mode {
        Mode::Area => engine::CaptureMode::Area,
        Mode::Window => engine::CaptureMode::Window,
        Mode::Fullscreen => engine::CaptureMode::Fullscreen,
    }
}

fn screenshot_request(it: core::Screenshot) -> engine::ScreenshotRequest {
    engine::ScreenshotRequest {
        mode: mode_of(it.mode),
        format: match it.format {
            core::ImageFormat::Png => engine::ImageFormat::Png,
            core::ImageFormat::Jpeg => engine::ImageFormat::Jpeg,
        },
        show_cursor: it.show_cursor,
        copy: it.copy,
        save_dir: it.save_dir,
        folder: it.folder,
        show_card: it.show_card,
        labels: words::screenshot_labels(),
        bar: it.bar,
        adjust: it.adjust,
    }
}

fn recording_request(it: core::Recording) -> engine::RecordingRequest {
    engine::RecordingRequest {
        mode: mode_of(it.mode),
        output: match it.output {
            Output::Mp4 => engine::RecordingOutput::Mp4,
            Output::Gif => engine::RecordingOutput::Gif,
        },
        fps: it.fps,
        show_cursor: it.show_cursor,
        microphone: it.microphone,
        system_audio: it.system_audio,
        countdown_s: it.countdown_s,
        gif_fps: it.gif_fps,
        gif_max_width: it.gif_max_width,
        copy: it.copy,
        save_dir: it.save_dir,
        folder: it.folder,
        show_card: it.show_card,
        labels: words::recording_labels(),
        max_duration_s: None,
        scale: it.quality.scale,
        max_height: it.quality.max_height,
        codec: if it.quality.hevc {
            engine::VideoCodec::Hevc
        } else {
            engine::VideoCodec::H264
        },
        camera: it.camera,
        bar: it.bar,
        separate_tracks: it.separate_tracks,
        record_keys: it.record_keys,
        draw_keys: it.draw_keys,
    }
}

/// The capture and its files, to be copied into a note.
fn attachable(entry: CaptureEntry) -> Attachable {
    let kind = kind_of(entry.kind);
    let still = (kind != Kind::Screenshot && !entry.thumbnail_path.is_empty())
        .then(|| entry.thumbnail_path.into());
    Attachable {
        capture_id: entry.id,
        kind: match kind {
            Kind::Screenshot => AttachedKind::Screenshot,
            Kind::Video => AttachedKind::Video,
            Kind::Gif => AttachedKind::Gif,
        },
        title: words::kind(kind).into(),
        main: entry.path.into(),
        thumbnail: still,
        video: None,
        frames: Vec::new(),
        prefix: None,
        created_ms: entry.created_ms,
        duration_ms: entry.duration_ms as i64,
        width: entry.width,
        height: entry.height,
        narration: None,
        summary: None,
    }
}

fn annotation_attachable(annotation: Listed) -> Attachable {
    AnnotationFiles {
        id: annotation.id,
        dir: annotation.dir,
        created_ms: annotation.created_at_ms as i64,
        duration_ms: annotation.duration_ms as i64,
        narration: annotation.narration,
        summary: annotation.summary,
        contact_sheet: annotation.contact_sheet.into(),
        video: annotation.video.map(Into::into),
        frames: annotation.frames.into_iter().map(Into::into).collect(),
    }
    .attachable(tr("Annotation").into())
}
