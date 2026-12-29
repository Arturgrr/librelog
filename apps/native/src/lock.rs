use std::{collections::HashSet, rc::Rc};

use futures::channel::oneshot;
use gpui::{App, Global, SharedString, Task};

use crate::{i18n::tr, preferences::preferences};

pub type Reply = Box<dyn Fn(bool) + Send>;
pub type Ask = Rc<dyn Fn(&str, Reply)>;

/// Whether the app and which locked notes were opened, and how the computer
/// tells that it is the person's own. They lock again when the window closes.
pub struct Locks {
    /// How to ask, when the computer has a way to.
    ask: Option<Ask>,
    asking: bool,
    /// Only means something while the settings lock the app.
    app_open: bool,
    /// Goes up when the app locks: what was asked before then opens nothing.
    epoch: u64,
    revealed: HashSet<String>,
}

impl Global for Locks {}

impl Locks {
    pub fn of_the_computer() -> Self {
        Self::new(anlg_local_auth::available().then(|| {
            Rc::new(|reason: &str, reply: Reply| anlg_local_auth::authenticate(reason, reply))
                as Ask
        }))
    }

    pub fn new(ask: Option<Ask>) -> Self {
        Self {
            ask,
            asking: false,
            app_open: false,
            epoch: 0,
            revealed: HashSet::new(),
        }
    }

    pub fn available(&self) -> bool {
        self.ask.is_some()
    }

    pub fn asking(&self) -> bool {
        self.asking
    }

    /// The locked notes that were opened.
    pub fn revealed(&self) -> &HashSet<String> {
        &self.revealed
    }

    pub fn is_revealed(&self, note: &str) -> bool {
        self.revealed.contains(note)
    }
}

pub enum Reason {
    Open,
    ChangeSettings,
    Lock,
    Unlock,
}

impl Reason {
    /// macOS completes the sentence: "Librelog is trying to …".
    fn text(&self) -> SharedString {
        match self {
            Self::Open => crate::i18n::tr_in("device authentication reason", "open"),
            Self::ChangeSettings => tr("change lock settings"),
            Self::Lock => tr("lock this note"),
            Self::Unlock => tr("unlock this note"),
        }
    }
}

/// Whether the person confirmed that it is them. One question at a time.
fn confirm(reason: &Reason, cx: &mut App) -> Task<bool> {
    let locks = cx.global_mut::<Locks>();
    let Some(ask) = locks.ask.clone().filter(|_| !locks.asking) else {
        return Task::ready(false);
    };
    locks.asking = true;
    let (sender, answer) = oneshot::channel();
    let sender = std::sync::Mutex::new(Some(sender));
    ask(
        &reason.text(),
        Box::new(move |ok| {
            let sender = sender.lock().ok().and_then(|mut sender| sender.take());
            if let Some(sender) = sender {
                let _ = sender.send(ok);
            }
        }),
    );
    cx.spawn(async move |cx| {
        let ok = answer.await.unwrap_or(false);
        cx.update(|cx| cx.global_mut::<Locks>().asking = false);
        ok
    })
}

/// Whether the settings lock the app, on a computer that can open it again.
fn locks_the_app(cx: &App) -> bool {
    cx.try_global::<Locks>().is_some_and(Locks::available)
        && preferences(cx).read(cx).settings().is_on("lock_app")
}

/// Whether the names and the texts of the notes must not be seen.
pub fn is_app_locked(cx: &App) -> bool {
    locks_the_app(cx) && !cx.global::<Locks>().app_open
}

/// Locks the app and the notes that were opened, when the settings say so.
/// Says whether they do.
pub fn lock_app(cx: &mut App) -> bool {
    if !locks_the_app(cx) {
        return false;
    }
    let locks = cx.global_mut::<Locks>();
    locks.epoch += 1;
    locks.app_open = false;
    locks.revealed.clear();
    cx.refresh_windows();
    true
}

/// Asks the person, and does `open` unless the app was locked meanwhile.
fn open_with(open: impl FnOnce(&mut Locks) + 'static, cx: &mut App) -> Task<bool> {
    let epoch = cx.global::<Locks>().epoch;
    let confirmed = confirm(&Reason::Open, cx);
    cx.spawn(async move |cx| {
        let ok = confirmed.await;
        cx.update(|cx| {
            let ok = ok && cx.global::<Locks>().epoch == epoch;
            if ok {
                open(cx.global_mut::<Locks>());
            }
            cx.refresh_windows();
            ok
        })
    })
}

/// Opens the app until its window closes.
pub fn open_app(cx: &mut App) -> Task<bool> {
    open_with(|locks| locks.app_open = true, cx)
}

/// Asks before how the app locks is changed.
pub fn confirm_settings(cx: &mut App) -> Task<bool> {
    confirm(&Reason::ChangeSettings, cx)
}

/// Opens a locked note until the app closes.
pub fn reveal(note: String, cx: &mut App) -> Task<bool> {
    open_with(
        move |locks| {
            locks.revealed.insert(note);
        },
        cx,
    )
}

/// Asks before a note is locked or unlocked, which `store::set_note_locked`
/// stores.
pub fn confirm_change(note: String, lock: bool, cx: &mut App) -> Task<bool> {
    let reason = if lock { Reason::Lock } else { Reason::Unlock };
    let confirmed = confirm(&reason, cx);
    cx.spawn(async move |cx| {
        let ok = confirmed.await;
        if ok {
            cx.update(|cx| {
                let revealed = &mut cx.global_mut::<Locks>().revealed;
                if lock {
                    revealed.remove(&note);
                } else {
                    revealed.insert(note);
                }
            });
        }
        ok
    })
}
