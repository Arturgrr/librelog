mod commands;

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    rc::Rc,
};

use gpui::{
    AnyElement, App, ClipboardItem, Context, DismissEvent, DragMoveEvent, Entity, ExternalPaths,
    Focusable as _, KeyBinding, MouseButton, MouseDownEvent, Render, SharedString, Subscription,
    Task, Window, actions, div, prelude::*, px, svg,
};

use super::{
    automations::{AutomationsView, AutomationsViewEvent},
    captures::CapturesView,
    changelog::{self, Changelog},
    chat::{ChatEvent, ChatView, Looking, Mode, undo_edit},
    coding_agent::{self, CodingAgentPage},
    contacts::{ContactsEvent, ContactsView},
    dialog::Dialog,
    dictations::{DictationsEvent, DictationsView},
    find::{Find, Replace},
    folder_page::{FolderPage, FolderPageEvent},
    folders::{Dragged, FolderDrag, NoteDrag},
    insights::InsightsPage,
    list_column::open_lists,
    lock_screen::lock_screen,
    note::{NoteView, NoteViewEvent},
    notes::{NotesEvent, NotesList, visible_folders},
    onboarding::{Onboarding, SetupEvent},
    overlays::{Action, Overlays},
    record,
    review::{Review, Settle},
    screen_memory::{Runs, ScreenMemoryPage, indicator},
    settings::{AskedPlace, Page, Place, SettingsEvent, SettingsView, learn_spelling},
    summary,
    tasks::{TasksEvent, TasksPage, due_count},
    templates::TemplatesView,
    trash::TrashPage,
};
use crate::{
    agents::agents,
    annotate::{self, Annotated, act_name, annotate},
    assistant::{Around, AssistantEvent, assistant},
    automations::{AutomationsEvent, automations},
    calls::{CallsEvent, calls},
    capture::{self, CaptureNews, captures},
    dictation::{Dictated, dictation},
    i18n::{fill, tr},
    identity::{APP_ID, NAME, VERSION},
    importer::{ImporterEvent, importer, is_recording},
    library::Library,
    lock, main_window,
    models::{ModelsEvent, models},
    preferences::{NotStored, preferences},
    recorder::{Phase, RecorderEvent, recorder},
    screen_history::{self, HistoryNews, screen_history},
    store::{self, EditOf, Store, folder_counts, folders},
    summarizer::{SummarizerEvent, summarizer},
    transcriber::{TranscriberEvent, transcriber},
    tray::{self, Closing},
    ui::{
        a11y::Accessible,
        components::{
            NavRow, button, count, empty_state, floating, icon, icon_button, marked_nav_row,
            nav_row, primary_icon_button, raise, small_label, title_or_untitled,
        },
        focus,
        template_icon::folder_icon,
        theme::{SANS, is_dark, radius, theme},
    },
    view_state::{self, LastScreen},
};

/// The window, for what is dragged over it.
const WINDOW: &str = "window";

/// How many opened notes the search shows first.
const MAX_RECENT: usize = 5;
/// And how many are remembered.
const KEPT_RECENT: usize = 10;

actions!(
    librelog,
    [
        Search,
        NewNote,
        ToggleSidebar,
        ToggleChat,
        OpenSettings,
        Quit
    ]
);

pub fn bind_keys(cx: &mut App) {
    coding_agent::bind_keys(cx);
    let keys = if cfg!(target_os = "macos") {
        [
            "cmd-k",
            "cmd-n",
            "cmd-\\",
            "cmd-,",
            "cmd-q",
            "cmd-f",
            "cmd-alt-f",
            "cmd-j",
        ]
    } else {
        [
            "ctrl-k", "ctrl-n", "ctrl-\\", "ctrl-,", "ctrl-q", "ctrl-f", "ctrl-h", "ctrl-j",
        ]
    };
    cx.bind_keys([
        KeyBinding::new(keys[0], Search, None),
        KeyBinding::new(keys[1], NewNote, None),
        KeyBinding::new(keys[2], ToggleSidebar, None),
        KeyBinding::new(keys[3], OpenSettings, None),
        KeyBinding::new(keys[4], Quit, None),
        KeyBinding::new(keys[5], Find, None),
        KeyBinding::new(keys[6], Replace, None),
        KeyBinding::new(keys[7], ToggleChat, None),
    ]);
}

#[derive(Clone, Debug, PartialEq)]
enum Screen {
    Tasks,
    Notes,
    Dictations,
    Captures,
    Folder(String),
    Contacts,
    Automations,
    CodingAgent,
    Memory,
    Templates,
    Insights,
    Trash,
    Settings,
}

/// The screens that the app can open at, by the name that is kept.
const OPENING: [(&str, Screen); 9] = [
    ("tasks", Screen::Tasks),
    ("notes", Screen::Notes),
    ("dictations", Screen::Dictations),
    ("contacts", Screen::Contacts),
    ("templates", Screen::Templates),
    ("insights", Screen::Insights),
    ("automations", Screen::Automations),
    ("trash", Screen::Trash),
    ("captures", Screen::Captures),
];

/// The screen of what the current app has as pages of their own.
fn screen_named(kind: &str) -> Option<Screen> {
    match kind {
        "sessions" | "folders" => Some(Screen::Notes),
        "humans" | "organizations" => Some(Screen::Contacts),
        _ => OPENING
            .into_iter()
            .find(|(known, _)| *known == kind)
            .map(|(_, screen)| screen),
    }
}

/// The note that was open, for who chose to open the app where it was.
pub fn last_place(cx: &App) -> Option<Left> {
    if preferences(cx).read(cx).settings().text("home_screen") != "last" {
        return None;
    }
    let last = view_state::last_screen(cx).filter(|last| last.kind == "sessions")?;
    let note = last.id?;
    let id = note.clone();
    let exists = cx
        .global::<Store>()
        .block_on(|db| async move { store::has_note(&db, &id).await });
    exists.unwrap_or(false).then_some(Left {
        screen: Screen::Notes,
        note: Some(note),
        reading: false,
    })
}

/// The screen that the settings say to open at.
fn first_screen(cx: &App) -> Screen {
    let mut name = preferences(cx).read(cx).settings().text("home_screen");
    if name == "last" {
        name = view_state::last_screen(cx).map_or_else(String::new, |last| last.kind);
    }
    screen_named(&name).unwrap_or(Screen::Tasks)
}

/// Where the window was when it was put away.
pub struct Left {
    screen: Screen,
    note: Option<String>,
    reading: bool,
}

/// The edge of the chat, while it is dragged.
struct ChatEdge;

/// The window: the sidebar, the list of notes and what is open.
pub struct Shell {
    pub(super) library: Entity<Library>,
    pub(super) overlays: Entity<Overlays>,
    notes: Entity<NotesList>,
    tasks: Entity<TasksPage>,
    trash: Entity<TrashPage>,
    dictations: Entity<DictationsView>,
    captures: Entity<CapturesView>,
    contacts: Entity<ContactsView>,
    templates: Entity<TemplatesView>,
    insights: Entity<InsightsPage>,
    automations: Entity<AutomationsView>,
    screen_memory: Entity<ScreenMemoryPage>,
    coding_agent: Entity<CodingAgentPage>,
    settings: Entity<SettingsView>,
    chat: Entity<ChatView>,
    /// The first setup, over everything else.
    setup: Option<(Entity<Onboarding>, Subscription)>,
    folder: Option<(Entity<FolderPage>, Subscription)>,
    screen: Screen,
    /// The notes opened last, for the search.
    recent: Vec<String>,
    keeping_recent: Task<()>,
    /// What a version brought, over the page that is open.
    changelog: Option<(Entity<Changelog>, Subscription)>,
    /// A change of the assistant that is read in place of the page.
    review: Option<(Entity<Review>, [Subscription; 2])>,
    pub(super) note: Option<Entity<NoteView>>,
    note_events: Option<Subscription>,
    /// Shows the note over the page of the folder it was opened from.
    reading: bool,
    dragged: Option<String>,
    closed: HashSet<String>,
    rail: bool,
    creating: bool,
    /// Waits for a recording to be complete to close the window.
    closing: bool,
    /// And for an annotation to be discarded.
    discarding: bool,
    /// And for a capture to be complete.
    capturing: bool,
    focus: gpui::FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl Shell {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let library = Library::new(cx);
        let overlays = cx.new(|_| Overlays::default());
        let notes = cx.new(|cx| NotesList::new(library.clone(), overlays.clone(), cx));
        let tasks = cx.new(|cx| TasksPage::new(library.clone(), overlays.clone(), cx));
        let trash = cx.new(|cx| TrashPage::new(library.clone(), overlays.clone(), cx));
        let dictations = cx.new(|cx| DictationsView::new(library.clone(), overlays.clone(), cx));
        let screenshots =
            cx.new(|cx| CapturesView::new(library.clone(), overlays.clone(), window, cx));
        let contacts = cx.new(|cx| ContactsView::new(library.clone(), overlays.clone(), cx));
        let templates = cx.new(|cx| TemplatesView::new(library.clone(), overlays.clone(), cx));
        let insights = cx.new(|_| InsightsPage::new(overlays.clone()));
        let automated = cx.new(|cx| AutomationsView::new(library.clone(), overlays.clone(), cx));
        let screen_memory = cx.new(ScreenMemoryPage::new);
        let coding_agent = cx.new(|cx| CodingAgentPage::new(overlays.clone(), cx));
        let settings = cx.new(|cx| SettingsView::new(overlays.clone(), cx));
        let shell = cx.weak_entity();
        let looking = move |cx: &App| {
            shell
                .read_with(cx, |shell, cx| shell.looking(cx))
                .unwrap_or_default()
        };
        let people = contacts.read(cx).contacts().clone();
        let (known, over) = (library.clone(), overlays.clone());
        let chat = cx.new(|cx| ChatView::new(known, people, over, looking, window, cx));
        let store = cx.global::<Store>();
        let files = store.files();
        store.spawn(|db| async move {
            if let Err(error) = store::purge_expired(&db, &files).await {
                tracing::error!(%error, "could not clean the Trash");
            }
        });
        let folder = store.profile().to_owned();
        store.spawn(move |db| async move {
            if let Err(error) = store::purge_dictations(&db, &folder).await {
                tracing::error!(%error, "could not clean the dictations");
            }
        });
        let mut subscriptions = vec![
            cx.observe(&library, |_, _, cx| cx.notify()),
            cx.subscribe_in(&notes, window, |this, _, event, window, cx| match event {
                NotesEvent::Open(id) => this.open_note(id.clone(), false, window, cx),
                NotesEvent::Menu(note, position) => {
                    this.note_menu(note, *position, window, cx);
                }
            }),
            cx.subscribe_in(&tasks, window, |this, _, event, window, cx| match event {
                TasksEvent::OpenNote(id) => {
                    this.show(Screen::Notes, cx);
                    this.open_note(id.clone(), false, window, cx);
                }
                TasksEvent::ShowNotes => this.show(Screen::Notes, cx),
            }),
            cx.subscribe_in(&dictations, window, |this, _, event, window, cx| {
                let DictationsEvent::OpenNote(id) = event;
                this.show(Screen::Notes, cx);
                this.open_note(id.clone(), false, window, cx);
            }),
            cx.subscribe_in(&contacts, window, |this, _, event, window, cx| {
                let ContactsEvent::OpenNote(id) = event;
                this.show(Screen::Notes, cx);
                this.open_note(id.clone(), false, window, cx);
            }),
            cx.subscribe_in(&chat, window, Self::follow_chat),
            cx.subscribe_in(&assistant(cx), window, |_, _, event, window, cx| {
                if let AssistantEvent::Proposed { call, .. } = event {
                    // It waits from after this event.
                    let call = call.clone();
                    cx.defer_in(window, move |this, window, cx| {
                        this.show_review(&call, window, cx);
                    });
                }
            }),
            cx.subscribe_in(&automated, window, |this, _, event, window, cx| {
                let AutomationsViewEvent::OpenNote { note, ms } = event;
                this.open_moment(note.clone(), *ms, window, cx);
            }),
            cx.subscribe(&automations(cx), |this, _, event, cx| {
                this.overlays.update(cx, |overlays, cx| match event {
                    AutomationsEvent::Said(text) => overlays.say(text.clone(), None, cx),
                    AutomationsEvent::Failed(text) => overlays.say_failed(text.clone(), cx),
                });
            }),
            cx.subscribe_in(
                &settings,
                window,
                |this, _, event, window, cx| match event {
                    SettingsEvent::OpenTemplates => this.show(Screen::Templates, cx),
                    SettingsEvent::EditFolder(path) => this.edit_folder(path, window, cx),
                    SettingsEvent::OpenScreenMemory => this.show(Screen::Memory, cx),
                },
            ),
            cx.observe_global_in::<AskedPlace>(window, |this, window, cx| {
                if let Some(place) = AskedPlace::take(cx) {
                    this.open_settings(place, cx);
                    window.activate_window();
                }
            }),
            cx.observe(&preferences(cx), |_, _, cx| cx.notify()),
            cx.subscribe(&preferences(cx), |this, _, _: &NotStored, cx| {
                this.overlays.update(cx, |overlays, cx| {
                    overlays.say_failed(tr("Could not save the changes. Try again."), cx);
                });
            }),
            cx.observe(&recorder(cx), |_, _, cx| cx.notify()),
            cx.subscribe(&recorder(cx), |this, _, event, cx| {
                this.overlays.update(cx, |overlays, cx| match event {
                    RecorderEvent::Trouble(text) => overlays.say_failed(text.clone(), cx),
                    RecorderEvent::News(text) => overlays.say(text.clone(), None, cx),
                    _ => {}
                });
            }),
            cx.subscribe(&transcriber(cx), |this, _, event, cx| {
                this.overlays.update(cx, |overlays, cx| match event {
                    TranscriberEvent::Fallback(text) => overlays.say(text.clone(), None, cx),
                    TranscriberEvent::Failed(text) => overlays.say_failed(text.clone(), cx),
                    TranscriberEvent::OneVoice => {
                        let text = format!(
                            "{}. {}",
                            tr("Only one voice was found"),
                            tr("The transcript was not changed.")
                        );
                        overlays.say(text.into(), None, cx);
                    }
                    TranscriberEvent::Done { .. } | TranscriberEvent::Dictated { .. } => {}
                });
            }),
            cx.subscribe(&importer(cx), |this, _, event, cx| {
                this.overlays.update(cx, |overlays, cx| match event {
                    ImporterEvent::Queued(text) => overlays.say(text.clone(), None, cx),
                    ImporterEvent::Failed(text) => overlays.say_failed(text.clone(), cx),
                });
            }),
            cx.subscribe(&dictation(cx), |this, _, event, cx| {
                this.overlays.update(cx, |overlays, cx| match event {
                    Dictated::Say(text) => overlays.say(text.clone(), None, cx),
                    Dictated::Failed(text) => overlays.say_failed(text.clone(), cx),
                    Dictated::Taught { term, text } => match learn_spelling(term, text, cx) {
                        Ok(text) => overlays.say(text, None, cx),
                        Err(text) => overlays.say_failed(text, cx),
                    },
                });
            }),
            cx.subscribe(&annotate(cx), |this, _, event, cx| {
                let Annotated::Notice(toast) = event else {
                    return;
                };
                let action = toast.act.clone().map(|act| {
                    let name = act_name(&act);
                    let action: Action = Rc::new(move |_, cx| {
                        annotate(cx).update(cx, |annotate, cx| annotate.act(act.clone(), cx));
                    });
                    (name, action)
                });
                this.overlays.update(cx, |overlays, cx| {
                    overlays.show_notice(toast.text.clone(), toast.failed, action, cx);
                });
            }),
            cx.subscribe(&captures(cx), |this, _, event, cx| {
                let CaptureNews::Notice(toast) = event else {
                    return;
                };
                let action = toast.act.clone().map(|act| {
                    let name = capture::act_name(&act);
                    let action: Action = Rc::new(move |_, cx| {
                        captures(cx).update(cx, |captures, cx| captures.act(act.clone(), cx));
                    });
                    (name, action)
                });
                this.overlays.update(cx, |overlays, cx| {
                    overlays.show_notice(toast.text.clone(), toast.failed, action, cx);
                });
            }),
            cx.subscribe(&models(cx), |this, models, event, cx| {
                let (text, failed) = match event {
                    ModelsEvent::Downloaded(model) => {
                        let name = models.read(cx).display_name(model);
                        (format!("{}: {name}", tr("Model downloaded")), false)
                    }
                    ModelsEvent::Failed(model, why) => {
                        let name = models.read(cx).display_name(model);
                        let text = fill(tr("Couldn’t download {name}"), "name", &name);
                        (format!("{text}: {why}"), true)
                    }
                };
                this.overlays.update(cx, |overlays, cx| {
                    overlays.show_notice(text.into(), failed, None, cx);
                });
            }),
            cx.subscribe(&summarizer(cx), |this, _, event, cx| {
                this.overlays.update(cx, |overlays, cx| match event {
                    SummarizerEvent::Fallback(text) => overlays.say(text.clone(), None, cx),
                    SummarizerEvent::LeftOut { note, why } => {
                        summary::say_left_out(note.clone(), *why, overlays, cx);
                    }
                    SummarizerEvent::Written { .. } => {}
                });
            }),
            // Without a focus, no shortcut of the window would be heard.
            cx.on_focus_lost(window, |this, window, cx| this.focus.focus(window, cx)),
            cx.observe_window_appearance(window, |_, _, cx| cx.notify()),
            cx.on_app_quit(|this, cx| this.last_writes(cx)),
        ];
        if let Some(calls) = calls(cx) {
            subscriptions.push(cx.observe(&calls, |this: &mut Self, _, cx| {
                this.overlays.update(cx, |_, cx| cx.notify());
            }));
            subscriptions.push(cx.subscribe(&calls, |this, _, event, cx| {
                let CallsEvent::Say(text) = event;
                this.overlays
                    .update(cx, |overlays, cx| overlays.say(text.clone(), None, cx));
            }));
        }
        if let Some(history) = screen_history(cx) {
            subscriptions.push(cx.observe(&history, |_, _, cx| cx.notify()));
            subscriptions.push(cx.subscribe(&history, |this, history, news, cx| {
                let HistoryNews::Notice(toast) = news else {
                    return;
                };
                let actions = toast.acts.iter().cloned().map(|act| {
                    let (name, history) = (screen_history::act_name(&act), history.clone());
                    let action: Action = Rc::new(move |_, cx| {
                        history.update(cx, |history, cx| history.act(act.clone(), cx));
                    });
                    (name, action)
                });
                let actions = actions.collect();
                this.overlays.update(cx, |overlays, cx| {
                    overlays.offer(toast.text.clone(), toast.failed, actions, cx);
                });
            }));
        }
        if let Some(agents) = agents(cx) {
            subscriptions.push(cx.observe(&agents, |this: &mut Self, _, cx| {
                this.overlays.update(cx, |_, cx| cx.notify());
            }));
        }
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            this.update(cx, |this, cx| this.may_close(window, cx))
                .unwrap_or(true)
        });
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let screen = first_screen(cx);
        if screen == Screen::Automations {
            chat.update(cx, |chat, cx| chat.dock(true, cx));
        }
        if lock::is_app_locked(cx) {
            // The question comes over the window, so it opens first.
            cx.defer(|cx| lock::open_app(cx).detach());
        }
        Self {
            library,
            overlays,
            notes,
            tasks,
            trash,
            dictations,
            captures: screenshots,
            contacts,
            templates,
            insights,
            automations: automated,
            screen_memory,
            coding_agent,
            settings,
            chat,
            setup: None,
            folder: None,
            screen,
            recent: commands::recent(cx),
            keeping_recent: Task::ready(()),
            changelog: None,
            review: None,
            note: None,
            note_events: None,
            reading: false,
            dragged: None,
            closed: view_state::closed_folders(cx),
            rail: !view_state::is_sidebar_wide(cx),
            creating: false,
            closing: false,
            discarding: false,
            capturing: false,
            focus,
            _subscriptions: subscriptions,
        }
    }

    /// Closing waits for the recording and for the open note to be stored. When
    /// the note can't be, the window stays and says so, and closes the next time.
    fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // Closed again while waiting: the next start finishes the file.
        match tray::closing(cx) {
            Closing::Ends => {}
            Closing::Minimizes => {
                if lock::lock_app(cx) {
                    self.overlays
                        .update(cx, |overlays, cx| overlays.close(window, cx));
                }
                window.minimize_window();
                return false;
            }
            Closing::Hides => {
                let stored = self.note_is_stored(window, cx);
                if stored {
                    self.put_away(cx);
                }
                return stored;
            }
        }
        if recorder(cx).read(cx).phase() != Phase::Idle && !self.closing {
            self.closing = true;
            self.overlays.update(cx, |overlays, cx| {
                overlays.say(tr("Saving the recording before closing."), None, cx);
            });
            let finished = recorder(cx).update(cx, |recorder, cx| recorder.finish(cx));
            cx.spawn_in(window, async move |this, cx| {
                finished.await;
                let _ = this.update_in(cx, |this, window, cx| {
                    if this.may_close(window, cx) {
                        window.remove_window();
                    }
                });
            })
            .detach();
            return false;
        }
        if annotate(cx).read(cx).phase() != annotate::Phase::Idle && !self.discarding {
            self.discarding = true;
            let discarded = annotate(cx).read(cx).finish(cx);
            cx.spawn_in(window, async move |this, cx| {
                discarded.await;
                let _ = this.update_in(cx, |this, window, cx| {
                    if this.may_close(window, cx) {
                        window.remove_window();
                    }
                });
            })
            .detach();
            return false;
        }
        if captures(cx).read(cx).phase() != capture::Phase::Idle && !self.capturing {
            self.capturing = true;
            self.overlays.update(cx, |overlays, cx| {
                overlays.say(tr("Saving the recording before closing."), None, cx);
            });
            let finished = captures(cx).read(cx).finish(cx);
            cx.spawn_in(window, async move |this, cx| {
                finished.await;
                let _ = this.update_in(cx, |this, window, cx| {
                    if this.may_close(window, cx) {
                        window.remove_window();
                    }
                });
            })
            .detach();
            return false;
        }
        self.note_is_stored(window, cx)
    }

    /// Whether the open note has nothing to store. Otherwise the window closes
    /// by itself once it is.
    fn note_is_stored(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(note) = self.note.clone().filter(|note| note.read(cx).unsaved(cx)) else {
            return true;
        };
        // Already told that it can't be saved, and closing anyway.
        if note.read(cx).failed() {
            return true;
        }
        let save = note.update(cx, |note, cx| note.save(cx));
        cx.spawn_in(window, async move |this, cx| {
            if save.await {
                let _ = this.update_in(cx, |this, window, cx| {
                    if tray::closing(cx) == Closing::Hides {
                        this.put_away(cx);
                    }
                    window.remove_window();
                });
            }
        })
        .detach();
        false
    }

    /// What was typed and is not stored yet.
    fn last_writes(&mut self, cx: &mut Context<Self>) -> impl Future<Output = ()> + use<> {
        let writes = self
            .note
            .as_ref()
            .map(|note| note.update(cx, |note, cx| note.last_writes(cx)))
            .unwrap_or_default();
        let context = self.save_context(cx);
        let contact = self.contacts.update(cx, |contacts, cx| contacts.save(cx));
        let template = self
            .templates
            .update(cx, |templates, cx| templates.save(cx));
        let automation = self
            .automations
            .update(cx, |automations, cx| automations.save(cx));
        self.settings
            .update(cx, |settings, cx| settings.store_fields(cx));
        let preferences = preferences(cx).update(cx, |it, cx| it.stored(cx));
        async move {
            preferences.await;
            futures::future::join_all(writes).await;
            let pages = context.into_iter().chain(contact).chain(template);
            futures::future::join_all(pages.chain(automation)).await;
        }
    }

    /// The window goes and the app stays.
    fn put_away(&mut self, cx: &mut Context<Self>) {
        let writes = self.last_writes(cx);
        cx.background_spawn(writes).detach();
        let left = Left {
            screen: self.screen.clone(),
            note: self.note.as_ref().map(|note| note.read(cx).id().to_owned()),
            reading: self.reading,
        };
        main_window::keep_place(left, cx);
        lock::lock_app(cx);
    }

    /// As it was before it was put away.
    pub fn come_back(&mut self, left: Left, window: &mut Window, cx: &mut Context<Self>) {
        self.show(left.screen, cx);
        if let Some(note) = left.note {
            self.open_note(note, false, window, cx);
            self.reading = left.reading;
        }
    }

    /// Shows what a version brought until it is closed.
    pub fn show_changelog(&mut self, version: SharedString, cx: &mut Context<Self>) {
        let page = cx.new(|_| Changelog::new(version));
        let closed = cx.subscribe(&page, |this, _, _: &DismissEvent, cx| {
            this.changelog = None;
            cx.notify();
        });
        self.changelog = Some((page, closed));
        cx.notify();
    }

    /// After an update, once.
    pub fn tell_what_is_new(&mut self, cx: &mut Context<Self>) {
        if let Some(version) = changelog::new_version(cx) {
            self.show_changelog(version, cx);
        }
    }

    fn show_review(&mut self, call: &str, window: &mut Window, cx: &mut Context<Self>) {
        let assistant = assistant(cx);
        let found = assistant.read(cx).proposals().find(|it| it.call == call);
        let Some(proposal) = found.cloned() else {
            return;
        };
        let title = {
            let contents = self.library.read(cx).contents();
            let note = contents.notes.iter().find(|it| it.id == proposal.note);
            title_or_untitled(note.map_or("", |note| &note.title))
        };
        let page = match proposal.of {
            EditOf::Memo => tr("Memo"),
            EditOf::Summary => self
                .note
                .as_ref()
                .and_then(|note| note.read(cx).title_of(&proposal.page))
                .unwrap_or_else(|| tr("Summary")),
        };
        let review = cx.new(|cx| Review::new(&proposal, title, page, cx));
        let follow = [
            cx.subscribe(&review, |this, _, settled: &Settle, cx| {
                let (call, agreed) = (settled.call.clone(), settled.agreed);
                this.settle(call, agreed, cx);
            }),
            cx.subscribe_in(
                &review,
                window,
                |this, review, _: &DismissEvent, window, cx| {
                    if this.review.as_ref().is_some_and(|(open, _)| open == review) {
                        this.review = None;
                        if this.chat.read(cx).mode() == Mode::Floating {
                            this.chat
                                .update(cx, |chat, cx| chat.show(Mode::Floating, window, cx));
                        }
                        cx.notify();
                    }
                },
            ),
        ];
        self.review = Some((review, follow));
        // The chat over the page is out of sight until it closes.
        let chat = self.chat.read(cx);
        if chat.mode() == Mode::Floating && chat.is_writing(window, cx) {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    /// What is being typed in the note is stored first.
    fn settle(&self, call: String, agreed: bool, cx: &mut Context<Self>) {
        self.once_saved(cx, move |cx| {
            assistant(cx).update(cx, |it, cx| it.settle(&call, agreed, cx));
        });
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.may_close(window, cx) {
            window.remove_window();
        }
    }

    pub fn say(&mut self, text: SharedString, failed: bool, cx: &mut Context<Self>) {
        self.overlays.update(cx, |overlays, cx| {
            overlays.show_notice(text, failed, None, cx);
        });
    }

    /// Says it with a button that does something about it.
    pub fn tell(
        &mut self,
        text: SharedString,
        action: Option<(SharedString, Action)>,
        cx: &mut Context<Self>,
    ) {
        self.overlays
            .update(cx, |overlays, cx| overlays.say(text, action, cx));
    }

    pub fn open_backup(&mut self, file: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.show(Screen::Settings, cx);
        self.settings
            .update(cx, |settings, cx| settings.open_backup(file, window, cx));
    }

    /// What to tell of this app when something goes wrong.
    pub fn about(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = format!("{NAME} {VERSION}\n{APP_ID}");
        let copied = text.clone();
        let run = move |_: String, _: &mut Window, cx: &mut App| {
            cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
            gpui::Task::ready(Ok(()))
        };
        let title = fill(tr("About {app}"), "app", NAME);
        let dialog = cx.new(|cx| Dialog::new(title, text.into(), tr("Copy"), Rc::new(run), cx));
        self.overlays
            .update(cx, |overlays, cx| overlays.open_dialog(dialog, window, cx));
    }

    /// Without the tray, the app stops running in the background.
    pub fn ask_to_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let app = |text| fill(text, "app", "Librelog");
        let run = |_: String, _: &mut Window, cx: &mut App| {
            main_window::quit(cx);
            gpui::Task::ready(Ok(()))
        };
        let dialog = cx.new(|cx| {
            Dialog::new(
                app(tr("Quit {app} Completely?")),
                app(tr("{app} will stop running in the background.")),
                tr("Quit Completely"),
                Rc::new(run),
                cx,
            )
        });
        self.overlays
            .update(cx, |overlays, cx| overlays.open_dialog(dialog, window, cx));
    }

    /// Shows the setup in place of the whole window.
    pub fn set_up(&mut self, again: bool, window: &mut Window, cx: &mut Context<Self>) {
        let setup = cx.new(|cx| Onboarding::new(again, cx));
        let ended = cx.subscribe_in(&setup, window, |this, _, event, window, cx| {
            this.leave_setup(cx);
            this.focus.focus(window, cx);
            match event {
                SetupEvent::Left => {}
                SetupEvent::Done(None) => this.show(Screen::Tasks, cx),
                SetupEvent::Done(Some(note)) => {
                    this.show(Screen::Notes, cx);
                    this.open_note(note.clone(), false, window, cx);
                }
            }
            cx.notify();
        });
        self.setup = Some((setup, ended));
        cx.notify();
    }

    pub fn leave_setup(&mut self, cx: &mut Context<Self>) {
        self.setup = None;
        cx.notify();
    }

    /// What the assistant is told that the person sees.
    fn shows_note(&self) -> bool {
        match self.screen {
            Screen::Notes => true,
            Screen::Folder(_) => self.reading,
            _ => false,
        }
    }

    fn looking(&self, cx: &App) -> Looking {
        let folder = match &self.screen {
            Screen::Folder(path) => Some(path.clone()),
            _ => None,
        };
        let note = self
            .note
            .as_ref()
            .filter(|_| self.shows_note())
            .map(|note| note.read(cx));
        let summary = note.and_then(NoteView::summary);
        Looking {
            has_summary: summary.is_some_and(|page| page.has_text("")),
            around: Around {
                note: note.map(|note| note.id().to_owned()),
                summary: summary.map(|page| page.id.clone()),
                folder,
            },
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn chat(&self) -> &Entity<ChatView> {
        &self.chat
    }

    fn open_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.chat.update(cx, |chat, cx| match chat.mode() {
            Mode::Closed => chat.toggle(window, cx),
            mode => chat.show(mode, window, cx),
        });
    }

    /// Opens the chat and talks with it.
    pub fn talk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.chat.update(cx, |chat, cx| {
            if chat.mode() == Mode::Closed {
                chat.show(Mode::Floating, window, cx);
            }
            chat.talk(cx);
        });
    }

    fn follow_chat(
        &mut self,
        _: &Entity<ChatView>,
        event: &ChatEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ChatEvent::OpenNote { note, ms } => {
                self.open_moment(note.clone(), *ms, window, cx);
            }
            ChatEvent::OpenAiSettings => self.open_settings(Place::page(Page::Intelligence), cx),
            ChatEvent::Settle { call, agreed } => {
                self.settle(call.clone(), *agreed, cx);
            }
            ChatEvent::Undo(edit) => {
                let (edit, overlays) = (edit.clone(), self.overlays.clone());
                self.once_saved(cx, move |cx| undo_edit(edit, &overlays, cx));
            }
            ChatEvent::Moved => {
                let closed = self.chat.read(cx).mode() == Mode::Closed;
                if closed && self.chat.read(cx).is_writing(window, cx) {
                    // Without a focus on screen no shortcut would work.
                    match &self.note {
                        Some(note) if self.shows_note() => window.focus(&note.focus_handle(cx), cx),
                        _ => window.focus(&self.focus, cx),
                    }
                }
                cx.notify();
            }
        }
    }

    fn open_moment(
        &mut self,
        note: String,
        ms: Option<i64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(self.screen, Screen::Notes | Screen::Folder(_)) {
            self.show(Screen::Notes, cx);
        }
        self.open_note(note, false, window, cx);
        if let (Some(ms), Some(note)) = (ms, &self.note) {
            note.update(cx, |note, cx| note.show_moment(ms, cx));
        }
    }

    /// Stores what is being typed before something else writes the note.
    fn once_saved(&self, cx: &mut Context<Self>, then: impl FnOnce(&mut App) + 'static) {
        let Some(note) = self.note.clone() else {
            then(cx);
            return;
        };
        let save = note.update(cx, |note, cx| note.save(cx));
        let overlays = self.overlays.clone();
        cx.spawn(async move |_, cx| {
            let saved = save.await;
            cx.update(|cx| {
                if saved {
                    then(cx);
                } else {
                    overlays.update(cx, |overlays, cx| {
                        let text = tr("Could not save the note. What you wrote is still here.");
                        overlays.say_failed(text, cx);
                    });
                }
            });
        })
        .detach();
    }

    /// The way into the chat, at the bottom of a note.
    fn render_ask(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let colors = theme(window);
        let busy = self.note.as_ref().is_some_and(|note| {
            let note = note.read(cx);
            note.unsaved(cx) || note.chooses(cx)
        });
        if self.changelog.is_some()
            || self.review.is_some()
            || !self.shows_note()
            || busy
            || self.chat.read(cx).mode() != Mode::Closed
        {
            return None;
        }
        let ask = raise(div(), window)
            .id("chat-open")
            .debug_selector(|| "chat-open".into())
            .a11y_button(tr("Ask Librelog anything"))
            .occlude()
            .h_10()
            .w_full()
            .max_w(px(640.))
            .px_4()
            .flex()
            .items_center()
            .rounded(radius::LG)
            .bg(colors.card)
            .text_size(px(14.))
            .text_color(colors.text_faint)
            .cursor_text()
            .on_click(cx.listener(|this, _, window, cx| {
                this.chat
                    .update(cx, |chat, cx| chat.show(Mode::Floating, window, cx));
            }))
            .child(tr("Ask anything"));
        Some(
            div()
                .absolute()
                .bottom_3()
                .left_0()
                .right_0()
                .px_4()
                .flex()
                .justify_center()
                .child(ask),
        )
    }

    /// The chat beside the page, with the edge that changes its width.
    fn render_chat_panel(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let width = self.chat.read(cx).width(window);
        let chat = self.chat.clone();
        div()
            .relative()
            .w(width)
            .flex_shrink_0()
            .h_full()
            .py_2()
            .pr_2()
            .child(self.chat.clone())
            .child(
                div()
                    .id("chat-edge")
                    .absolute()
                    .left(px(-3.))
                    .top_0()
                    .bottom_0()
                    .w(px(6.))
                    .occlude()
                    .cursor_col_resize()
                    .on_drag(ChatEdge, |_, _, _, cx| cx.new(|_| gpui::Empty))
                    .on_drag_move(move |event: &DragMoveEvent<ChatEdge>, window, cx| {
                        let to = event.event.position;
                        chat.update(cx, |chat, cx| chat.resize(to, window, cx));
                    }),
            )
    }

    fn save_context(&mut self, cx: &mut Context<Self>) -> Option<gpui::Task<()>> {
        let (page, _) = self.folder.as_ref()?;
        page.update(cx, |page, cx| page.save_context(cx))
    }

    fn show(&mut self, screen: Screen, cx: &mut Context<Self>) {
        open_lists(cx);
        let folder = match &screen {
            Screen::Folder(path) => Some(path.clone()),
            _ => None,
        };
        if matches!(screen, Screen::Notes | Screen::Folder(_)) {
            self.notes
                .update(cx, |notes, cx| notes.show_folder(folder, cx));
        }
        let save = match self.screen {
            Screen::Contacts => self.contacts.update(cx, |contacts, cx| contacts.save(cx)),
            Screen::Templates => self
                .templates
                .update(cx, |templates, cx| templates.save(cx)),
            Screen::Automations => self
                .automations
                .update(cx, |automations, cx| automations.save(cx)),
            _ => None,
        };
        if let Some(save) = save {
            save.detach();
        }
        if screen != Screen::Insights {
            self.insights.update(cx, |insights, _| insights.leave());
        }
        self.screen_memory.update(cx, |page, cx| match screen {
            Screen::Memory => page.enter(cx),
            _ => page.leave(cx),
        });
        self.coding_agent.update(cx, |page, cx| match screen {
            Screen::CodingAgent => page.enter(cx),
            _ => page.leave(cx),
        });
        self.changelog = None;
        self.review = None;
        if screen == Screen::Captures {
            self.captures.update(cx, |captures, cx| captures.load(cx));
        }
        if self.screen == Screen::Settings && screen != Screen::Settings {
            self.settings.update(cx, SettingsView::leave);
        }
        self.reading = false;
        let docked = screen == Screen::Automations;
        self.chat.update(cx, |chat, cx| chat.dock(docked, cx));
        self.screen = screen;
        self.remember_screen(cx);
        cx.notify();
    }

    fn remember_screen(&self, cx: &mut App) {
        let last = |kind: &str, id| LastScreen {
            kind: kind.to_owned(),
            id,
        };
        let note = self.note.as_ref().filter(|_| self.shows_note());
        let screen = match (&self.screen, note) {
            (_, Some(note)) => last("sessions", Some(note.read(cx).id().to_owned())),
            (Screen::Folder(_), None) => last("folders", None),
            (screen, None) => match OPENING.iter().find(|(_, known)| known == screen) {
                Some((name, _)) => last(name, None),
                None => return,
            },
        };
        view_state::set_last_screen(screen, cx);
    }

    pub(crate) fn show_coding_agent(&mut self, cx: &mut Context<Self>) {
        self.show(Screen::CodingAgent, cx);
    }

    fn open_settings(&mut self, place: Place, cx: &mut Context<Self>) {
        self.show(Screen::Settings, cx);
        self.settings
            .update(cx, |settings, cx| settings.open(place, cx));
    }

    pub(super) fn show_folder(&mut self, path: String, cx: &mut Context<Self>) {
        self.show(Screen::Folder(path), cx);
    }

    /// The page of the folder on screen, made when it is first drawn.
    fn folder_page(
        &mut self,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<FolderPage> {
        if let Some((page, _)) = &self.folder
            && page.read(cx).path() == path
        {
            return page.clone();
        }
        if let Some(save) = self.save_context(cx) {
            save.detach();
        }
        let (library, overlays) = (self.library.clone(), self.overlays.clone());
        let page = cx.new(|cx| FolderPage::new(path.to_owned(), library, overlays, window, cx));
        let events = cx.subscribe_in(&page, window, |this, page, event, window, cx| match event {
            FolderPageEvent::OpenNote(id) => this.open_note(id.clone(), false, window, cx),
            FolderPageEvent::OpenFolder(path) => this.show_folder(path.clone(), cx),
            FolderPageEvent::NewNote => this.new_note(false, window, cx),
            FolderPageEvent::Ask => {
                let path = page.read(cx).path().to_owned();
                this.chat
                    .update(cx, |chat, cx| chat.ask_about(path, window, cx));
            }
            FolderPageEvent::Menu(position) => {
                let path = page.read(cx).path().to_owned();
                this.folder_page_menu(&path, *position, window, cx);
            }
            FolderPageEvent::OpenCapture(id) => {
                this.captures
                    .update(cx, |captures, cx| captures.open(id.clone(), cx));
                this.show(Screen::Captures, cx);
            }
            FolderPageEvent::OpenDictation(id) => {
                this.dictations
                    .update(cx, |dictations, cx| dictations.open(id.clone(), cx));
                this.show(Screen::Dictations, cx);
            }
        });
        self.folder = Some((page.clone(), events));
        page
    }

    /// What the screens say of a folder that moved, or that is gone.
    pub(super) fn follow_folder(&mut self, from: &str, to: Option<&str>, cx: &mut Context<Self>) {
        self.closed = self
            .closed
            .iter()
            .filter_map(|path| folders::moved(path, from, to))
            .collect();
        view_state::set_closed_folders(&self.closed, cx);
        self.tasks
            .update(cx, |tasks, cx| tasks.follow_folder(from, to, cx));
        self.notes
            .update(cx, |notes, cx| notes.follow_folder(from, to, cx));
        if let Screen::Folder(path) = &self.screen
            && store::is_under(path, from)
        {
            let reading = self.reading;
            match folders::moved(path, from, to) {
                Some(path) => self.show(Screen::Folder(path), cx),
                None => self.show(Screen::Notes, cx),
            }
            self.reading = reading;
        }
        cx.notify();
    }

    #[cfg(test)]
    pub(super) fn open_note_view(&self) -> Option<&Entity<NoteView>> {
        self.note.as_ref()
    }

    pub(super) fn close_note(&mut self, cx: &mut Context<Self>) {
        self.note = None;
        self.note_events = None;
        self.reading = false;
        self.notes.update(cx, |notes, cx| notes.select(None, cx));
        self.remember_screen(cx);
        cx.notify();
    }

    fn put_note(
        &mut self,
        note: Entity<NoteView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<NoteView>> {
        self.note_events = Some(
            cx.subscribe_in(&note, window, |this, note, event, window, cx| match event {
                NoteViewEvent::ChooseFolders(position) => {
                    let id = note.read(cx).id().to_owned();
                    this.choose_note_folders(&id, *position, window, cx);
                }
                NoteViewEvent::More(items, position) => {
                    let id = note.read(cx).id().to_owned();
                    this.open_note_more(&id, items.clone(), *position, window, cx);
                }
                NoteViewEvent::OpenNote(id) => this.open_note(id.clone(), false, window, cx),
                NoteViewEvent::OpenFolder(path) => this.show_folder(path.clone(), cx),
                NoteViewEvent::OpenContact(contact) => {
                    this.show(Screen::Contacts, cx);
                    let contact = contact.clone();
                    this.contacts
                        .update(cx, |contacts, cx| contacts.select(contact, cx));
                }
                NoteViewEvent::FileFailed => this.overlays.update(cx, |overlays, cx| {
                    overlays.say_failed(tr("Could not add this attachment."), cx);
                }),
            }),
        );
        self.reading = true;
        let left = self.note.replace(note);
        self.remember_screen(cx);
        left
    }

    /// Opens a note from the search, which gave the focus back to the text that
    /// leaves the screen, where no shortcut would work.
    fn go_to_note(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.note.as_ref().is_none_or(|it| it.read(cx).id() != id) {
            window.focus(&self.focus, cx);
        }
        self.open_note(id, false, window, cx);
    }

    fn open_note(&mut self, id: String, fresh: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.changelog = None;
        self.review = None;
        if self
            .note
            .as_ref()
            .is_some_and(|note| note.read(cx).id() == id)
        {
            self.reading = true;
            cx.notify();
            return;
        }
        self.remember_recent(id.clone(), cx);
        let library = self.library.clone();
        let overlays = self.overlays.clone();
        let note = cx.new(|cx| NoteView::new(id.clone(), fresh, library, overlays, window, cx));
        self.notes
            .update(cx, |notes, cx| notes.select(Some(id), cx));
        let left = self.put_note(note, window, cx);
        // Also when nothing changed since a save that didn't end yet.
        if let Some(left) = left {
            let save = left.update(cx, |note, cx| note.save(cx));
            cx.spawn_in(window, async move |this, cx| {
                if save.await {
                    return;
                }
                // It comes back to the screen, with what could not be stored.
                let _ = this.update_in(cx, |this, window, cx| {
                    let id = left.read(cx).id().to_owned();
                    let deleted = !this
                        .library
                        .read(cx)
                        .contents()
                        .notes
                        .iter()
                        .any(|note| note.id == id);
                    if deleted {
                        return;
                    }
                    this.show(Screen::Notes, cx);
                    this.notes
                        .update(cx, |notes, cx| notes.select(Some(id), cx));
                    if let Some(other) = this.put_note(left, window, cx) {
                        other.update(cx, |note, cx| note.save(cx)).detach();
                    }
                });
            })
            .detach();
        }
        cx.notify();
    }

    /// Opens a note that something else asks for.
    pub fn show_note(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.screen, Screen::Notes) {
            self.show(Screen::Notes, cx);
        }
        self.open_note(id, false, window, cx);
    }

    /// The note the person sees.
    pub fn note_in_sight(&self, cx: &App) -> Option<String> {
        let shows =
            matches!(self.screen, Screen::Notes | Screen::Folder(_)) && self.setup.is_none();
        let note = self.note.as_ref().filter(|_| shows)?;
        Some(note.read(cx).id().to_owned())
    }

    /// Records a meeting in a new note.
    fn record(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if recorder(cx).read(cx).phase() == Phase::Idle {
            self.new_note(true, window, cx);
        } else {
            record::say_busy(&self.overlays, cx);
        }
    }

    pub fn new_note(&mut self, recording: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.creating {
            return;
        }
        self.creating = true;
        let folder = match &self.screen {
            Screen::Folder(path) => path.clone(),
            _ => String::new(),
        };
        let work = cx
            .global::<Store>()
            .spawn(|db| async move { store::create_note(&db, &folder).await });
        cx.spawn_in(window, async move |this, cx| {
            let made = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.creating = false;
                match made {
                    Ok(Ok(id)) => {
                        if !matches!(this.screen, Screen::Notes | Screen::Folder(_)) {
                            this.show(Screen::Notes, cx);
                        }
                        if recording {
                            record::start(id.clone(), &this.overlays, cx);
                        }
                        this.open_note(id, true, window, cx);
                    }
                    failed => {
                        tracing::error!(?failed, "could not create a note");
                        this.overlays.update(cx, |overlays, cx| {
                            overlays.say_failed(tr("Could not create the note."), cx);
                        });
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn render_folders(&self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let colors = theme(window);
        let contents = self.library.read(cx).contents();
        let counts: HashMap<String, usize> = folder_counts(&contents.notes);
        visible_folders(&contents.folders, &self.closed)
            .into_iter()
            .map(|path| {
                let name = path.rsplit('/').next().unwrap_or(path).to_owned();
                let parent = contents
                    .folders
                    .iter()
                    .any(|other| other != path && store::is_under(other, path));
                let closed = self.closed.contains(path);
                let toggle = parent.then(|| {
                    let path = path.clone();
                    div()
                        .id(SharedString::from(format!("toggle-{path}")))
                        .a11y_button(if closed { tr("Expand") } else { tr("Collapse") })
                        .size_5()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(radius::SM)
                        .hover(|view| view.bg(colors.overlay_hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            if !this.closed.remove(&path) {
                                this.closed.insert(path.clone());
                            }
                            view_state::set_closed_folders(&this.closed, cx);
                            cx.notify();
                        }))
                        .child(
                            svg()
                                .path("icons/ArrowRight01Icon.svg")
                                .size(px(12.))
                                .text_color(colors.icon_muted)
                                .when(!closed, |view| {
                                    view.with_transformation(gpui::Transformation::rotate(
                                        gpui::percentage(0.25),
                                    ))
                                }),
                        )
                });
                let aside = div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .children(toggle)
                    .child(count(counts.get(path).copied().unwrap_or(0), colors));
                let screen = Screen::Folder(path.clone());
                let (opened, menu, dropped) = (path.clone(), path.clone(), path.clone());
                let (over, drag) = (path.clone(), FolderDrag(path.clone()));
                let shell = cx.weak_entity();
                let highlight = colors.overlay_pressed;
                let mark = folder_icon(path, px(16.), colors.icon_muted);
                marked_nav_row(
                    NavRow {
                        id: SharedString::from(format!("folder-{path}")).into(),
                        label: name.into(),
                        icon: "Folder01Icon",
                        indent: path.matches('/').count(),
                        active: self.screen == screen,
                        rail: false,
                    },
                    mark.into_any_element(),
                    Some(aside.into_any_element()),
                    window,
                    cx.listener(move |this, _, _, cx| this.show_folder(opened.clone(), cx)),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        // The window would take the focus from the menu.
                        cx.stop_propagation();
                        this.folder_menu(&menu, event.position, window, cx);
                    }),
                )
                .on_drag(drag, move |drag, _, _, cx| {
                    let _ = shell.update(cx, |this, cx| {
                        this.dragged = Some(drag.0.clone());
                        cx.notify();
                    });
                    let label = folders::name(&drag.0).to_owned().into();
                    cx.new(|_| Dragged {
                        icon: "Folder01Icon",
                        label,
                    })
                })
                .drag_over::<FolderDrag>(move |style, drag, _, _| {
                    if folders::drop_target(&drag.0, &over).is_some() {
                        style.bg(highlight)
                    } else {
                        style
                    }
                })
                .drag_over::<NoteDrag>(move |style, _, _, _| style.bg(highlight))
                .on_drop(cx.listener({
                    let path = dropped.clone();
                    move |this, drag: &FolderDrag, window, cx| {
                        this.drop_folder(&drag.0, &path, window, cx);
                    }
                }))
                .on_drop(cx.listener(move |this, drag: &NoteDrag, _, cx| {
                    this.move_note(&drag.id, &dropped, cx);
                }))
                .into_any_element()
            })
            .collect()
    }

    /// The title of the folders, where one of them goes to be on the top level.
    fn render_folders_label(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let highlight = theme(window).overlay_pressed;
        let leaves = self
            .dragged
            .as_ref()
            .is_some_and(|path| cx.has_active_drag() && path.contains('/'));
        div()
            .id("folders-label")
            .flex()
            .flex_shrink_0()
            .items_center()
            .rounded(radius::SM)
            .drag_over::<FolderDrag>(move |style, drag, _, _| {
                if folders::drop_target(&drag.0, "").is_some() {
                    style.bg(highlight)
                } else {
                    style
                }
            })
            .on_drop(cx.listener(|this, drag: &FolderDrag, window, cx| {
                this.drop_folder(&drag.0, "", window, cx);
            }))
            .child(
                small_label(
                    if leaves {
                        tr("Drop here for the top level")
                    } else {
                        tr("Folders")
                    },
                    window,
                )
                .flex_1(),
            )
            .child(
                icon_button("new-folder", tr("New folder"), "PlusIcon", window)
                    .size_6()
                    .on_click(
                        cx.listener(|this, _, window, cx| this.ask_new_folder("", window, cx)),
                    ),
            )
    }

    fn render_sidebar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = theme(window);
        let rail = self.rail;
        let due = due_count(&self.library.read(cx).contents());
        let row = |id: &'static str, label, icon, active| NavRow {
            id: id.into(),
            label,
            icon,
            indent: 0,
            active,
            rail,
        };
        let shortcut = |keys: &str| {
            let modifier = if cfg!(target_os = "macos") {
                "⌘"
            } else {
                "Ctrl "
            };
            div()
                .text_size(px(11.))
                .text_color(colors.text_faint)
                .child(format!("{modifier}{keys}"))
                .into_any_element()
        };
        let folders = if rail {
            Vec::new()
        } else {
            self.render_folders(window, cx)
        };
        let dark = is_dark(window);
        div()
            .w(if rail { px(48.) } else { px(220.) })
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .px_2()
            .pb_2()
            .child(
                div()
                    .h_12()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .map(|view| {
                        if rail {
                            view.justify_center()
                        } else {
                            view.justify_end()
                        }
                    })
                    .when(!(rail && cfg!(target_os = "macos")), |view| {
                        view.child(self.sidebar_button(window, cx))
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(nav_row(
                        row("nav-search", tr("Search"), "Search01Icon", false),
                        Some(shortcut("K")),
                        window,
                        cx.listener(|this, _, window, cx| this.search(false, window, cx)),
                    ))
                    .child(self.render_new(window, cx))
                    .children(self.render_recording(window, cx))
                    .child(nav_row(
                        row(
                            "nav-tasks",
                            tr("Tasks"),
                            "ListChecksIcon",
                            self.screen == Screen::Tasks,
                        ),
                        (due > 0).then(|| count(due, colors).into_any_element()),
                        window,
                        cx.listener(|this, _, _, cx| this.show(Screen::Tasks, cx)),
                    ))
                    .child(nav_row(
                        row(
                            "nav-notes",
                            tr("Notes"),
                            "NoteIcon",
                            self.screen == Screen::Notes,
                        ),
                        None,
                        window,
                        cx.listener(|this, _, _, cx| this.show(Screen::Notes, cx)),
                    ))
                    .child(nav_row(
                        row(
                            "nav-dictations",
                            tr("Dictations"),
                            "Mic01Icon",
                            self.screen == Screen::Dictations,
                        ),
                        None,
                        window,
                        cx.listener(|this, _, _, cx| this.show(Screen::Dictations, cx)),
                    ))
                    .children(shows_captures().then(|| {
                        nav_row(
                            row(
                                "nav-captures",
                                tr("Captures"),
                                "Camera01Icon",
                                self.screen == Screen::Captures,
                            ),
                            indicator(Runs::Replay, window, cx),
                            window,
                            cx.listener(|this, _, _, cx| this.show(Screen::Captures, cx)),
                        )
                    })),
            )
            .child(
                div()
                    .id("folders")
                    .mt_3()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .when(!rail, |view| {
                        view.child(self.render_folders_label(window, cx))
                    })
                    .children(folders)
                    .child(if rail {
                        div().h(px(1.)).my_1().bg(colors.border_muted)
                    } else {
                        small_label(tr("Library"), window).mt_3()
                    })
                    .child(nav_row(
                        row(
                            "nav-contacts",
                            tr("Contacts"),
                            "UsersIcon",
                            self.screen == Screen::Contacts,
                        ),
                        None,
                        window,
                        cx.listener(|this, _, _, cx| this.show(Screen::Contacts, cx)),
                    ))
                    .child(nav_row(
                        row(
                            "nav-templates",
                            tr("Note templates"),
                            "FileTextIcon",
                            self.screen == Screen::Templates,
                        ),
                        None,
                        window,
                        cx.listener(|this, _, _, cx| this.show(Screen::Templates, cx)),
                    ))
                    .child(nav_row(
                        row(
                            "nav-insights",
                            tr("Insights"),
                            "ChartLineData01Icon",
                            self.screen == Screen::Insights,
                        ),
                        None,
                        window,
                        cx.listener(|this, _, _, cx| this.show(Screen::Insights, cx)),
                    ))
                    .child(nav_row(
                        row(
                            "nav-automations",
                            tr("Automations"),
                            "ZapIcon",
                            self.screen == Screen::Automations,
                        ),
                        None,
                        window,
                        cx.listener(|this, _, _, cx| this.show(Screen::Automations, cx)),
                    ))
                    .children(screen_history(cx).map(|_| {
                        nav_row(
                            row(
                                "nav-screen-memory",
                                tr("Screen memory"),
                                "Clock01Icon",
                                self.screen == Screen::Memory,
                            ),
                            indicator(Runs::Memory, window, cx),
                            window,
                            cx.listener(|this, _, _, cx| this.show(Screen::Memory, cx)),
                        )
                    })),
            )
            .child(nav_row(
                row(
                    "nav-trash",
                    tr("Trash"),
                    "TrashIcon",
                    self.screen == Screen::Trash,
                ),
                None,
                window,
                cx.listener(|this, _, _, cx| this.show(Screen::Trash, cx)),
            ))
            .children((!rail).then(|| super::updates::card(window, cx)).flatten())
            .child(
                div()
                    .pt_1()
                    .flex()
                    .gap_1()
                    .when(rail, |view| view.flex_col().items_center())
                    .child(
                        icon_button(
                            "theme",
                            if dark {
                                tr("Use the light theme")
                            } else {
                                tr("Use the dark theme")
                            },
                            if dark { "Sun01Icon" } else { "MoonIcon" },
                            window,
                        )
                        .on_click(|_, window, cx| switch_theme(window, cx)),
                    )
                    .child(
                        icon_button("nav-settings", tr("Settings"), "Settings02Icon", window)
                            .on_click(
                                cx.listener(|this, _, _, cx| this.show(Screen::Settings, cx)),
                            ),
                    ),
            )
    }

    fn render_new(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let new_note = cx.listener(|this, _, window, cx| this.new_note(false, window, cx));
        div()
            .flex()
            .gap(px(6.))
            .when(self.rail, |view| view.flex_col().items_center())
            .child(if self.rail {
                icon_button("nav-new-note", tr("New note"), "NoteEditIcon", window)
                    .on_click(new_note)
            } else {
                button("nav-new-note", tr("New note"), "NoteEditIcon", window)
                    .flex_1()
                    .on_click(new_note)
            })
            .child(
                primary_icon_button(
                    "nav-record",
                    tr("Record a meeting"),
                    "AudioWaveformIcon",
                    window,
                )
                .on_click(cx.listener(|this, _, window, cx| this.record(window, cx))),
            )
    }

    /// The meeting being recorded, which can be stopped from any screen.
    fn render_recording(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let id = recorder(cx).read(cx).note()?.to_owned();
        let contents = self.library.read(cx).contents();
        let title = contents
            .notes
            .iter()
            .find(|note| note.id == id)
            .map(|note| note.title.as_str())
            .unwrap_or_default();
        let row = record::sidebar_row(title_or_untitled(title), self.rail, window, cx);
        Some(row.on_click(cx.listener(move |this, _, window, cx| {
            this.show(Screen::Notes, cx);
            this.open_note(id.clone(), false, window, cx);
        })))
    }

    fn sidebar_button(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        icon_button(
            "toggle-sidebar",
            if self.rail {
                tr("Show sidebar")
            } else {
                tr("Hide sidebar")
            },
            if self.rail {
                "ViewSidebarLeftIcon"
            } else {
                "SidebarLeftIcon"
            },
            window,
        )
        .on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar(cx)))
    }

    /// On macOS the app stays in the menu bar.
    fn quit(&mut self, _: &Quit, window: &mut Window, cx: &mut Context<Self>) {
        if cfg!(target_os = "macos") {
            self.close(window, cx);
        } else {
            main_window::quit(cx);
        }
    }

    fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.rail = !self.rail;
        view_state::set_sidebar_wide(!self.rail, cx);
        cx.notify();
    }
}

pub fn set_up_again(cx: &mut App) {
    main_window::show(|shell, window, cx| shell.set_up(true, window, cx), cx);
}

/// Whether something can be captured or annotated on this computer.
fn shows_captures() -> bool {
    capture::available() || annotate::available()
}

fn switch_theme(window: &Window, cx: &mut App) {
    let next = if is_dark(window) { "light" } else { "dark" };
    preferences(cx).update(cx, |it, cx| it.set([("theme", next.into())], cx));
}

#[cfg(test)]
impl Shell {
    pub(super) fn settings(&self) -> &Entity<SettingsView> {
        &self.settings
    }

    pub(super) fn setup(&self) -> Option<Entity<Onboarding>> {
        Some(self.setup.as_ref()?.0.clone())
    }

    pub(super) fn open_view(&self) -> Option<Entity<NoteView>> {
        self.note.clone()
    }

    pub(super) fn open_folder(&self) -> Option<Entity<FolderPage>> {
        self.folder.as_ref().map(|(page, _)| page.clone())
    }

    pub(super) fn dictations(&self) -> &Entity<DictationsView> {
        &self.dictations
    }

    pub(super) fn captures(&self) -> &Entity<CapturesView> {
        &self.captures
    }

    pub(super) fn recent_notes(&self) -> Vec<String> {
        self.recent.clone()
    }

    pub(super) fn library(&self) -> &Entity<Library> {
        &self.library
    }

    pub(super) fn open_text(&self, cx: &App) -> Option<std::sync::Arc<str>> {
        self.note.as_ref()?.read(cx).text(cx)
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme(window);
        if lock::is_app_locked(cx) {
            // The pages aren't drawn, so nothing in them can be read or pressed.
            return div()
                .size_full()
                .track_focus(&self.focus)
                .font_family(SANS)
                .text_color(colors.text_base)
                .on_action(cx.listener(Self::quit))
                .child(lock_screen(window, cx))
                .child(self.overlays.clone());
        }
        if let Some((setup, _)) = &self.setup {
            return div()
                .size_full()
                .track_focus(&self.focus)
                .font_family(SANS)
                .text_size(px(13.))
                .text_color(colors.text_base)
                .on_action(cx.listener(Self::quit))
                .child(setup.clone())
                .child(self.overlays.clone());
        }
        let mode = self.chat.read(cx).mode();
        let content = match (self.screen.clone(), &self.note) {
            _ if self.review.is_some() => {
                let page = self.review.as_ref().map(|(page, _)| page.clone());
                div().size_full().children(page).into_any_element()
            }
            _ if self.changelog.is_some() => {
                let page = self.changelog.as_ref().map(|(page, _)| page.clone());
                div().size_full().children(page).into_any_element()
            }
            (Screen::Insights, _) => self.insights.clone().into_any_element(),
            (Screen::Tasks, _) => self.tasks.clone().into_any_element(),
            (Screen::Trash, _) => self.trash.clone().into_any_element(),
            (Screen::Memory, _) => self.screen_memory.clone().into_any_element(),
            (Screen::CodingAgent, _) => self.coding_agent.clone().into_any_element(),
            (Screen::Dictations, _) => self.dictations.clone().into_any_element(),
            (Screen::Captures, _) => self.captures.clone().into_any_element(),
            (Screen::Contacts, _) => self.contacts.clone().into_any_element(),
            (Screen::Templates, _) => self.templates.clone().into_any_element(),
            (Screen::Automations, _) => self.automations.clone().into_any_element(),
            (Screen::Settings, _) => self.settings.clone().into_any_element(),
            (Screen::Folder(path), _) if !self.reading => {
                self.folder_page(&path, window, cx).into_any_element()
            }
            (_, Some(note)) => note.clone().into_any_element(),
            _ => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(empty_state(
                    "NoteIcon",
                    tr("Pick a note from the list, or start a new one."),
                    None,
                    window,
                ))
                .into_any_element(),
        };
        div()
            .size_full()
            .flex()
            .track_focus(&self.focus)
            .bg(colors.bg_page)
            .font_family(SANS)
            .text_size(px(13.))
            .text_color(colors.text_base)
            .capture_key_down(cx.listener(Self::palette_key))
            .capture_any_mouse_down(|_, window, _| focus::by_mouse(window))
            .on_key_down(|event, window, cx| {
                if focus::step(event, None, window, cx) {
                    cx.stop_propagation();
                }
            })
            .on_action(cx.listener(|this, _: &Search, window, cx| this.search(false, window, cx)))
            .on_action(cx.listener(|this, _: &NewNote, window, cx| {
                this.new_note(false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| this.toggle_sidebar(cx)))
            .on_action(cx.listener(|this, _: &ToggleChat, window, cx| {
                this.chat.update(cx, |chat, cx| chat.toggle(window, cx));
            }))
            .on_action(cx.listener(|this, _: &OpenSettings, _, cx| this.show(Screen::Settings, cx)))
            .on_action(cx.listener(Self::quit))
            // What an open note doesn't take becomes a note of its own.
            .group(WINDOW)
            .on_drop(cx.listener(|_, dropped: &ExternalPaths, _, cx| {
                let files = dropped.paths().iter().filter(|path| is_recording(path));
                let files: Vec<_> = files.cloned().collect();
                if !files.is_empty() {
                    importer(cx).update(cx, |importer, cx| importer.import(files, None, cx));
                }
            }))
            .child(self.render_sidebar(window, cx))
            .when(
                matches!(self.screen, Screen::Notes | Screen::Folder(_)),
                |view| view.child(self.notes.clone()),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    // The other screens with a list draw this around their page.
                    .when(
                        self.changelog.is_some()
                            || self.review.is_some()
                            || !matches!(
                                self.screen,
                                Screen::Automations
                                    | Screen::Captures
                                    | Screen::Contacts
                                    | Screen::Dictations
                                    | Screen::Templates
                                    | Screen::Settings
                            ),
                        |view| {
                            view.bg(colors.bg_base)
                                .border_l_1()
                                .border_color(colors.border_muted)
                        },
                    )
                    .child(content)
                    .children(self.render_ask(window, cx))
                    .when(mode == Mode::Floating && self.review.is_none(), |view| {
                        view.child(self.chat.clone())
                    }),
            )
            .when(mode == Mode::Panel, |view| {
                view.child(self.render_chat_panel(window, cx))
            })
            .child(render_drop_hint(window))
            .child(self.overlays.clone())
    }
}

fn render_drop_hint(window: &Window) -> impl IntoElement + use<> {
    let colors = theme(window);
    div()
        .absolute()
        .bottom_6()
        .left_0()
        .right_0()
        .flex()
        .justify_center()
        .invisible()
        .group_drag_over::<ExternalPaths>(WINDOW, |view| view.visible())
        .child(
            floating(window)
                .px_4()
                .py_3()
                .flex()
                .items_center()
                .gap_3()
                .text_size(px(14.))
                .child(icon("AudioWaveformIcon", px(20.), colors.icon_muted))
                .child(tr(
                    "Drop audio or video outside a note to transcribe it as a new note",
                )),
        )
}
