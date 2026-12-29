//! What the app says while the person is elsewhere: cards in the top corner of
//! the screen, each with what happens when it is answered.

mod card;
mod windows;

use std::{rc::Rc, time::Duration};

use anlg_notification_interface::DismissTimer;
use gpui::{App, AppContext as _, Context, Entity, Global, SharedString, Task};

pub use card::Cards;
pub use windows::Corner;

use crate::preferences::preferences;

const MOST: usize = 5;
const TICK: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Answer {
    /// The card itself was pressed.
    Opened,
    /// Its button was.
    Accepted,
    Dismissed,
    TimedOut,
    /// The button of its last line.
    Footer,
}

type React = Rc<dyn Fn(Answer, &mut App)>;

#[derive(Clone)]
pub struct Notice {
    /// Another with the same key takes its place.
    pub key: String,
    pub title: SharedString,
    pub message: SharedString,
    /// Stays until it is answered when there is none.
    pub lasts: Option<Duration>,
    pub action: SharedString,
    /// The button ends something, and it ends by itself when the time does.
    pub ends: bool,
    /// A question under the card, and its button.
    pub footer: Option<(SharedString, SharedString)>,
    /// A picture of the assets.
    pub icon: Option<SharedString>,
    pub answered: React,
}

struct Shown {
    notice: Notice,
    timer: Option<DismissTimer>,
}

/// Where the cards are drawn.
pub trait Place {
    fn show(&mut self, notices: &Entity<Notices>, height: f32, cx: &mut App);
    fn close(&mut self, cx: &mut App);
}

pub struct Notices {
    place: Option<Box<dyn Place>>,
    shown: Vec<Shown>,
    ticks: Task<()>,
}

struct Installed(Entity<Notices>);

impl Global for Installed {}

/// Where nothing was installed nothing is drawn, and the cards are kept.
pub fn notices(cx: &mut App) -> Entity<Notices> {
    if cx.try_global::<Installed>().is_none() {
        set_place(None, cx);
    }
    cx.global::<Installed>().0.clone()
}

pub fn install(place: Box<dyn Place>, cx: &mut App) {
    set_place(Some(place), cx);
}

fn set_place(place: Option<Box<dyn Place>>, cx: &mut App) {
    let notices = cx.new(|cx| {
        cx.observe(&preferences(cx), |this: &mut Notices, preferences, cx| {
            let off = preferences
                .read(cx)
                .settings()
                .is_on("notification_disabled");
            if off && !this.shown.is_empty() {
                this.clear(cx);
            }
        })
        .detach();
        Notices {
            place,
            shown: Vec::new(),
            ticks: Task::ready(()),
        }
    });
    cx.set_global(Installed(notices));
}

/// Shows a card, unless the person turned them off.
pub fn show(notice: Notice, cx: &mut App) {
    let off = preferences(cx)
        .read(cx)
        .settings()
        .is_on("notification_disabled");
    if !off {
        notices(cx).update(cx, |notices, cx| notices.show(notice, cx));
    }
}

pub fn withdraw(key: &str, cx: &mut App) {
    notices(cx).update(cx, |notices, cx| notices.withdraw(key, cx));
}

impl Notices {
    fn show(&mut self, notice: Notice, cx: &mut Context<Self>) {
        self.shown.retain(|shown| shown.notice.key != notice.key);
        let extra = (self.shown.len() + 1).saturating_sub(MOST);
        self.shown.drain(..extra);
        let now = cx.background_executor().now();
        let timer = notice.lasts.map(|lasts| DismissTimer::at(lasts, now));
        self.shown.push(Shown { notice, timer });
        self.changed(cx);
        self.ticks = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let more = this.update(cx, |this, cx| this.tick(cx));
                if !matches!(more, Ok(true)) {
                    return;
                }
            }
        });
    }

    /// Says whether there is still something to time.
    fn tick(&mut self, cx: &mut Context<Self>) -> bool {
        let now = cx.background_executor().now();
        let expired: Vec<_> = self
            .shown
            .iter()
            .filter(|shown| shown.timer.as_ref().is_some_and(|it| it.is_expired(now)))
            .map(|shown| shown.notice.key.clone())
            .collect();
        for key in expired {
            self.answer(&key, Answer::TimedOut, cx);
        }
        if self.shown.iter().any(|shown| shown.notice.ends) {
            cx.notify();
        }
        self.shown.iter().any(|shown| shown.timer.is_some())
    }

    pub fn answer(&mut self, key: &str, answer: Answer, cx: &mut Context<Self>) {
        let Some(at) = self.shown.iter().position(|shown| shown.notice.key == key) else {
            return;
        };
        let react = self.shown.remove(at).notice.answered;
        self.changed(cx);
        cx.defer(move |cx| react(answer, cx));
    }

    /// Takes a card away without an answer.
    pub fn withdraw(&mut self, key: &str, cx: &mut Context<Self>) {
        let before = self.shown.len();
        self.shown.retain(|shown| shown.notice.key != key);
        if self.shown.len() != before {
            self.changed(cx);
        }
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.shown.clear();
        self.changed(cx);
    }

    /// What is shown, for the tests.
    pub fn list(&self) -> impl Iterator<Item = &Notice> {
        self.shown.iter().map(|shown| &shown.notice)
    }

    /// The time stops while the pointer is over a card.
    fn hover(&mut self, key: &str, over: bool, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let shown = self.shown.iter_mut().find(|it| it.notice.key == key);
        if let Some(timer) = shown.and_then(|shown| shown.timer.as_mut()) {
            if over {
                timer.pause(now);
            } else {
                timer.resume(now);
            }
        }
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let height = card::stack_height(self.list());
        // Opening a window reads this entity.
        let this = cx.entity();
        cx.defer(move |cx| {
            let Some(mut place) = this.update(cx, |this, _| this.place.take()) else {
                return;
            };
            if height > 0. {
                place.show(&this, height, cx);
            } else {
                place.close(cx);
            }
            this.update(cx, |this, _| this.place = Some(place));
        });
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use gpui::TestAppContext;

    use super::*;
    use crate::{preferences, store::Store};

    type Heard = Rc<RefCell<Vec<(String, Answer)>>>;

    fn notice(key: &str, seconds: Option<u64>, heard: &Heard) -> Notice {
        let (name, heard) = (key.to_owned(), heard.clone());
        Notice {
            key: key.into(),
            title: "Title".into(),
            message: "".into(),
            lasts: seconds.map(Duration::from_secs),
            action: "Yes".into(),
            ends: false,
            footer: None,
            icon: None,
            answered: Rc::new(move |answer, _| heard.borrow_mut().push((name.clone(), answer))),
        }
    }

    fn open(cx: &mut TestAppContext) -> tempfile::TempDir {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        cx.executor().allow_parking();
        cx.update(|cx| {
            cx.set_global(store);
            preferences::install(cx).unwrap();
        });
        folder
    }

    fn keys(cx: &mut TestAppContext) -> Vec<String> {
        cx.update(|cx| {
            let notices = notices(cx);
            let keys = notices.read(cx).list().map(|it| it.key.clone());
            keys.collect()
        })
    }

    #[gpui::test]
    fn cards_end_with_their_time_or_an_answer(cx: &mut TestAppContext) {
        let _folder = open(cx);
        let heard = Heard::default();
        cx.update(|cx| {
            show(notice("short", Some(5), &heard), cx);
            show(notice("stays", None, &heard), cx);
            show(notice("held", Some(5), &heard), cx);
            notices(cx).update(cx, |it, cx| it.hover("held", true, cx));
        });
        for _ in 0..24 {
            cx.executor().advance_clock(TICK);
            cx.run_until_parked();
        }
        assert_eq!(keys(cx), ["stays", "held"]);
        cx.update(|cx| {
            notices(cx).update(cx, |it, cx| it.answer("stays", Answer::Accepted, cx));
        });
        cx.run_until_parked();
        let answers = [
            ("short".to_owned(), Answer::TimedOut),
            ("stays".to_owned(), Answer::Accepted),
        ];
        assert_eq!(*heard.borrow(), answers);
    }

    #[gpui::test]
    fn turning_them_off_takes_them_away(cx: &mut TestAppContext) {
        let _folder = open(cx);
        let heard = Heard::default();
        cx.update(|cx| show(notice("one", None, &heard), cx));
        assert_eq!(keys(cx), ["one"]);
        cx.update(|cx| {
            preferences(cx).update(cx, |it, cx| {
                it.set([("notification_disabled", true.into())], cx);
            });
        });
        cx.run_until_parked();
        assert!(keys(cx).is_empty());
        cx.update(|cx| show(notice("two", None, &heard), cx));
        assert!(keys(cx).is_empty() && heard.borrow().is_empty());
    }
}
