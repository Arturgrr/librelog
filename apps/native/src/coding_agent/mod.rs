//! Coding agents that work inside the app, each in a terminal of its own that
//! keeps what it printed while another page is open.

pub mod screen;
mod spoken;
#[cfg(all(unix, any(test, feature = "test-support")))]
pub mod testing;
#[cfg(all(test, unix))]
mod tests;

use std::{path::PathBuf, sync::Arc, sync::mpsc, thread, time::Duration};

use anlg_agent_access::get_meeting_export;
pub use anlg_agent_terminal::CodingAgent;
use anlg_agent_terminal::{OpenTerminal, TerminalEvent, Terminals};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use futures::{StreamExt as _, channel::mpsc::unbounded};
use gpui::{App, AppContext as _, Context, Entity, EventEmitter, Global, SharedString, Task};

use self::screen::{Printed, Screen, Size};
pub use self::spoken::{SHORTCUT, install as install_spoken, toggle};
use crate::{
    i18n::{fill, tr},
    main_window,
    notices::{self, Answer, Notice},
    preferences::preferences,
    store::Store,
};

pub const AGENT: &str = "coding_agent";
pub const FOLDER: &str = "coding_agent_folder";
/// How big a terminal is until it is seen.
const AT_FIRST: Size = Size {
    cols: 100,
    rows: 30,
};
const ASKS_FOR: Duration = Duration::from_secs(20);

pub fn name(agent: CodingAgent) -> &'static str {
    match agent {
        CodingAgent::ClaudeCode => "Claude Code",
        CodingAgent::Codex => "Codex",
        CodingAgent::Opencode => "OpenCode",
    }
}

/// As the settings keep it.
pub fn id(agent: CodingAgent) -> &'static str {
    match agent {
        CodingAgent::ClaudeCode => "claude_code",
        CodingAgent::Codex => "codex",
        CodingAgent::Opencode => "opencode",
    }
}

pub type Events = Box<dyn Fn(TerminalEvent) + Send>;

/// The programs of the computer. What takes a while is not asked for on the
/// main thread.
pub trait Outside: Send + Sync + 'static {
    fn installed(&self) -> Vec<CodingAgent>;
    fn open(
        &self,
        terminals: &Terminals,
        request: OpenTerminal,
        events: Events,
    ) -> Result<(), String>;
}

/// The agents as the person installed them, whose files go in a folder.
pub struct ThisComputer(PathBuf);

impl ThisComputer {
    /// What was left there when the app ended at once is deleted.
    pub fn new(files: PathBuf) -> Self {
        let _ = std::fs::remove_dir_all(&files);
        Self(files)
    }
}

impl Outside for ThisComputer {
    fn installed(&self) -> Vec<CodingAgent> {
        let found = CodingAgent::installed().into_iter();
        found.map(|it| it.agent).collect()
    }

    fn open(
        &self,
        terminals: &Terminals,
        request: OpenTerminal,
        events: Events,
    ) -> Result<(), String> {
        terminals.open(request, &self.0, events)
    }
}

/// Where nothing was installed there are no agents.
struct Nowhere;

impl Outside for Nowhere {
    fn installed(&self) -> Vec<CodingAgent> {
        Vec::new()
    }

    fn open(&self, _: &Terminals, _: OpenTerminal, _: Events) -> Result<(), String> {
        Err("There are no agents here.".into())
    }
}

/// What the next agent starts with, for the person to check before it runs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Draft {
    pub task: String,
    /// The meeting that it is given: its id and its title.
    pub note: Option<(String, SharedString)>,
}

enum Order {
    Write(Vec<u8>),
    Resize(Size),
}

pub struct RunningAgent {
    pub id: String,
    pub agent: CodingAgent,
    pub folder: String,
    /// Its exit code once it ended.
    pub exited: Option<u32>,
    /// It asked for the person while they were not looking at it.
    pub waiting: bool,
    pub screen: Screen,
    orders: mpsc::Sender<Order>,
    /// Draws what a program that draws all at once didn't finish.
    drawing: Task<()>,
}

impl RunningAgent {
    fn hear(&mut self, printed: &[u8], cx: &mut Context<Self>) -> bool {
        let Printed { asks, answer } = self.screen.print(printed);
        self.send(answer);
        self.drawing = match self.screen.drawing_until() {
            Some(until) => cx.spawn(async move |this, cx| {
                let left = until.saturating_duration_since(std::time::Instant::now());
                cx.background_executor().timer(left).await;
                let _ = this.update(cx, |this, cx| {
                    let answer = this.screen.stop_waiting();
                    this.send(answer);
                    cx.notify();
                });
            }),
            None => Task::ready(()),
        };
        cx.notify();
        asks
    }

    fn send(&self, bytes: Vec<u8>) {
        if !bytes.is_empty() && self.exited.is_none() {
            let _ = self.orders.send(Order::Write(bytes));
        }
    }

    /// What the person typed.
    pub fn type_in(&mut self, bytes: Vec<u8>, cx: &mut Context<Self>) {
        if bytes.is_empty() || self.exited.is_some() {
            return;
        }
        self.waiting = false;
        self.screen.unselect();
        self.screen.to_the_end();
        self.send(bytes);
        cx.notify();
    }

    /// What the program is told of the mouse and the focus, which is no answer.
    pub fn tell(&self, bytes: Vec<u8>) {
        self.send(bytes);
    }

    pub fn resize(&mut self, size: Size) {
        if self.screen.resize(size) {
            let _ = self.orders.send(Order::Resize(size));
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum News {
    /// Another draft than the one that the person is writing.
    Prepared,
}

pub struct CodingAgents {
    outside: Arc<dyn Outside>,
    terminals: Terminals,
    pub running: Vec<Entity<RunningAgent>>,
    /// The one shown; none while a new one is prepared.
    selected: Option<String>,
    pub draft: Draft,
    /// The page is the one in the window.
    open: bool,
    starting: bool,
}

impl EventEmitter<News> for CodingAgents {}

struct Installed(Entity<CodingAgents>);

impl Global for Installed {}

pub fn install(outside: Arc<dyn Outside>, cx: &mut App) {
    if let Some(Installed(agents)) = cx.try_global() {
        let agents = agents.clone();
        agents.update(cx, |it, _| it.outside = outside);
        return;
    }
    let agents = cx.new(|cx| {
        cx.on_app_quit(|this: &mut CodingAgents, _| {
            this.terminals.close_all();
            async {}
        })
        .detach();
        CodingAgents {
            outside,
            terminals: Terminals::default(),
            running: Vec::new(),
            selected: None,
            draft: Draft::default(),
            open: false,
            starting: false,
        }
    });
    cx.set_global(Installed(agents));
}

pub fn coding_agents(cx: &mut App) -> Entity<CodingAgents> {
    if !cx.has_global::<Installed>() {
        install(Arc::new(Nowhere), cx);
    }
    cx.global::<Installed>().0.clone()
}

/// Shows the form of a new agent, which runs only once the person says so.
pub fn prepare(draft: Draft, cx: &mut App) {
    coding_agents(cx).update(cx, |this, cx| {
        this.selected = None;
        this.draft = draft;
        cx.emit(News::Prepared);
        cx.notify();
    });
    show_page(cx);
}

fn show_page(cx: &mut App) {
    main_window::show(|shell, _, cx| shell.show_coding_agent(cx), cx);
}

fn show_it(id: String, cx: &mut App) {
    coding_agents(cx).update(cx, |this, cx| this.select(Some(id), cx));
    show_page(cx);
}

impl CodingAgents {
    pub fn outside(&self) -> Arc<dyn Outside> {
        self.outside.clone()
    }

    pub fn is_starting(&self) -> bool {
        self.starting
    }

    pub fn shown(&self, cx: &App) -> Option<Entity<RunningAgent>> {
        self.find(self.selected.as_deref()?, cx)
    }

    fn find(&self, id: &str, cx: &App) -> Option<Entity<RunningAgent>> {
        let mut running = self.running.iter();
        running.find(|it| it.read(cx).id == id).cloned()
    }

    pub fn select(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        self.selected = id;
        self.seen(cx);
        cx.notify();
    }

    /// Whether its page is the one in the window.
    pub fn set_open(&mut self, open: bool, cx: &mut Context<Self>) {
        self.open = open;
        self.seen(cx);
    }

    fn seen(&self, cx: &mut Context<Self>) {
        if self.open
            && let Some(shown) = self.shown(cx)
        {
            shown.update(cx, |it, cx| {
                it.waiting = false;
                cx.notify();
            });
        }
    }

    /// Starts one with the draft, then shows its terminal.
    pub fn run(
        &mut self,
        agent: CodingAgent,
        folder: String,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), SharedString>> {
        self.starting = true;
        cx.notify();
        let draft = self.draft.clone();
        let store = cx.global::<Store>();
        let (runtime, db) = (store.runtime(), store.db());
        let settings = preferences(cx).read(cx).settings();
        let kinds = settings.text("privacy_redact_kinds");
        let note = draft.note.map(|(id, _)| id);
        let meeting = runtime.spawn(async move {
            let Some(id) = note else {
                return Ok(None);
            };
            // Sensitive meetings are refused there, as for every agent.
            let export = get_meeting_export(db.pool(), id).await;
            let export = export.map_err(|error| SharedString::from(error.to_string()))?;
            hidden(&kinds, export.to_markdown()).map(Some)
        });
        let (outside, terminals) = (self.outside.clone(), self.terminals.clone());
        let task = Some(draft.task.trim().to_owned()).filter(|task| !task.is_empty());
        cx.spawn(async move |this, cx| {
            let opened = async {
                let meeting = meeting.await.map_err(|error| error.to_string())??;
                let id = uuid::Uuid::new_v4().to_string();
                let request = OpenTerminal {
                    id: id.clone(),
                    agent,
                    folder: folder.clone(),
                    task,
                    meeting,
                    cols: AT_FIRST.cols,
                    rows: AT_FIRST.rows,
                };
                let (tell, heard) = unbounded();
                let events: Events = Box::new(move |event| {
                    let _ = tell.unbounded_send(event);
                });
                let opening = terminals.clone();
                let work = move || outside.open(&opening, request, events);
                cx.background_spawn(async move { work() }).await?;
                Ok::<_, SharedString>((id, heard))
            };
            let opened = opened.await;
            let listed = this.update(cx, |this, cx| {
                this.starting = false;
                cx.notify();
                let (id, heard) = opened?;
                this.list(id, agent, folder, heard, cx);
                Ok(())
            });
            listed.unwrap_or(Ok(()))
        })
    }

    fn list(
        &mut self,
        id: String,
        agent: CodingAgent,
        folder: String,
        mut heard: futures::channel::mpsc::UnboundedReceiver<TerminalEvent>,
        cx: &mut Context<Self>,
    ) {
        let (orders, given) = mpsc::channel();
        let (terminals, to) = (self.terminals.clone(), id.clone());
        // An agent that doesn't read must not stop the window.
        thread::spawn(move || {
            for order in given {
                let done = match order {
                    Order::Write(bytes) => terminals.write(&to, &bytes),
                    Order::Resize(size) => terminals.resize(&to, size.cols, size.rows),
                };
                if let Err(error) = done {
                    tracing::warn!(error, "the terminal of an agent");
                }
            }
        });
        self.running.push(cx.new(|_| RunningAgent {
            id: id.clone(),
            agent,
            folder,
            exited: None,
            waiting: false,
            screen: Screen::new(AT_FIRST),
            orders,
            drawing: Task::ready(()),
        }));
        self.selected = Some(id.clone());
        self.draft = Draft::default();
        cx.emit(News::Prepared);
        cx.spawn(async move |this, cx| {
            while let Some(event) = heard.next().await {
                let mut events = vec![event];
                while let Ok(event) = heard.try_recv() {
                    events.push(event);
                }
                let there = this.update(cx, |this, cx| this.hear(&id, events, cx));
                if there.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    fn hear(&mut self, id: &str, events: Vec<TerminalEvent>, cx: &mut Context<Self>) {
        // It may have been closed.
        let Some(running) = self.find(id, cx) else {
            return;
        };
        let asks = running.update(cx, |it, cx| {
            let (mut printed, mut exited) = (Vec::new(), None);
            for event in events {
                match event {
                    TerminalEvent::Output { data } => {
                        printed.extend(STANDARD.decode(data).unwrap_or_default());
                    }
                    TerminalEvent::Exited { code } => exited = Some(code),
                }
            }
            let asks = it.hear(&printed, cx);
            if exited.is_some() {
                it.exited = exited;
                it.waiting = false;
            }
            asks && exited.is_none()
        });
        if asks {
            // Whether the window is in front can't be asked from within it.
            let running = running.downgrade();
            cx.defer(move |cx| {
                if let Some(running) = running.upgrade() {
                    ask_for_person(&running, cx);
                }
            });
        }
        cx.notify();
    }

    /// Ends it if it still runs, and forgets its terminal.
    pub fn close(&mut self, id: &str, cx: &mut Context<Self>) {
        self.terminals.close(id);
        self.running.retain(|it| it.read(cx).id != id);
        if self.selected.as_deref() == Some(id) {
            self.selected = None;
        }
        cx.notify();
    }
}

fn hidden(kinds: &str, meeting: String) -> Result<String, SharedString> {
    let kinds = anlg_pii::kinds_from_setting(Some(kinds));
    let kinds = kinds.map_err(|error| {
        tracing::error!(%error, "private data");
        tr("Librelog couldn't hide the private data in this text, so nothing was sent.")
    })?;
    if kinds.is_empty() {
        return Ok(meeting);
    }
    let (mut texts, _) = anlg_pii::redact_all(&[meeting], &kinds);
    Ok(texts.pop().unwrap_or_default())
}

/// Tells the person that an agent asks for them, unless they are looking at it.
fn ask_for_person(running: &Entity<RunningAgent>, cx: &mut App) {
    let is_away = main_window::is_away(cx);
    let agents = coding_agents(cx);
    let (id, agent, waiting) = {
        let it = running.read(cx);
        (it.id.clone(), it.agent, it.waiting)
    };
    let shown = {
        let agents = agents.read(cx);
        agents.open && agents.selected.as_ref() == Some(&id)
    };
    if waiting || (shown && !is_away) {
        return;
    }
    running.update(cx, |it, cx| {
        it.waiting = true;
        cx.notify();
    });
    agents.update(cx, |_, cx| cx.notify());
    let title = fill(tr("{name} is waiting for you"), "name", name(agent));
    if !is_away {
        let see = (
            tr("See"),
            std::rc::Rc::new(move |_: &mut gpui::Window, cx: &mut App| show_it(id.clone(), cx))
                as _,
        );
        if let Some(main) = main_window::window(cx) {
            let _ = main.update(cx, |shell, _, cx| shell.tell(title, Some(see), cx));
        }
        return;
    }
    let notice = Notice {
        key: format!("coding-agent-{id}"),
        title,
        message: tr("Open Librelog to answer it."),
        lasts: Some(ASKS_FOR),
        action: tr("Open Librelog"),
        ends: false,
        footer: None,
        icon: None,
        answered: std::rc::Rc::new(move |answer, cx| {
            if matches!(answer, Answer::Accepted | Answer::Opened) {
                show_it(id.clone(), cx);
            }
        }),
    };
    notices::show(notice, cx);
}
