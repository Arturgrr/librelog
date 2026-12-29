use std::{path::PathBuf, rc::Rc, sync::Arc, time::Duration};

use futures::lock::Mutex;
use gpui::{
    App, AppContext as _, Context, DefiniteLength, ElementId, Entity, EventEmitter, Focusable,
    MouseButton, MouseDownEvent, Pixels, Point, Render, SharedString, Stateful, Subscription, Task,
    Window, div, prelude::*, px, relative,
};
use tokio::task::JoinHandle;

use super::{
    chat::undo_edit,
    dialog::Dialog,
    find::{Find, FindBar, FindEvent, Query, Replace},
    lock_screen,
    meeting::{MeetingEvent, MeetingView},
    meeting_audio::MeetingAudio,
    meeting_captures::MeetingCaptures,
    menu::MenuItem,
    note_filing::SuggestedFolders,
    overlays::{Anchor, Overlays},
    record,
    summary::{SummaryEvent, SummaryView},
    transcribe_options::add_recording,
};
use crate::{
    editor::{EditorEvent, EditorPane, Mention, Suggest},
    i18n::{language, tr},
    importer::{importer, is_recording},
    library::{Library, LibraryEvent},
    lock::{self, Locks},
    preferences::preferences,
    recorder::recorder,
    store::{
        self, Ask, Contact, ContactKind, NewFile, NoteFiles, NoteText, Page, PageKind,
        SpeechChoice, Store, Transcript,
    },
    summarizer::summarizer,
    transcriber::transcriber,
    ui::{
        a11y::{Accessible, toggled},
        components::{TEXT, TEXT_XS, empty_state, icon, icon_button, primary_button},
        input::{InputEvent, TextInput},
        theme::{MEDIUM, radius, theme},
    },
};

const SAVE_DELAY: Duration = Duration::from_millis(500);

enum State {
    Loading,
    Locked,
    Missing,
    Open,
}

/// Whether what is in a note fills the window instead of a column.
pub fn is_wide(cx: &App) -> bool {
    preferences(cx).read(cx).settings().is_on("note_full_width")
}

pub fn note_width(cx: &App) -> DefiniteLength {
    if is_wide(cx) {
        relative(1.)
    } else {
        px(704.).into()
    }
}

struct OpenPage {
    page: Page,
    /// The stored text this one was last made from.
    base: Arc<str>,
    pane: Entity<EditorPane>,
    dirty: bool,
    /// The change that its text shows.
    marks: Option<String>,
    _changes: Subscription,
}

#[derive(Clone, Copy, PartialEq)]
enum Spot {
    /// The active one of the pages.
    Page,
    /// The summary that is not a page yet.
    Summary,
    Meeting,
}

pub enum NoteViewEvent {
    ChooseFolders(Point<Pixels>),
    /// What the note offers in its menu, which the shell adds to.
    More(Vec<MenuItem>, Point<Pixels>),
    /// A file could not be added.
    FileFailed,
    OpenNote(String),
    OpenContact(Contact),
    OpenFolder(String),
}

/// An open note: its title, what the person wrote, and the summaries.
pub struct NoteView {
    id: String,
    library: Entity<Library>,
    state: State,
    pub(super) title: Entity<TextInput>,
    stored_title: String,
    pub(super) sensitive: bool,
    pages: Vec<OpenPage>,
    files: Rc<NoteFiles>,
    active: usize,
    /// There is one once something was recorded or transcribed.
    meeting: Option<(Entity<MeetingView>, Subscription)>,
    summary: Entity<SummaryView>,
    /// What is on screen.
    spot: Spot,
    find: Option<(Entity<FindBar>, Subscription)>,
    summary_anchor: Anchor,
    audio: Entity<MeetingAudio>,
    recording: bool,
    /// And what is said in it is being written.
    heard: bool,
    pub(super) overlays: Entity<Overlays>,
    fresh: bool,
    failed: bool,
    summarizing: bool,
    folders_anchor: Anchor,
    suggested: Entity<SuggestedFolders>,
    /// A time of the meeting to show once it is loaded.
    moment: Option<i64>,
    pub(super) more_anchor: Anchor,
    /// One write or reload of this note at a time.
    turn: Arc<Mutex<()>>,
    save_timer: Task<()>,
    load: Task<()>,
    meeting_load: Task<()>,
    _subscriptions: [Subscription; 5],
}

impl EventEmitter<NoteViewEvent> for NoteView {}

fn open_mention(mention: &Mention, cx: &mut Context<NoteView>) {
    let id = mention.id.clone();
    let contact = |kind| {
        let id = id.clone();
        NoteViewEvent::OpenContact(Contact { kind, id })
    };
    cx.emit(match mention.kind.as_str() {
        "session" => NoteViewEvent::OpenNote(id),
        "human" => contact(ContactKind::Human),
        "organization" => contact(ContactKind::Organization),
        "folder" => NoteViewEvent::OpenFolder(id),
        _ => return,
    });
}

impl NoteView {
    /// `fresh` is for a note that was just made: the title takes the focus.
    pub fn new(
        id: String,
        fresh: bool,
        library: Entity<Library>,
        overlays: Entity<Overlays>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let title = cx.new(|cx| {
            TextInput::new(tr("Untitled"), cx)
                .inline()
                .text_size(px(20.))
                .label(tr("Session title"))
        });
        title.update(cx, |title, _| title.set_editor_keys(true));
        let audio = cx.new(|_| MeetingAudio::new(id.clone(), overlays.clone()));
        let summary = cx.new(|cx| SummaryView::new(id.clone(), overlays.clone(), window, cx));
        let subscriptions = [
            cx.subscribe(&summary, |this, _, event, cx| match event {
                SummaryEvent::Write(ask) => this.write_summary((**ask).clone(), cx),
                SummaryEvent::Undo(edit) => this.undo_edit(edit.clone(), cx),
            }),
            cx.observe_in(&summary, window, |this, _, window, cx| {
                this.follow_summary(window, cx)
            }),
            cx.subscribe_in(&title, window, |this, _, event, window, cx| match event {
                InputEvent::Changed => this.save_soon(cx),
                InputEvent::Submitted => this.focus_text(window, cx),
                InputEvent::Rejected => {}
            }),
            cx.subscribe_in(&library, window, |this, _, event, window, cx| match event {
                LibraryEvent::PagesChanged => {
                    this.reload(window, cx);
                    this.reload_summary(cx);
                }
                LibraryEvent::SettingsChanged => {
                    this.reload_meeting(cx);
                    this.reload_summary(cx);
                }
                LibraryEvent::TranscriptsChanged => {
                    this.reload_meeting(cx);
                    this.reload_summary(cx);
                }
            }),
            cx.observe(&recorder(cx), |this, recorder, cx| {
                let recorder = recorder.read(cx);
                let (recording, heard) = (recorder.holds(&this.id), recorder.hears(&this.id));
                if (this.recording, this.heard) != (recording, heard) {
                    (this.recording, this.heard) = (recording, heard);
                    this.reload_meeting(cx);
                }
                cx.notify();
            }),
        ];
        let recording = recorder(cx).read(cx).holds(&id);
        let heard = recorder(cx).read(cx).hears(&id);
        let suggested =
            cx.new(|cx| SuggestedFolders::new(id.clone(), library.clone(), overlays.clone(), cx));
        let mut view = Self {
            id,
            library,
            suggested,
            state: State::Loading,
            title,
            stored_title: String::new(),
            sensitive: false,
            pages: Vec::new(),
            files: Rc::default(),
            active: 0,
            meeting: None,
            summary,
            spot: Spot::Page,
            find: None,
            summary_anchor: Anchor::default(),
            audio,
            recording,
            heard,
            overlays,
            fresh,
            failed: false,
            summarizing: false,
            folders_anchor: Anchor::default(),
            moment: None,
            more_anchor: Anchor::default(),
            turn: Arc::default(),
            save_timer: Task::ready(()),
            load: Task::ready(()),
            meeting_load: Task::ready(()),
            _subscriptions: subscriptions,
        };
        view.reload(window, cx);
        view
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    /// The summary on screen.
    pub fn summary(&self) -> Option<&Page> {
        let open = self.pages.get(self.active)?;
        let shown = self.spot == Spot::Page && open.page.kind == PageKind::Summary;
        shown.then_some(&open.page)
    }

    /// Shows what was said at a time of the meeting, once the note is open.
    pub fn show_moment(&mut self, ms: i64, cx: &mut Context<Self>) {
        self.moment = Some(ms);
        self.follow_moment(cx);
    }

    /// The bar of the chosen turns takes the bottom of the note.
    pub(super) fn chooses(&self, cx: &App) -> bool {
        let meeting = self.meeting.as_ref();
        self.spot == Spot::Meeting && meeting.is_some_and(|(meeting, _)| meeting.read(cx).chooses())
    }

    fn follow_moment(&mut self, cx: &mut Context<Self>) {
        let Some((meeting, _)) = &self.meeting else {
            return;
        };
        let Some(ms) = self.moment.take() else { return };
        self.spot = Spot::Meeting;
        meeting.update(cx, |meeting, cx| meeting.show_moment(ms, cx));
        cx.notify();
    }

    #[cfg(test)]
    pub(super) fn text(&self, cx: &gpui::App) -> Option<Arc<str>> {
        self.pages.get(self.active)?.pane.read(cx).body()
    }

    pub(super) fn title_text(&self, cx: &App) -> String {
        self.title.read(cx).buffer.text.clone()
    }

    #[cfg(test)]
    pub fn marked_changes(&self, cx: &gpui::App) -> Vec<String> {
        let open = self.pages.get(self.active);
        open.map_or_else(Vec::new, |open| open.pane.read(cx).marked_changes())
    }

    /// The name of one of its pages.
    pub fn title_of(&self, page: &str) -> Option<SharedString> {
        let open = self.pages.iter().find(|open| open.page.id == page)?;
        let title = open.page.title.trim();
        (!title.is_empty()).then(|| title.to_owned().into())
    }

    /// The page with the summary: the one on screen, or the first.
    pub(super) fn summary_page(&self) -> Option<String> {
        let is_summary = |open: &&OpenPage| open.page.kind == PageKind::Summary;
        self.pages
            .get(self.active)
            .filter(is_summary)
            .or_else(|| self.pages.iter().find(is_summary))
            .map(|open| open.page.id.clone())
    }

    pub(super) fn meeting_view(&self) -> Option<&Entity<MeetingView>> {
        self.meeting.as_ref().map(|(meeting, _)| meeting)
    }

    #[cfg(test)]
    pub(super) fn meeting(&self) -> Option<&Entity<MeetingView>> {
        self.meeting.as_ref().map(|(meeting, _)| meeting)
    }

    #[cfg(test)]
    pub(super) fn find_bar(&self) -> Option<Entity<FindBar>> {
        self.find.as_ref().map(|(bar, _)| bar.clone())
    }

    pub fn failed(&self) -> bool {
        self.failed
    }

    fn focus_text(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(open) = self.pages.get(self.active) {
            open.pane
                .update(cx, |pane, cx| pane.focus_at_start(window, cx));
        }
    }

    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let turn = self.turn.clone();
        let id = self.id.clone();
        let revealed = cx.global::<Locks>().is_revealed(&id);
        self.load = cx.spawn_in(window, async move |this, cx| {
            let _turn = turn.lock().await;
            let Ok(load) = cx.update(|_, cx| {
                let store = cx.global::<Store>();
                let files = store.files();
                store.spawn(move |db| async move {
                    let note = store::load_note(&db, &id, revealed).await?;
                    let has_files = note
                        .pages
                        .iter()
                        .flatten()
                        .any(|page| page.body.contains("\"attachmentId\""));
                    let listed = if has_files {
                        store::load_files(&files, &id).unwrap_or_else(|error| {
                            tracing::warn!(%error, "could not list the files of a note");
                            NoteFiles::default()
                        })
                    } else {
                        NoteFiles::default()
                    };
                    anyhow::Ok((note, listed))
                })
            }) else {
                return;
            };
            let Ok(note) = load.await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| match note {
                Ok((note, files)) => {
                    this.show(note, window, cx);
                    this.show_files(files, cx);
                }
                Err(error) => {
                    tracing::error!(%error, "could not open a note");
                    if !this.unsaved(cx) {
                        this.state = State::Missing;
                        cx.notify();
                    }
                }
            });
        });
    }

    fn show(&mut self, note: NoteText, window: &mut Window, cx: &mut Context<Self>) {
        if self.title.read(cx).buffer.text == self.stored_title {
            if note.title != self.stored_title {
                self.title
                    .update(cx, |title, cx| title.set_text(note.title.clone(), cx));
            }
            self.stored_title = note.title;
        }
        self.sensitive = note.sensitive;
        let Some(pages) = note.pages else {
            if self.pages.iter().any(|open| open.dirty) {
                // Locked elsewhere while writing: the text is stored first, and
                // storing it comes back here.
                self.save(cx).detach();
                return;
            }
            self.state = State::Locked;
            self.pages.clear();
            self.meeting = None;
            self.spot = Spot::Page;
            self.meeting_load = Task::ready(());
            cx.notify();
            return;
        };
        let active = self.pages.get(self.active).map(|open| open.page.id.clone());
        let mut before = std::mem::take(&mut self.pages);
        for page in pages {
            if let Some(index) = before.iter().position(|open| open.page.id == page.id) {
                let mut open = before.swap_remove(index);
                if !open.dirty && *open.base != *page.body && !open.pane.read(cx).composing() {
                    open.base = page.body.clone();
                    open.pane
                        .update(cx, |pane, cx| pane.set_body(page.body.clone(), cx));
                }
                open.page = page;
                self.pages.push(open);
            } else if page.kind == PageKind::Note || page.has_text(&self.stored_title) {
                let pane = cx.new(|cx| {
                    let pane = EditorPane::new(page.body.clone(), window, cx);
                    if page.kind == PageKind::Note {
                        pane.with_web_pictures()
                    } else {
                        pane
                    }
                });
                let id = self.id.clone();
                let suggestions = Rc::new(move |asked: Suggest, cx: &mut App| {
                    let id = id.clone();
                    let find = cx.global::<Store>().spawn(move |db| async move {
                        match asked {
                            Suggest::Mentions(query) => {
                                store::suggest_mentions(&db, &query, &id).await
                            }
                            Suggest::Tags(query) => store::suggest_tags(&db, &query).await,
                        }
                    });
                    cx.spawn(async move |_| match find.await {
                        Ok(Ok(found)) => found,
                        _ => Vec::new(),
                    })
                });
                pane.update(cx, |pane, _| pane.set_suggestions(suggestions));
                if page.kind == PageKind::Note {
                    let (id, overlays) = (self.id.clone(), self.overlays.clone());
                    let captures = cx.new(|cx| MeetingCaptures::new(id, overlays, cx));
                    pane.update(cx, |pane, cx| pane.set_footer(captures, cx));
                }
                let changes =
                    cx.subscribe_in(&pane, window, |this, pane, event, window, cx| match event {
                        EditorEvent::Changed => {
                            for open in &mut this.pages {
                                open.dirty |= open.pane == *pane;
                            }
                            this.save_soon(cx);
                            this.search(cx);
                        }
                        EditorEvent::OpenLink(url) => cx.open_url(url),
                        EditorEvent::OpenMention(mention) => open_mention(mention, cx),
                        EditorEvent::OpenSource { note, ms } => this.open_source(*note, *ms, cx),
                        EditorEvent::Tagged(tag) => this.file_by_tag(tag.clone(), cx),
                        EditorEvent::OpenTag(tag) => this.open_tag(tag.clone(), cx),
                        EditorEvent::AddFiles(files) => {
                            this.add_files(pane.clone(), files.clone(), window, cx);
                        }
                    });
                self.pages.push(OpenPage {
                    base: page.body.clone(),
                    page,
                    pane,
                    dirty: false,
                    marks: None,
                    _changes: changes,
                });
            }
        }
        // A text that was deleted elsewhere stays while it has unsaved changes.
        self.pages
            .extend(before.into_iter().filter(|open| open.dirty));
        self.active = match active {
            Some(id) => self.pages.iter().position(|open| open.page.id == id),
            None => self
                .pages
                .iter()
                .position(|open| open.page.kind == PageKind::Summary),
        }
        .unwrap_or(0);
        if self.spot == Spot::Summary
            && let Some(index) = self
                .pages
                .iter()
                .position(|open| open.page.kind == PageKind::Summary)
        {
            (self.spot, self.active) = (Spot::Page, index);
        }
        if !matches!(self.state, State::Open) {
            self.state = State::Open;
            self.reload_meeting(cx);
            self.reload_summary(cx);
        }
        self.mark_changes(cx);
        if std::mem::take(&mut self.fresh) {
            let title = self.title.focus_handle(cx);
            self.overlays
                .update(cx, |overlays, cx| overlays.focus_below(title, window, cx));
        }
        cx.notify();
    }

    fn reload_meeting(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.state, State::Open) {
            return;
        }
        let revealed = cx.global::<Locks>().is_revealed(&self.id);
        let (store, id) = (cx.global::<Store>(), self.id.clone());
        let files = store.files();
        let load = store.spawn(move |db| async move {
            let transcript = store::load_transcript(&db, &id, revealed, language()).await?;
            anyhow::Ok((transcript, store::recording(&files, &id)?))
        });
        self.meeting_load = cx.spawn(async move |this, cx| {
            let (transcript, recording) = match load.await {
                Ok(Ok(meeting)) => meeting,
                Ok(Err(error)) => {
                    tracing::error!(%error, "could not load a transcript");
                    return;
                }
                Err(_) => return,
            };
            let _ = this.update(cx, |this, cx| {
                // The file is being written.
                let recording = recording.filter(|_| !this.recording);
                let empty = transcript.turns.is_empty() && transcript.versions.is_empty();
                if empty && recording.is_none() && !this.heard {
                    this.meeting = None;
                    if this.spot == Spot::Meeting {
                        this.spot = Spot::Page;
                    }
                } else {
                    this.show_meeting(transcript, recording, cx);
                }
                cx.notify();
            });
        });
    }

    fn reload_summary(&self, cx: &mut Context<Self>) {
        if matches!(self.state, State::Open) {
            self.summary.update(cx, |summary, cx| summary.reload(cx));
        }
    }

    /// A summary that is written again starts from what is on screen now.
    fn write_summary(&mut self, ask: Ask, cx: &mut Context<Self>) {
        let (saved, note) = (self.save(cx), self.id.clone());
        cx.spawn(async move |_, cx| {
            if saved.await {
                cx.update(|cx| {
                    summarizer(cx).update(cx, |summarizer, cx| summarizer.start(note, ask, cx));
                });
            }
        })
        .detach();
    }

    fn undo_edit(&mut self, edit: String, cx: &mut Context<Self>) {
        let (saved, overlays) = (self.save(cx), self.overlays.clone());
        cx.spawn(async move |_, cx| {
            if saved.await {
                cx.update(|cx| undo_edit(edit, &overlays, cx));
            }
        })
        .detach();
    }

    /// Whether the summary has a tab of its own, because it is not a page yet.
    fn has_summary_tab(&self, cx: &gpui::App) -> bool {
        let summary = self.summary.read(cx);
        let is_page = |id: &str| self.pages.iter().any(|open| open.page.id == id);
        match summary.page(cx) {
            Some(page) => !is_page(&page),
            None => {
                let none = self
                    .pages
                    .iter()
                    .all(|open| open.page.kind == PageKind::Note);
                none && !self.recording && summary.has_something(cx)
            }
        }
    }

    /// Marks in each summary what the assistant changed.
    fn mark_changes(&mut self, cx: &mut Context<Self>) {
        for open in &mut self.pages {
            let change = self.summary.read(cx).change_of(&open.page.id);
            if change.map(|change| &change.id) == open.marks.as_ref() {
                continue;
            }
            open.marks = change.map(|change| change.id.clone());
            let change = change.map(|it| (it.before.as_str().into(), it.after.as_str().into()));
            open.pane
                .update(cx, |pane, cx| pane.show_changes(change, cx));
        }
    }

    /// Shows a summary that begins, unless the person is writing in the note.
    fn follow_summary(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The page is known once a model was found and there is enough to say.
        let summary = self.summary.read(cx);
        let page = summary.at_work(cx).then(|| summary.page(cx)).flatten();
        self.mark_changes(cx);
        if page.is_some() != self.summarizing {
            self.summarizing = page.is_some();
            let writing = self.title.focus_handle(cx).is_focused(window)
                || self.spot == Spot::Page && self.focus_handle(cx).is_focused(window);
            if let Some(page) = page.filter(|_| !writing) {
                match self.pages.iter().position(|open| open.page.id == page) {
                    Some(index) => (self.spot, self.active) = (Spot::Page, index),
                    None => self.spot = Spot::Summary,
                }
            }
        }
        if self.spot == Spot::Summary && !self.has_summary_tab(cx) {
            let written = self
                .pages
                .iter()
                .position(|open| open.page.kind == PageKind::Summary);
            (self.spot, self.active) = (Spot::Page, written.unwrap_or(0));
        }
        cx.notify();
    }

    fn show_meeting(
        &mut self,
        transcript: Transcript,
        recording: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let (id, overlays) = (self.id.clone(), self.overlays.clone());
        let (meeting, _) = self.meeting.get_or_insert_with(|| {
            let meeting = cx.new(|cx| MeetingView::new(id, overlays, cx));
            let events = cx.subscribe(&meeting, |this, _, event, cx| match event {
                MeetingEvent::RecordingChanged => this.reload_meeting(cx),
            });
            (meeting, events)
        });
        meeting.update(cx, |meeting, cx| meeting.show(transcript, recording, cx));
        self.follow_moment(cx);
        self.search(cx);
    }

    fn open_find(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.state, State::Open) {
            return;
        }
        if self.find.is_some() && !replace {
            self.close_find(window, cx);
            return;
        }
        if self.find.is_none() {
            let bar = cx.new(FindBar::new);
            let events = cx.subscribe_in(&bar, window, |this, _, event, window, cx| match event {
                FindEvent::Changed => this.search(cx),
                FindEvent::Replace { with, all } => this.replace_found(with, *all, cx),
                FindEvent::Closed => this.close_find(window, cx),
            });
            window.focus(&bar.focus_handle(cx), cx);
            self.find = Some((bar, events));
        }
        self.search(cx);
        if let Some((bar, _)) = self.find.as_ref().filter(|_| replace) {
            bar.update(cx, |bar, cx| bar.toggle_replace(window, cx));
        }
        cx.notify();
    }

    fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find = None;
        if let Some((meeting, _)) = &self.meeting {
            meeting.update(cx, |meeting, cx| meeting.find(Query::default(), 0, cx));
        }
        for open in &self.pages {
            open.pane
                .update(cx, |pane, cx| pane.find(Query::default(), 0, cx));
        }
        window.focus(&self.focus_handle(cx), cx);
        cx.notify();
    }

    /// The text on screen, when it isn't what was said or the summary being made.
    fn shown_page(&self) -> Option<&OpenPage> {
        let page = self.spot == Spot::Page && matches!(self.state, State::Open);
        self.pages.get(self.active).filter(|_| page)
    }

    fn replace_found(&mut self, with: &str, all: bool, cx: &mut Context<Self>) {
        if let Some(open) = self.shown_page() {
            open.pane
                .update(cx, |pane, cx| pane.replace_found(with, all, cx));
        }
    }

    /// Goes to where a sentence of the summary comes from.
    fn open_source(&mut self, note: bool, ms: Option<i64>, cx: &mut Context<Self>) {
        if note {
            let own = (self.pages.iter()).position(|open| open.page.kind == PageKind::Note);
            (self.spot, self.active) = (Spot::Page, own.unwrap_or(self.active));
        } else if let Some((meeting, _)) = &self.meeting {
            self.spot = Spot::Meeting;
            if let Some(ms) = ms {
                meeting.update(cx, |meeting, cx| meeting.jump(ms, cx));
            }
        }
        self.search(cx);
        cx.notify();
    }

    fn file_by_tag(&self, tag: String, cx: &mut Context<Self>) {
        let id = self.id.clone();
        let work = cx
            .global::<Store>()
            .spawn(move |db| async move { store::file_by_tag(&db, &id, &tag).await });
        self.overlays.update(cx, |overlays, cx| {
            overlays.watch(work, tr("Could not put the note in the folder."), cx);
        });
    }

    fn open_tag(&self, tag: String, cx: &mut Context<Self>) {
        let find = cx
            .global::<Store>()
            .spawn(move |db| async move { store::folder_of_tag(&db, &tag).await });
        cx.spawn(async move |this, cx| {
            let folder = find.await.ok().and_then(Result::ok).flatten();
            let _ = this.update(cx, |this, cx| match folder {
                Some(path) => cx.emit(NoteViewEvent::OpenFolder(path)),
                None => this.overlays.update(cx, |overlays, cx| {
                    overlays.say(tr("This folder no longer exists."), None, cx);
                }),
            });
        })
        .detach();
    }

    /// Looks again for what the bar says in what is on screen.
    fn search(&mut self, cx: &mut Context<Self>) {
        let Some((bar, _)) = &self.find else {
            return;
        };
        let (query, at) = (bar.read(cx).query(cx), bar.read(cx).at());
        let page = self.shown_page().map(|open| open.pane.clone());
        let writes = page.is_some();
        let total = match (&self.meeting, page) {
            (_, Some(page)) => page.update(cx, |page, cx| page.find(query, at, cx)),
            (Some((meeting, _)), None) if self.spot == Spot::Meeting => {
                meeting.update(cx, |meeting, cx| meeting.find(query, at, cx))
            }
            _ => 0,
        };
        bar.update(cx, |bar, cx| {
            bar.set_writes(writes, cx);
            bar.found(total, cx);
        });
    }

    fn show_files(&mut self, files: NoteFiles, cx: &mut Context<Self>) {
        self.files = Rc::new(files);
        for open in &self.pages {
            open.pane
                .update(cx, |pane, cx| pane.set_files(self.files.clone(), cx));
        }
    }

    /// The one with sound becomes the recording of the note, which asks first when
    /// it has one. While the note is recorded or transcribed, it is another note.
    fn take_recording(
        &self,
        files: Vec<NewFile>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<NewFile> {
        let is_one = |file: &NewFile| matches!(file, NewFile::Stored(path) if is_recording(path));
        if files.iter().filter(|file| is_one(file)).count() != 1 {
            return files;
        }
        let (sound, rest): (Vec<_>, Vec<_>) = files.into_iter().partition(is_one);
        let Some(NewFile::Stored(path)) = sound.into_iter().next() else {
            return rest;
        };
        let busy = recorder(cx).read(cx).holds(&self.id)
            || transcriber(cx).read(cx).progress(&self.id).is_some();
        let has_one = (self.meeting_view()).is_some_and(|view| view.read(cx).has_recording());
        if busy {
            importer(cx).update(cx, |importer, cx| importer.import(vec![path], None, cx));
        } else if has_one {
            self.ask_replace(path, window, cx);
        } else {
            add_recording(self.id.clone(), path, SpeechChoice::default(), cx);
        }
        rest
    }

    fn ask_replace(&self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let note = self.id.clone();
        let run = move |_: String, _: &mut Window, cx: &mut App| {
            add_recording(note.clone(), path.clone(), SpeechChoice::default(), cx);
            Task::ready(Ok(()))
        };
        let dialog = cx.new(|cx| {
            Dialog::new(
                tr("Replace the recording of this note?"),
                tr(
                    "The file takes its place and is transcribed. The recording it has now is deleted.",
                ),
                tr("Replace"),
                Rc::new(run),
                cx,
            )
            .danger()
        });
        self.overlays
            .update(cx, |overlays, cx| overlays.open_dialog(dialog, window, cx));
    }

    /// Copies the files into the note's folder and shows them where the caret is
    /// then. The note stays alive until that is stored.
    fn add_files(
        &self,
        pane: Entity<EditorPane>,
        files: Vec<NewFile>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let files = self.take_recording(files, window, cx);
        if files.is_empty() {
            return;
        }
        let store = cx.global::<Store>();
        let (disk, note) = (store.files(), self.id.clone());
        let work = store.spawn(move |db| async move {
            let mut added = Vec::new();
            let mut failed = false;
            for file in files {
                match store::add_file(&db, &disk, &note, file).await {
                    Ok(file) => added.push(file),
                    Err(error) => {
                        tracing::error!(%error, "could not add a file to a note");
                        failed = true;
                    }
                }
            }
            (added, failed)
        });
        let this = cx.entity();
        cx.spawn(async move |_, cx| {
            let (added, failed) = work.await.unwrap_or((Vec::new(), true));
            let saved = this.update(cx, |this, cx| {
                if failed {
                    cx.emit(NoteViewEvent::FileFailed);
                }
                let mut files = (*this.files).clone();
                files.extend(
                    added
                        .iter()
                        .map(|file| (file.id.clone(), file.path.clone())),
                );
                this.show_files(files, cx);
                pane.update(cx, |pane, cx| pane.insert_files(&added, cx));
                (!added.is_empty()).then(|| this.save(cx))
            });
            if let Some(saved) = saved {
                saved.await;
            }
        })
        .detach();
    }

    fn save_soon(&mut self, cx: &mut Context<Self>) {
        self.save_timer = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_DELAY).await;
            let _ = this.update(cx, |this, cx| this.save(cx).detach());
        });
    }

    pub fn unsaved(&self, cx: &gpui::App) -> bool {
        self.pages.iter().any(|open| open.dirty)
            || self.title.read(cx).buffer.text != self.stored_title
            || self
                .meeting
                .as_ref()
                .is_some_and(|(meeting, _)| meeting.read(cx).unsaved(cx))
    }

    /// Writes what changed. Says whether everything is stored. The note stays
    /// alive until then, also when it is no longer on screen.
    pub fn save(&mut self, cx: &mut Context<Self>) -> Task<bool> {
        self.save_timer = Task::ready(());
        let turn = self.turn.clone();
        let this = cx.entity();
        cx.spawn(async move |_, cx| {
            let _turn = turn.lock().await;
            let mut saved = true;
            let rename = this.update(cx, |this, cx| this.start_rename(cx));
            if let Some((title, work)) = rename {
                let stored = done(work.await);
                saved &= stored.is_some();
                this.update(cx, |this, _| {
                    if stored.is_some() {
                        this.stored_title = title;
                    }
                });
            }
            let corrected = this.update(cx, |this, cx| {
                let (meeting, _) = this.meeting.as_ref()?;
                Some(meeting.update(cx, |meeting, cx| meeting.store_edits(cx)))
            });
            if let Some(corrected) = corrected {
                saved &= corrected.await;
            }
            let ids: Vec<String> = this.update(cx, |this, _| {
                let dirty = this.pages.iter().filter(|open| open.dirty);
                dirty.map(|open| open.page.id.clone()).collect()
            });
            for id in ids {
                let started = this.update(cx, |this, cx| {
                    let open = this.pages.iter_mut().find(|open| open.page.id == id)?;
                    let body = open.pane.read(cx).body()?;
                    open.dirty = false;
                    Some((body.clone(), open.start_save(body, cx)))
                });
                let Some((sent, work)) = started else {
                    saved = false;
                    continue;
                };
                let stored = done(work.await);
                saved &= stored.is_some();
                this.update(cx, |this, cx| {
                    let Some(open) = this.pages.iter_mut().find(|open| open.page.id == id) else {
                        return;
                    };
                    match stored {
                        Some(stored) => open.stored(sent, stored, cx),
                        None => open.dirty = true,
                    }
                });
            }
            this.update(cx, |this, cx| {
                this.failed = !saved;
                if saved && this.unsaved(cx) {
                    this.save_soon(cx);
                }
                cx.notify();
            });
            saved
        })
    }

    fn start_rename(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<(String, JoinHandle<anyhow::Result<()>>)> {
        let title = self.title.read(cx).buffer.text.clone();
        if title == self.stored_title {
            return None;
        }
        let (id, name) = (self.id.clone(), title.clone());
        let work = cx
            .global::<Store>()
            .spawn(|db| async move { store::rename_note(&db, &id, &name).await });
        Some((title, work))
    }

    /// The writes left to do when the app is told to quit, where nothing can be
    /// asked and the interface no longer runs.
    pub fn last_writes(&mut self, cx: &mut Context<Self>) -> Vec<JoinHandle<bool>> {
        let mut writes = Vec::new();
        if let Some((_, work)) = self.start_rename(cx) {
            let work = cx
                .global::<Store>()
                .spawn(|_| async move { done(work.await).is_some() });
            writes.push(work);
        }
        if let Some((meeting, _)) = &self.meeting {
            writes.extend(meeting.update(cx, |meeting, cx| meeting.last_writes(cx)));
        }
        for open in self.pages.iter_mut().filter(|open| open.dirty) {
            if let Some(body) = open.pane.read(cx).body() {
                open.dirty = false;
                let work = open.start_save(body, cx);
                writes.push(
                    cx.global::<Store>()
                        .spawn(|_| async move { done(work.await).is_some() }),
                );
            }
        }
        writes
    }

    fn render_lock(&self, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let locks = cx.global::<Locks>();
        let (hint, asking) = (
            if !locks.available() {
                tr(
                    "Librelog can't confirm on this computer that it's you, so this note stays locked.",
                )
            } else {
                lock_screen::hint()
            },
            locks.asking(),
        );
        let title = match self.stored_title.trim() {
            "" => tr("Note is Locked"),
            title => title.to_owned().into(),
        };
        let label = if asking {
            tr("Authenticating…")
        } else {
            tr("View Note")
        };
        empty_state("LockPasswordIcon", title, Some(hint), window).when(locks.available(), |view| {
            view.child(
                primary_button("note-reveal", label, window)
                    .debug_selector(|| "note-reveal".into())
                    .mt_4()
                    .on_click(cx.listener(|this, _, window, cx| this.reveal(window, cx))),
            )
        })
    }

    fn reveal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let revealed = lock::reveal(self.id.clone(), cx);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let revealed = revealed.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if revealed {
                    this.reload(window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Where the note is, which opens the list to change it.
    fn render_folders(
        &self,
        folders: &[String],
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = theme(window);
        let label = if folders.is_empty() {
            tr("Add folder")
        } else {
            folders
                .iter()
                .map(|path| path.replace('/', " / "))
                .collect::<Vec<_>>()
                .join(", ")
                .into()
        };
        div().min_w_0().flex().child(
            div()
                .id("note-folders")
                .a11y_button(label.clone())
                .relative()
                .min_w_0()
                .h_6()
                .px(px(6.))
                .ml(px(-6.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(radius::SM)
                .text_size(TEXT_XS)
                .text_color(colors.text_muted)
                .cursor_pointer()
                .hover(|view| view.bg(colors.overlay_hover).text_color(colors.text_base))
                .on_click(cx.listener(|this, _, _, cx| {
                    cx.emit(NoteViewEvent::ChooseFolders(this.folders_anchor.below()));
                }))
                .child(icon("Folder01Icon", px(13.), colors.icon_muted))
                .child(div().min_w_0().truncate().child(label))
                .child(self.folders_anchor.track()),
        )
    }

    fn open_summary_menu(&self, window: &mut Window, cx: &mut Context<Self>) {
        let (page, position) = (
            self.pages[self.active].page.id.clone(),
            self.summary_anchor.below(),
        );
        self.summary.update(cx, |summary, cx| {
            summary.open_menu(page, position, window, cx);
        });
    }

    /// Whether what happens to the summary takes the place of the open page.
    fn covers(&self, open: &OpenPage, cx: &gpui::App) -> bool {
        self.summary.read(cx).page(cx).as_deref() == Some(open.page.id.as_str())
    }

    fn render_tabs(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mut tabs: Vec<_> = self
            .pages
            .iter()
            .enumerate()
            .map(|(index, open)| {
                let label = match open.page.kind {
                    PageKind::Note => tr("Memos"),
                    PageKind::Summary if open.page.title.trim().is_empty() => tr("Summary"),
                    PageKind::Summary if open.page.title == "Summary" => tr("Summary"),
                    PageKind::Summary => open.page.title.clone().into(),
                };
                let selected = self.spot == Spot::Page && index == self.active;
                let menu = selected && open.page.kind == PageKind::Summary;
                tab(("page", index), label, selected, window)
                    .when(!selected && open.page.kind == PageKind::Summary, |view| {
                        view.debug_selector(|| "page-summary".into())
                    })
                    .when(menu, |view| {
                        view.debug_selector(|| "summary-menu".into())
                            .relative()
                            .gap_1()
                            .child(icon("ArrowDown01Icon", px(12.), theme(window).icon_muted))
                            .child(self.summary_anchor.track())
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if menu {
                            this.open_summary_menu(window, cx);
                            return;
                        }
                        this.active = index;
                        this.spot = Spot::Page;
                        this.search(cx);
                        cx.notify();
                    }))
            })
            .collect();
        if self.has_summary_tab(cx) {
            let summary = tab("summary", tr("Summary"), self.spot == Spot::Summary, window)
                .debug_selector(|| "summary".into())
                .on_click(cx.listener(|this, _, window, cx| {
                    this.spot = Spot::Summary;
                    this.search(cx);
                    window.focus(&this.focus_handle(cx), cx);
                    cx.notify();
                }));
            tabs.push(summary);
        }
        if let Some((meeting, _)) = &self.meeting {
            let (selected, meeting) = (self.spot == Spot::Meeting, meeting.read(cx));
            let (edits, editing) = (selected && meeting.can_edit(cx), meeting.editing());
            let transcript = tab("transcript", tr("Transcript"), selected, window)
                .debug_selector(|| "transcript".into())
                .when(edits, |view| {
                    let sign = if editing {
                        "CheckmarkCircle02Icon"
                    } else {
                        "PencilEdit01Icon"
                    };
                    view.aria_toggled(toggled(editing)).gap_1().child(icon(
                        sign,
                        px(14.),
                        theme(window).icon_muted,
                    ))
                })
                .when(selected, |view| {
                    view.on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|this, event: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            if let Some((meeting, _)) = &this.meeting {
                                meeting.update(cx, |meeting, cx| {
                                    meeting.open_menu(event.position, window, cx);
                                });
                            }
                        }),
                    )
                })
                .on_click(cx.listener(|this, _, window, cx| {
                    if this.spot == Spot::Meeting {
                        if let Some((meeting, _)) = &this.meeting {
                            meeting.update(cx, |meeting, cx| meeting.toggle_editing(cx));
                        }
                        window.focus(&this.focus_handle(cx), cx);
                        cx.notify();
                        return;
                    }
                    this.spot = Spot::Meeting;
                    this.search(cx);
                    window.focus(&this.focus_handle(cx), cx);
                    cx.notify();
                }));
            tabs.push(transcript);
        }
        div()
            .id("pages")
            .a11y_group(gpui::Role::TabList, tr("Notes"))
            .flex()
            .gap_1()
            .children(tabs)
    }
}

fn tab(
    id: impl Into<ElementId>,
    label: SharedString,
    selected: bool,
    window: &Window,
) -> Stateful<gpui::Div> {
    let colors = theme(window);
    div()
        .id(id)
        .a11y_tab(label.clone(), selected)
        .h_6()
        .px_2()
        .max_w(px(200.))
        .flex()
        .items_center()
        .rounded(radius::SM)
        .border(px(0.5))
        .text_size(TEXT_XS)
        .font_weight(MEDIUM)
        .cursor_pointer()
        .map(|view| {
            if selected {
                view.bg(colors.bg_button_neutral)
                    .border_color(colors.border_strong)
                    .text_color(colors.text_base)
            } else {
                view.border_color(gpui::transparent_black())
                    .text_color(colors.text_muted)
                    .hover(|view| view.text_color(colors.text_base))
            }
        })
        .child(div().truncate().child(label))
}

impl OpenPage {
    fn start_save(&self, body: Arc<str>, cx: &gpui::App) -> JoinHandle<anyhow::Result<Arc<str>>> {
        let page = Page {
            body,
            ..self.page.clone()
        };
        let base = self.base.clone();
        cx.global::<Store>()
            .spawn(|db| async move { store::save_page(&db, page, base).await })
    }

    /// `stored` holds `sent` and whatever else was written to the note.
    fn stored(&mut self, sent: Arc<str>, stored: Arc<str>, cx: &mut Context<NoteView>) {
        if stored == sent {
            self.base = sent;
            return;
        }
        if self.pane.read(cx).composing() {
            // Replacing the text would end the composition: the next save merges.
            self.base = sent;
            self.dirty = true;
            return;
        }
        let current = self.pane.read(cx).body();
        let next = match current {
            Some(current) if current != sent => {
                self.dirty = true;
                match store::merged(&sent, &current, &stored) {
                    Ok(next) => next,
                    Err(error) => {
                        tracing::error!(%error, "could not merge a note");
                        self.base = sent;
                        return;
                    }
                }
            }
            _ => stored.clone(),
        };
        self.base = stored;
        self.pane.update(cx, |pane, cx| pane.set_body(next, cx));
    }
}

fn done<T>(outcome: Result<anyhow::Result<T>, tokio::task::JoinError>) -> Option<T> {
    match outcome {
        Ok(Ok(value)) => Some(value),
        Ok(Err(error)) => {
            tracing::error!(%error, "could not save a note");
            None
        }
        Err(error) => {
            tracing::error!(%error, "saving a note stopped");
            None
        }
    }
}

impl Render for NoteView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        let wide = is_wide(cx);
        for open in &self.pages {
            open.pane.update(cx, |pane, _| pane.set_wide(wide));
        }
        let folders = self
            .library
            .read(cx)
            .contents()
            .notes
            .iter()
            .find(|note| note.id == self.id)
            .map(|note| note.folders.clone())
            .unwrap_or_default();
        let page = div().size_full().flex().flex_col();
        match self.state {
            State::Loading => return page,
            State::Missing => {
                return page.justify_center().child(empty_state(
                    "NoteIcon",
                    tr("Could not open the note."),
                    None,
                    window,
                ));
            }
            State::Locked => {
                return page.justify_center().child(self.render_lock(window, cx));
            }
            State::Open => {}
        }
        page.on_action(cx.listener(|this, _: &Find, window, cx| {
            this.open_find(false, window, cx);
        }))
        .on_action(cx.listener(|this, _: &Replace, window, cx| {
            this.open_find(true, window, cx);
        }))
        .child(
            div()
                .h_12()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap_2()
                .px_4()
                .child(self.render_tabs(window, cx))
                .child(div().flex_1())
                .when(self.failed, |view| {
                    let text = tr("Could not save the note. What you wrote is still here.");
                    view.child(
                        div()
                            .id("save-failed")
                            .a11y_status(text.clone(), true)
                            .truncate()
                            .text_size(TEXT)
                            .text_color(colors.danger)
                            .child(text),
                    )
                    .child(
                        div()
                            .id("save-again")
                            .a11y_button(tr("Try again"))
                            .flex_shrink_0()
                            .text_size(TEXT)
                            .font_weight(MEDIUM)
                            .underline()
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| this.save(cx).detach()))
                            .child(tr("Try again")),
                    )
                })
                .child(self.audio.clone())
                .child(record::controls(&self.id, &self.overlays, window, cx))
                .child(
                    icon_button("note-more", tr("More"), "MoreHorizontalIcon", window)
                        .relative()
                        .child(self.more_anchor.track())
                        .on_click(cx.listener(|this, _, _, cx| this.open_more(cx))),
                ),
        )
        .children(self.find.as_ref().map(|(bar, _)| {
            div()
                .flex()
                .justify_center()
                .px_6()
                .child(div().w_full().max_w(note_width(cx)).child(bar.clone()))
        }))
        .child(
            div().flex().justify_center().px_6().pt_6().pb_4().child(
                div()
                    .w_full()
                    .max_w(note_width(cx))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(self.render_folders(&folders, window, cx))
                    .child(self.suggested.clone())
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .line_height(px(28.))
                            .child(self.title.clone()),
                    ),
            ),
        )
        .child(div().flex_1().min_h_0().map(|view| {
            match (&self.meeting, self.pages.get(self.active)) {
                (Some((meeting, _)), _) if self.spot == Spot::Meeting => {
                    view.child(meeting.clone())
                }
                _ if self.spot == Spot::Summary => view.child(self.summary.clone()),
                (_, Some(open)) if self.covers(open, cx) => view.child(self.summary.clone()),
                (_, Some(open)) => {
                    let banners = self
                        .summary
                        .update(cx, |summary, cx| summary.banners(&open.page.id, window, cx));
                    view.flex()
                        .flex_col()
                        .children(banners.map(|view| view.flex_shrink_0()))
                        .child(div().flex_1().min_h_0().child(open.pane.clone()))
                }
                _ => view,
            }
        }))
    }
}

impl Focusable for NoteView {
    fn focus_handle(&self, cx: &gpui::App) -> gpui::FocusHandle {
        if let Some((meeting, _)) = self.meeting.as_ref().filter(|_| self.spot == Spot::Meeting) {
            return meeting.focus_handle(cx);
        }
        match self.pages.get(self.active) {
            _ if self.spot == Spot::Summary => self.summary.focus_handle(cx),
            Some(open) => open.pane.focus_handle(cx),
            None => self.title.focus_handle(cx),
        }
    }
}
