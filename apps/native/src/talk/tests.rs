use std::sync::{Mutex, MutexGuard, PoisonError};

use futures::{FutureExt as _, channel::oneshot};
use gpui::{AppContext as _, Entity, TestAppContext};

use super::*;

#[derive(Default)]
struct Things {
    interrupts: bool,
    /// Why the microphone can't be opened.
    refuses: Option<&'static str>,
    /// The microphone is open, and whether it leaves out the echo.
    open: Option<(bool, Arc<Tell>)>,
    opened: usize,
    said: Vec<String>,
    reading: Option<oneshot::Sender<Result<(), SharedString>>>,
    /// What the person says next.
    speech: &'static str,
}

#[derive(Clone, Default)]
struct FakeRoom(Arc<Mutex<Things>>);

impl FakeRoom {
    fn things(&self) -> MutexGuard<'_, Things> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Room for FakeRoom {
    fn can_interrupt(&self) -> bool {
        self.things().interrupts
    }

    fn listen(
        &self,
        without_echo: bool,
        tell: Tell,
    ) -> BoxFuture<'static, Result<(), SharedString>> {
        let mut things = self.things();
        let refuses = things.refuses;
        if refuses.is_none() {
            things.open = Some((without_echo, Arc::new(tell)));
            things.opened += 1;
        }
        async move { refuses.map_or(Ok(()), |why| Err(why.into())) }.boxed()
    }

    fn cancel(&self) {
        self.things().open = None;
    }

    fn transcribe(&self) -> BoxFuture<'static, Result<String, SharedString>> {
        let mut things = self.things();
        things.open = None;
        let speech = things.speech.to_owned();
        async move { Ok(speech) }.boxed()
    }

    fn say(&self, sentence: String) -> BoxFuture<'static, Result<(), SharedString>> {
        let mut things = self.things();
        things.said.push(sentence);
        let (done, read) = oneshot::channel();
        things.reading = Some(done);
        async { read.await.unwrap_or(Ok(())) }.boxed()
    }

    fn hush(&self) {
        self.things().reading = None;
    }

    fn asked(&self) {}
}

struct Scene<'a> {
    room: FakeRoom,
    talk: Entity<Conversation>,
    events: Arc<Mutex<Vec<Talked>>>,
    cx: &'a mut TestAppContext,
}

fn begin(things: Things, cx: &mut TestAppContext) -> Scene<'_> {
    let room = FakeRoom(Arc::new(Mutex::new(things)));
    let events = Arc::<Mutex<Vec<Talked>>>::default();
    let talk = cx.update(|cx| {
        let of = Arc::new(room.clone());
        let talk = cx.new(|cx| Conversation::new(of, cx));
        let events = events.clone();
        cx.subscribe(&talk, move |_, event: &Talked, _| {
            events.lock().unwrap().push(event.clone());
        })
        .detach();
        talk
    });
    cx.run_until_parked();
    Scene {
        room,
        talk,
        events,
        cx,
    }
}

impl Scene<'_> {
    fn state(&mut self) -> State {
        self.talk.read_with(self.cx, |talk, _| talk.state())
    }

    fn hears(&mut self, update: Hears) {
        let tell = self.room.things().open.clone().expect("an open microphone");
        (tell.1)(update);
        self.cx.run_until_parked();
    }

    fn asks(&mut self, words: &'static str) {
        self.room.things().speech = words;
        self.hears(Hears::Speech);
        assert_eq!(self.state(), State::Hearing);
        self.hears(Hears::End);
    }

    fn answers(&mut self, text: &str, done: bool) {
        self.change(|talk, cx| {
            let answer = Written {
                id: Some("answer".into()),
                text: text.into(),
                done,
                failed: None,
            };
            talk.answer(answer, cx);
        });
    }

    fn change(&mut self, change: impl FnOnce(&mut Conversation, &mut Context<Conversation>)) {
        self.talk.update(self.cx, change);
        self.cx.run_until_parked();
    }

    fn reads_to_the_end(&mut self) {
        let reading = self.room.things().reading.take().expect("it reads");
        reading.send(Ok(())).unwrap();
        self.cx.run_until_parked();
    }

    fn wait(&mut self, time: Duration) {
        self.cx.executor().advance_clock(time);
        self.cx.run_until_parked();
    }

    fn events(&self) -> Vec<Talked> {
        std::mem::take(&mut *self.events.lock().unwrap())
    }

    fn is_open(&self) -> Option<bool> {
        self.room.things().open.as_ref().map(|open| open.0)
    }
}

#[gpui::test]
fn it_asks_reads_the_answer_and_listens_again(cx: &mut TestAppContext) {
    let mut it = begin(Things::default(), cx);
    assert_eq!(it.state(), State::Listening);
    it.asks("what is new?");
    assert_eq!(it.events(), [Talked::Asked("what is new?".into())]);
    assert_eq!(it.state(), State::Thinking);

    it.answers("First. Then", false);
    assert_eq!(it.state(), State::Speaking);
    assert_eq!(it.is_open(), None);
    it.answers("First. Then this", true);
    it.reads_to_the_end();
    it.reads_to_the_end();
    assert_eq!(it.room.things().said, ["First.", "Then this"]);

    // The speakers still sound for a moment.
    assert_eq!((it.state(), it.is_open()), (State::Starting, None));
    it.wait(ECHO);
    assert_eq!((it.state(), it.is_open()), (State::Listening, Some(false)));
}

#[gpui::test]
fn talking_stops_the_answer_when_it_can_be_told_apart(cx: &mut TestAppContext) {
    let things = Things {
        interrupts: true,
        ..Things::default()
    };
    let mut it = begin(things, cx);
    it.asks("what is new?");
    it.answers("First. Then", false);
    assert_eq!(it.is_open(), Some(true));
    it.events();
    it.hears(Hears::Speech);
    assert_eq!(it.events(), [Talked::Unwanted]);
    assert_eq!(it.state(), State::Hearing);
    assert!(it.room.things().reading.is_none());
    it.room.things().speech = "stop";
    it.hears(Hears::End);
    assert_eq!(it.events(), [Talked::Asked("stop".into())]);
    // The answer from before is not read again.
    it.answers("First. Then", true);
    assert_eq!(it.room.things().said, ["First."]);
}

#[gpui::test]
fn a_dictation_takes_the_microphone_for_a_while(cx: &mut TestAppContext) {
    let mut it = begin(Things::default(), cx);
    it.hears(Hears::Yielded);
    assert_eq!((it.state(), it.is_open()), (State::Paused, None));
    it.change(|talk, cx| talk.resume(cx));
    assert_eq!(it.state(), State::Listening);

    it.asks("what is new?");
    it.answers("First. ", false);
    it.change(|talk, cx| talk.pause(cx));
    it.change(|talk, cx| talk.resume(cx));
    // From the start of the sentence.
    assert_eq!(it.room.things().said, ["First.", "First."]);
}

#[gpui::test]
fn it_ends_when_nobody_talks_or_something_fails(cx: &mut TestAppContext) {
    let mut it = begin(Things::default(), cx);
    // A noise is not a question.
    it.asks("");
    assert_eq!(it.state(), State::Listening);
    it.wait(QUIET_LIMIT);
    assert_eq!(it.events(), [Talked::Ended(End::Quiet)]);
    assert_eq!(it.is_open(), None);

    let things = Things {
        refuses: Some("no microphone"),
        ..Things::default()
    };
    let it = begin(things, it.cx);
    assert_eq!(
        it.events(),
        [Talked::Ended(End::Failed("no microphone".into()))]
    );
}

#[gpui::test]
fn the_person_cuts_the_answer_short(cx: &mut TestAppContext) {
    let mut it = begin(Things::default(), cx);
    it.asks("what is new?");
    it.answers("First. Then", false);
    it.events();
    it.change(|talk, cx| talk.interrupt(cx));
    assert_eq!(it.events(), [Talked::Unwanted]);
    assert_eq!((it.state(), it.is_open()), (State::Listening, Some(false)));
    it.change(|talk, cx| talk.end(End::Stopped, cx));
    assert_eq!(it.events(), [Talked::Ended(End::Stopped)]);
    assert_eq!(it.is_open(), None);
}
