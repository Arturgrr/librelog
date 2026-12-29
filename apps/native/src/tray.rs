//! The icon in the menu bar or the tray, where the app keeps running after its
//! window is closed.

#[cfg(test)]
mod tests;

use std::{rc::Rc, time::Duration};

use anlg_capture_engine::{CaptureEntry, CaptureKind};
use anlg_capture_runtime::{Action, LibraryItem, Mode, Output};
use anlg_tray::{Item, Look, Symbol, Tray, title};
use chrono::{Local, TimeZone as _};
use futures::{FutureExt as _, StreamExt as _, channel::mpsc};
use gpui::{
    App, AppContext as _, ClipboardItem, Context, Entity, Global, SharedString, Subscription, Task,
};

use crate::{
    capture::{self, CaptureNews, captures},
    dictation::{self, dictation},
    dock,
    hotkeys::RecordableKeys,
    i18n::{date_text, fill, time_text, tr},
    library::Live,
    lock::{Locks, is_app_locked},
    main_window,
    preferences::preferences,
    recorder::{Phase, recorder},
    screen_history::{MemoryPhase, ReplayPhase, screen_history},
    store::{self, RecentDictation, Store, preset_in_use, presets},
    updates::{Status, updates},
    views::settings::{Page, add_to_dictionary, open_settings},
};

const DICTATIONS: usize = 5;
const CAPTURES: usize = 8;
/// Characters of a dictation in the menu.
const PREVIEW: usize = 40;
/// The pictures of a recording.
const FRAME: Duration = Duration::from_millis(250);
const UNTITLED: [&str; 4] = [
    "untitled",
    "untitled event",
    "untitled meeting",
    "untitled note",
];

/// The icon of the computer, or one that a test looks at.
pub trait Bar {
    fn show(&mut self, look: &Look);
    fn set_menu(&mut self, menu: Vec<Item>);
}

impl Bar for Tray {
    fn show(&mut self, look: &Look) {
        Self::show(self, look);
    }

    fn set_menu(&mut self, menu: Vec<Item>) {
        Self::set_menu(self, menu);
    }
}

pub type Picks = mpsc::UnboundedSender<String>;
type Make = Rc<dyn Fn(&Look, Vec<Item>, Picks) -> Option<Box<dyn Bar>>>;

/// What the menu and the icon say.
#[derive(Clone, Debug, Default, PartialEq)]
struct Facts {
    recording: Option<Recording>,
    /// `None` hides them.
    dictations: Option<Vec<(String, String)>>,
    captures: Option<Vec<(String, String)>>,
    /// The presets and the one in use, when there is more than one.
    presets: Option<(Vec<String>, Option<usize>)>,
    pastes_last: bool,
    /// The microphone is listened to for the phrase that starts a dictation.
    wake_word: bool,
    /// The replay runs, or holds back for now.
    replay: bool,
    /// None while it is off.
    memory: Option<Memory>,
    shortcuts_paused: bool,
    private: bool,
    locked: bool,
    update: Update,
}

/// What its item for new versions does.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Update {
    /// An administrator turned them off.
    #[default]
    Hidden,
    Look,
    Downloading,
    Restart,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Recording {
    paused: bool,
    /// Something is wrong with it.
    degraded: bool,
    title: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Memory {
    is_on: bool,
    /// By the person, and not by what is in front.
    paused: bool,
}

/// What it reads from the database.
#[derive(Default, PartialEq)]
struct Kept {
    title: String,
    dictations: Vec<RecentDictation>,
}

pub struct TrayIcon {
    make: Make,
    picks: Picks,
    bar: Option<Box<dyn Bar>>,
    look: Look,
    menu: Vec<Item>,
    note: Option<String>,
    kept: Entity<Live<Kept>>,
    captures: Vec<CaptureEntry>,
    /// Whether the desktop shows icons at all, once it said so.
    host: Option<bool>,
    frames: Option<Task<()>>,
    frame: usize,
    _subscriptions: Vec<Subscription>,
}

struct Installed(Entity<TrayIcon>);

impl Global for Installed {}

pub fn tray(cx: &App) -> Option<Entity<TrayIcon>> {
    Some(cx.try_global::<Installed>()?.0.clone())
}

/// The icon of this computer.
pub fn of_the_computer(look: &Look, menu: Vec<Item>, picks: Picks) -> Option<Box<dyn Bar>> {
    let picked = move |id| {
        let _ = picks.unbounded_send(id);
    };
    match Tray::new("librelog", look, menu, picked) {
        Ok(tray) => Some(Box::new(tray)),
        Err(error) => {
            tracing::warn!(%error, "the tray icon can't show");
            None
        }
    }
}

pub fn install(
    make: impl Fn(&Look, Vec<Item>, Picks) -> Option<Box<dyn Bar>> + 'static,
    cx: &mut App,
) {
    let (picks, mut picked) = mpsc::unbounded::<String>();
    let kept = Live::new(&["sessions", "dictation_history"], |db| load(db, None), cx);
    let icon = cx.new(|cx| {
        let mut subscriptions = vec![
            cx.observe(&preferences(cx), |this: &mut TrayIcon, _, cx| {
                this.refresh(cx)
            }),
            cx.observe(&recorder(cx), |this, _, cx| this.recorded(cx)),
            cx.observe(&kept, |this, _, cx| this.refresh(cx)),
            cx.observe_global::<Locks>(|this, cx| this.refresh(cx)),
        ];
        if let Some(updates) = updates(cx) {
            subscriptions.push(cx.observe(&updates, |this, _, cx| this.refresh(cx)));
        }
        if dictation::is_installed(cx) {
            subscriptions.push(cx.observe(&dictation(cx), |this, _, cx| this.refresh(cx)));
        }
        if capture::available() {
            subscriptions.push(cx.subscribe(&captures(cx), |this, _, event, cx| {
                if let CaptureNews::Changed { .. } = event {
                    this.list_captures(cx);
                }
            }));
        }
        if let Some(history) = screen_history(cx) {
            subscriptions.push(cx.observe(&history, |this, _, cx| this.refresh(cx)));
        }
        cx.spawn(async move |this, cx| {
            while let Some(id) = picked.next().await {
                let known = this.update(cx, |this: &mut TrayIcon, cx| this.pick(id.as_str(), cx));
                if known.is_err() {
                    return;
                }
            }
        })
        .detach();
        TrayIcon {
            make: Rc::new(make),
            picks,
            bar: None,
            look: Look::default(),
            menu: Vec::new(),
            note: None,
            kept,
            captures: Vec::new(),
            host: cfg!(not(target_os = "linux")).then_some(true),
            frames: None,
            frame: 0,
            _subscriptions: subscriptions,
        }
    });
    cx.set_global(Installed(icon.clone()));
    icon.update(cx, |icon, cx| {
        icon.list_captures(cx);
        icon.refresh(cx);
    });
}

/// Follows whether the desktop shows icons, and the colours of its panel.
#[cfg(target_os = "linux")]
pub fn follow_the_desktop(cx: &mut App) {
    use anlg_tray::linux_theme;

    enum News {
        Host(Option<bool>),
        Colours,
    }

    let (tell, mut news) = mpsc::unbounded();
    let runtime = cx.global::<Store>().runtime();
    runtime.spawn({
        let tell = tell.clone();
        async move {
            let _ = tell.unbounded_send(News::Host(
                anlg_desktop_portal::status_notifier_host().await,
            ));
            anlg_desktop_portal::watch_status_notifier_host(move |host| {
                let _ = tell.unbounded_send(News::Host(host));
            })
            .await;
        }
    });
    linux_theme::guess();
    runtime.spawn(linux_theme::watch(move || {
        let _ = tell.unbounded_send(News::Colours);
    }));
    cx.spawn(async move |cx| {
        while let Some(news) = news.next().await {
            cx.update(|cx| {
                let Some(icon) = tray(cx) else {
                    return;
                };
                icon.update(cx, |icon, cx| match news {
                    News::Host(host) => icon.found_host(host, cx),
                    News::Colours => icon.draw_again(),
                });
            });
        }
    })
    .detach();
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Closing {
    /// The app ends with its window.
    Ends,
    /// It goes on, and something brings the window back.
    Hides,
    /// Nothing would bring it back.
    Minimizes,
}

/// What closing the window does.
pub fn closing(cx: &App) -> Closing {
    let Some(icon) = tray(cx).filter(|_| !main_window::is_quitting(cx)) else {
        return Closing::Ends;
    };
    if cfg!(target_os = "macos") || icon.read(cx).brings_back() {
        Closing::Hides
    } else {
        Closing::Minimizes
    }
}

/// Whether the desktop said that it shows no icons.
pub fn is_out_of_sight(cx: &App) -> bool {
    tray(cx).is_some_and(|icon| icon.read(cx).host == Some(false))
}

fn load(
    db: std::sync::Arc<anlg_db_core::Db>,
    note: Option<String>,
) -> futures::future::BoxFuture<'static, anyhow::Result<Kept>> {
    async move {
        let title = match note {
            Some(note) => store::title_of(&db, &note).await?,
            None => String::new(),
        };
        Ok(Kept {
            title,
            dictations: store::recent_dictations(&db, None, DICTATIONS).await?,
        })
    }
    .boxed()
}

impl TrayIcon {
    /// An icon that shows, which opens the window again.
    pub fn brings_back(&self) -> bool {
        self.bar.is_some() && self.host == Some(true)
    }

    pub fn found_host(&mut self, host: Option<bool>, cx: &mut Context<Self>) {
        let Some(host) = host else {
            return;
        };
        self.host = Some(host);
        // It started without a window, or the icon went away.
        if !host && main_window::window(cx).is_none() {
            main_window::show(|_, _, _| {}, cx);
        }
        cx.notify();
    }

    #[cfg(target_os = "linux")]
    fn draw_again(&mut self) {
        if let Some(bar) = &mut self.bar {
            bar.show(&self.look);
        }
    }

    fn facts(&self, cx: &App) -> Facts {
        let settings = preferences(cx).read(cx).settings();
        let recorder = recorder(cx).read(cx);
        let runs = !matches!(recorder.phase(), Phase::Idle | Phase::Starting);
        let kept = self.kept.read(cx).value();
        let locked = is_app_locked(cx);
        let title = kept.title.trim();
        let history = screen_history(cx).map(|history| history.read(cx).status().clone());
        let memory = history.as_ref().map(|it| &it.memory);
        let is_named = !title.is_empty()
            && !UNTITLED.contains(&&*title.to_lowercase())
            && title != &*tr("Untitled");
        Facts {
            recording: runs.then(|| Recording {
                paused: recorder.paused(),
                degraded: recorder.hindrance().is_some(),
                title: (is_named && !locked).then(|| title.to_owned()),
            }),
            dictations: settings.is_on("dictation_enabled").then(|| {
                let texts = kept
                    .dictations
                    .iter()
                    .filter(|it| !it.text.trim().is_empty());
                texts.map(|it| (it.id.clone(), preview(&it.text))).collect()
            }),
            captures: (capture::available() && settings.is_on("capture_enabled")).then(|| {
                let entries = self.captures.iter().filter(|_| !locked);
                entries.map(|it| (it.id.clone(), named(it))).collect()
            }),
            presets: Some(presets(&settings))
                .filter(|list| settings.is_on("dictation_enabled") && list.len() > 1)
                .map(|list| {
                    let names = list.iter().map(|preset| preset.label().into());
                    (names.collect(), preset_in_use(&settings, &list))
                }),
            // Elsewhere, clicking the icon takes the focus from the app that
            // the text would go to.
            pastes_last: cfg!(target_os = "macos")
                && settings.is_on("dictation_enabled")
                && settings.is_on("dictation_paste_last_enabled"),
            wake_word: dictation::is_installed(cx) && dictation(cx).read(cx).wake_state().listens(),
            replay: history
                .as_ref()
                .is_some_and(|it| matches!(it.replay.phase, ReplayPhase::On | ReplayPhase::Held)),
            memory: memory
                .filter(|it| matches!(it.phase, MemoryPhase::On | MemoryPhase::Held))
                .map(|it| Memory {
                    is_on: it.phase == MemoryPhase::On,
                    paused: it.paused,
                }),
            shortcuts_paused: cx
                .try_global::<RecordableKeys>()
                .is_some_and(|keys| keys.0.paused()),
            private: settings.is_on("privacy_mode"),
            locked,
            update: updates(cx).map_or(Update::Hidden, |updates| match updates.read(cx).status() {
                Status::Downloading(_) => Update::Downloading,
                Status::Ready => Update::Restart,
                _ => Update::Look,
            }),
        }
    }

    fn recorded(&mut self, cx: &mut Context<Self>) {
        let note = recorder(cx).read(cx).note().map(str::to_owned);
        if note != self.note {
            self.note = note.clone();
            self.kept.update(cx, |kept, cx| {
                kept.read_with(move |db| load(db, note.clone()), cx);
            });
        }
        self.refresh(cx);
    }

    /// Draws what changed.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let wanted = preferences(cx).read(cx).settings().is_on("show_tray_icon");
        if !wanted {
            self.bar = None;
            self.frames = None;
            dock::follow(cx);
            return;
        }
        let facts = self.facts(cx);
        let moves = facts.recording.as_ref().is_some_and(|it| !it.degraded);
        if !moves {
            self.frames = None;
            self.frame = 0;
        } else if self.frames.is_none() {
            self.frames = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(FRAME).await;
                    let known = this.update(cx, |this, cx| {
                        this.frame += 1;
                        this.refresh(cx);
                    });
                    if known.is_err() {
                        return;
                    }
                }
            }));
        }
        let elapsed = recorder(cx).read(cx).elapsed();
        let (look, menu) = (look(&facts, elapsed, self.frame), menu(&facts));
        match &mut self.bar {
            Some(bar) => {
                if look != self.look {
                    bar.show(&look);
                }
                if menu != self.menu {
                    bar.set_menu(menu.clone());
                }
            }
            None => {
                self.bar = (self.make)(&look, menu.clone(), self.picks.clone());
                dock::follow(cx);
            }
        }
        (self.look, self.menu) = (look, menu);
    }

    fn list_captures(&mut self, cx: &mut Context<Self>) {
        if !capture::available() {
            return;
        }
        let list = captures(cx).read(cx).list(cx);
        cx.spawn(async move |this, cx| {
            let Ok(list) = list.await else {
                return;
            };
            let captures = list.into_iter().filter_map(|item| match item {
                LibraryItem::Capture(capture) => Some(capture),
                LibraryItem::Annotation(_) => None,
            });
            let captures = captures.take(CAPTURES).collect();
            let _ = this.update(cx, |this, cx| {
                this.captures = captures;
                this.refresh(cx);
            });
        })
        .detach();
    }

    fn pick(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(id) = id.strip_prefix("dictation:") {
            self.copy_dictation(id, cx);
            return;
        }
        if let Some(id) = id.strip_prefix("capture:") {
            self.open_capture(id, cx);
            return;
        }
        if let Some(at) = id.strip_prefix("preset:") {
            if let Ok(at) = at.parse() {
                dictation(cx).update(cx, |it, cx| it.choose_preset(at, cx));
            }
            // The click changed the mark of the item, and the switch may wait.
            self.menu.clear();
            self.refresh(cx);
            return;
        }
        match id {
            "open" => main_window::show(|_, _, _| {}, cx),
            "start" => start_meeting(cx),
            "pause" => recorder(cx).update(cx, |recorder, cx| recorder.toggle_pause(cx)),
            "area" => take(Action::Screenshot(Mode::Area), cx),
            "record" => take(Action::Record(Output::Mp4), cx),
            "replay" => {
                if let Some(history) = screen_history(cx) {
                    history.read(cx).save_replay();
                }
            }
            "memory" => {
                if let Some(history) = screen_history(cx) {
                    history.read(cx).toggle_pause();
                }
            }
            "paste" => dictation(cx).update(cx, |it, cx| it.paste_last(false, cx)),
            "paste-one" => dictation(cx).update(cx, |it, cx| it.paste_last(true, cx)),
            "dictionary" => add_selected_to_dictionary(cx),
            "wake-word" => {
                let off = [("dictation_wake_word", false.into())];
                preferences(cx).update(cx, |it, cx| it.set(off, cx));
            }
            "shortcuts" => self.pause_shortcuts(cx),
            "private" => {
                let on = !preferences(cx).read(cx).settings().is_on("privacy_mode");
                preferences(cx).update(cx, |it, cx| it.set([("privacy_mode", on.into())], cx));
            }
            "update" => update(cx),
            "settings" => show_settings(Page::General, cx),
            "hide" => {
                if let Some(main) = main_window::window(cx) {
                    cx.defer(move |cx| {
                        let _ = main.update(cx, |shell, window, cx| shell.close(window, cx));
                    });
                }
            }
            "quit" => main_window::show(|shell, window, cx| shell.ask_to_quit(window, cx), cx),
            _ => {}
        }
    }

    fn pause_shortcuts(&mut self, cx: &mut Context<Self>) {
        let Some(keys) = cx.try_global::<RecordableKeys>() else {
            return;
        };
        let changed = keys.0.pause(!keys.0.paused());
        self.refresh(cx);
        cx.background_spawn(changed).detach();
    }

    fn copy_dictation(&self, id: &str, cx: &mut Context<Self>) {
        let kept = self.kept.read(cx).value();
        let text = kept.dictations.iter().find(|it| it.id == id);
        let Some(text) = text.map(|it| it.text.clone()) else {
            say(tr("This dictation is no longer in your history."), true, cx);
            return;
        };
        if !capture::available() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            say(tr("Copied to clipboard"), false, cx);
            return;
        }
        // Without the focus, only this can on Wayland.
        let copied = captures(cx).read(cx).copy_text(text, cx);
        cx.spawn(async move |_, cx| {
            let done = copied.await;
            cx.update(|cx| match done {
                Ok(()) => say(tr("Copied to clipboard"), false, cx),
                Err(error) => say(error, true, cx),
            });
        })
        .detach();
    }

    fn open_capture(&self, id: &str, cx: &mut Context<Self>) {
        let Some(entry) = self.captures.iter().find(|it| it.id == id).cloned() else {
            say(tr("This one is no longer in your captures."), true, cx);
            return;
        };
        cx.defer(move |cx| {
            let opened = captures(cx).update(cx, |captures, cx| {
                if entry.kind == CaptureKind::Screenshot {
                    let edited = captures.edit(entry, cx);
                    edited.map_err(|error| error.to_string().into())
                } else {
                    captures.open(entry.path.as_ref(), cx)
                }
            });
            if let Err(error) = opened {
                say(error, true, cx);
            }
        });
    }
}

/// Says it in the window, if it is open.
fn say(text: SharedString, failed: bool, cx: &mut App) {
    if let Some(main) = main_window::window(cx) {
        cx.defer(move |cx| {
            let _ = main.update(cx, |shell, _, cx| shell.say(text, failed, cx));
        });
    }
}

/// Restarts into the version that waits, or looks for one.
pub fn update(cx: &mut App) {
    let Some(updates) = updates(cx) else {
        return;
    };
    updates.update(cx, |updates, cx| {
        if *updates.status() == Status::Ready {
            updates.restart(cx);
        } else {
            main_window::show(|_, _, _| {}, cx);
            updates.check_and_say(cx);
        }
    });
}

fn take(action: Action, cx: &mut App) {
    captures(cx).update(cx, |captures, cx| captures.capture(action, cx));
}

/// Opens the Dictionary with the text that is selected in the app in front, read
/// before the window takes the focus from it.
fn add_selected_to_dictionary(cx: &mut App) {
    if !dictation::is_installed(cx) {
        show_settings(Page::Dictionary, cx);
        return;
    }
    let selected = dictation(cx).update(cx, |it, cx| it.selected_text(cx));
    cx.spawn(async move |cx| {
        let selected = selected.await.unwrap_or_default();
        cx.update(|cx| main_window::show(move |_, _, cx| add_to_dictionary(&selected, cx), cx));
    })
    .detach();
}

fn show_settings(page: Page, cx: &mut App) {
    main_window::show(move |_, _, cx| open_settings(page, None, cx), cx);
}

/// Records a new note, without bringing the window forward.
pub fn start_meeting(cx: &mut App) {
    if recorder(cx).read(cx).phase() != Phase::Idle {
        return;
    }
    let made = cx
        .global::<Store>()
        .spawn(|db| async move { store::create_note(&db, "").await });
    cx.spawn(async move |cx| {
        let made = made.await;
        cx.update(|cx| match made {
            Ok(Ok(note)) => {
                recorder(cx).update(cx, |recorder, cx| recorder.start(note.clone(), cx));
                if is_app_locked(cx) {
                    main_window::show(|shell, window, cx| shell.show_note(note, window, cx), cx);
                } else if let Some(main) = main_window::window(cx) {
                    let _ = main.update(cx, |shell, window, cx| shell.show_note(note, window, cx));
                }
            }
            failed => {
                tracing::error!(?failed, "could not create a note to record");
                main_window::show(
                    |shell, _, cx| shell.say(tr("Could not create the note."), true, cx),
                    cx,
                );
            }
        });
    })
    .detach();
}

/// One line, cut with an ellipsis.
fn preview(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= PREVIEW {
        return line;
    }
    let cut: String = line.chars().take(PREVIEW - 1).collect();
    format!("{}…", cut.trim_end())
}

fn named(entry: &CaptureEntry) -> String {
    let kind = match entry.kind {
        CaptureKind::Screenshot => tr("Picture"),
        CaptureKind::Video => tr("Video"),
        CaptureKind::Gif => tr("GIF"),
    };
    let date = Local.timestamp_millis_opt(entry.created_ms).single();
    let date = date.unwrap_or_default().naive_local();
    format!(
        "{kind} · {}, {}",
        date_text(date.date()),
        time_text(date.time())
    )
}

fn look(facts: &Facts, elapsed: Duration, frame: usize) -> Look {
    let Some(recording) = &facts.recording else {
        let mut tooltip = "Librelog".to_owned();
        if facts.private {
            tooltip = format!("{tooltip} · {}", tr("Privacy Mode"));
        }
        let runs = match facts.memory {
            Some(Memory { is_on: true, .. }) => Some(tr("Screen memory is on")),
            Some(_) => Some(tr("Screen memory is paused")),
            None => facts.replay.then(|| tr("Replay is on")),
        };
        if facts.wake_word {
            tooltip = format!("{tooltip} · {}", tr("Listening for Wake Word"));
        }
        if let Some(runs) = runs {
            tooltip = format!("{tooltip} · {runs}");
        }
        return Look {
            tooltip,
            ..Look::default()
        };
    };
    let time = title::format_elapsed(elapsed);
    let mut tooltip = fill(tr("Recording {time}"), "time", &time).to_string();
    if let Some(title) = &recording.title {
        tooltip = format!("{tooltip} · {title}");
    }
    Look {
        symbol: if recording.degraded {
            Symbol::Degraded
        } else {
            Symbol::Recording(frame)
        },
        title: title::menu_bar_title(true, recording.title.as_deref(), Some(elapsed)),
        tooltip,
    }
}

fn menu(facts: &Facts) -> Vec<Item> {
    let action = |id: &str, label: SharedString| Item::action(id, label);
    let recent =
        |id: &str, label: SharedString, nothing: SharedString, list: &[(String, String)]| {
            let mut items: Vec<_> = list
                .iter()
                .map(|(it, name)| Item::action(format!("{id}:{it}"), name))
                .collect();
            if items.is_empty() {
                items.push(Item::action("nothing", nothing).enabled(false));
            }
            Item::Menu {
                label: label.into(),
                items,
            }
        };
    let mut menu = vec![
        action("open", fill(tr("Open {app}"), "app", "Librelog")),
        action("start", tr("Start a new meeting")).enabled(facts.recording.is_none()),
    ];
    if let Some(recording) = &facts.recording {
        let label = if recording.paused {
            tr("Resume Meeting")
        } else {
            tr("Pause Meeting")
        };
        menu.push(action("pause", label));
    }
    if facts.pastes_last {
        menu.push(action("paste", tr("Paste last dictation")));
        menu.push(action("paste-one", tr("Paste a Dictation…")));
    }
    if let Some(dictations) = &facts.dictations {
        menu.push(recent(
            "dictation",
            tr("Copy recent dictation"),
            tr("No recent dictations"),
            dictations,
        ));
    }
    if let Some(captures) = &facts.captures {
        let nothing = if facts.locked {
            tr("Unlock Librelog to see your captures")
        } else {
            tr("No captures yet")
        };
        menu.push(action("area", tr("Capture Area")));
        menu.push(action("record", tr("Record Screen")));
        menu.push(recent("capture", tr("Recent captures"), nothing, captures));
    }
    if facts.replay {
        menu.push(action("replay", tr("Save the Last 15 Seconds")));
    }
    if let Some(memory) = facts.memory {
        let label = if memory.paused {
            tr("Resume Screen Memory")
        } else {
            tr("Pause Screen Memory")
        };
        menu.push(action("memory", label));
    }
    if let Some((names, used)) = &facts.presets {
        let items = names.iter().enumerate().map(|(at, name)| Item::Check {
            id: format!("preset:{at}"),
            label: name.clone(),
            on: *used == Some(at),
        });
        menu.push(Item::Menu {
            label: tr("Dictation preset").into(),
            items: items.collect(),
        });
    }
    menu.push(action("dictionary", tr("Add to Dictionary…")));
    menu.push(action(
        "shortcuts",
        if facts.shortcuts_paused {
            tr("Resume Shortcuts")
        } else {
            tr("Pause Shortcuts")
        },
    ));
    menu.push(Item::Check {
        id: "private".into(),
        label: tr("Privacy Mode").into(),
        on: facts.private,
    });
    if facts.wake_word {
        menu.push(Item::Check {
            id: "wake-word".into(),
            label: tr("Listening for Wake Word").into(),
            on: true,
        });
    }
    menu.push(action("settings", tr("Settings")));
    let update = match facts.update {
        Update::Hidden => None,
        Update::Look => Some((tr("Check for Updates"), true)),
        Update::Downloading => Some((tr("Downloading..."), false)),
        Update::Restart => Some((tr("Restart to Apply Update"), true)),
    };
    menu.extend(update.map(|(label, on)| action("update", label).enabled(on)));
    menu.push(Item::Separator);
    let version = format!("v{}", crate::identity::VERSION);
    menu.push(Item::action("version", version).enabled(false));
    menu.push(Item::Separator);
    menu.push(action("hide", tr("Hide")));
    menu.push(action("quit", tr("Quit Completely…")));
    menu
}
