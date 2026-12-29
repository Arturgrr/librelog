use std::{collections::HashSet, rc::Rc};

use futures::channel::oneshot;
use gpui::{App, Global, SharedString, Task};

use crate::i18n::tr;

pub type Reply = Box<dyn Fn(bool) + Send>;
pub type Ask = Rc<dyn Fn(&str, Reply)>;

/// Which locked notes were opened, and how the computer tells that it is the
/// person's own. The notes lock again when the app closes.
pub struct Locks {
    /// How to ask, when the computer has a way to.
    ask: Option<Ask>,
    asking: bool,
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
    Lock,
    Unlock,
}

impl Reason {
    /// macOS completes the sentence: "Librelog is trying to …".
    fn text(&self) -> SharedString {
        match self {
            Self::Open => crate::i18n::tr_in("device authentication reason", "open"),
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

/// Opens a locked note until the app closes.
pub fn reveal(note: String, cx: &mut App) -> Task<bool> {
    let confirmed = confirm(&Reason::Open, cx);
    cx.spawn(async move |cx| {
        let ok = confirmed.await;
        if ok {
            cx.update(|cx| cx.global_mut::<Locks>().revealed.insert(note));
        }
        ok
    })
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
