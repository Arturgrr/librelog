//! A spoken conversation with the chat: it listens, asks what was said once the
//! person stops, reads the answer aloud and listens again. Only one side has the
//! floor. While it reads the microphone is closed, unless the computer's own
//! voice can be taken out of it; talking then stops the reading.

mod room;
mod speakable;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
#[cfg(test)]
mod tests;

use std::{collections::VecDeque, sync::Arc, time::Duration};

use futures::{StreamExt as _, channel::mpsc, future::BoxFuture};
use gpui::{Context, EventEmitter, SharedString, Task};

pub use room::{Speaker, ThisVoice, enter, install, is_installed, toggle};
use speakable::take_sentences;

use crate::dictation::{Hears, Tell};

/// It ends on its own after this long without anyone talking.
const QUIET_LIMIT: Duration = Duration::from_secs(60);
/// Speakers, wireless ones above all, play on for a moment after the end.
const ECHO: Duration = Duration::from_millis(300);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Starting,
    Listening,
    /// Someone is talking.
    Hearing,
    Thinking,
    Speaking,
    /// A dictation has the microphone.
    Paused,
}

#[derive(Clone, Debug, PartialEq)]
pub enum End {
    Stopped,
    /// Nobody talked for a while.
    Quiet,
    Failed(SharedString),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Talked {
    /// The person asked this.
    Asked(String),
    /// The answer that is still being written is not wanted any more.
    Unwanted,
    Muted,
    Ended(End),
}

/// The last answer of the chat, as far as it is written.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Written {
    /// None until it has begun.
    pub id: Option<String>,
    pub text: String,
    pub done: bool,
    pub failed: Option<SharedString>,
}

/// The microphone, the model that transcribes and the voice.
pub trait Room: Send + Sync {
    fn can_interrupt(&self) -> bool;
    /// The microphone is opened and closed in the order that this is asked.
    fn listen(
        &self,
        without_echo: bool,
        tell: Tell,
    ) -> BoxFuture<'static, Result<(), SharedString>>;
    /// Closes the microphone and throws away what it heard.
    fn cancel(&self);
    /// Closes the microphone and gives what was said, or an empty text.
    fn transcribe(&self) -> BoxFuture<'static, Result<String, SharedString>>;
    fn say(&self, sentence: String) -> BoxFuture<'static, Result<(), SharedString>>;
    fn hush(&self);
    /// The next answer may be in another language.
    fn asked(&self);
}

pub struct Conversation {
    room: Arc<dyn Room>,
    state: State,
    over: bool,
    paused: bool,
    /// Tells the turn that the microphone is open for from the ones before.
    turn: u32,
    listening: Task<()>,
    transcribing: Option<Task<()>>,
    quiet: Task<()>,
    /// Between a question and the end of its answer.
    awaiting: bool,
    latest: Option<String>,
    /// The answer that was the last one before the question.
    previous: Option<String>,
    finished: bool,
    /// How much of the answer is in the queue already.
    read: usize,
    interruptible: bool,
    queue: VecDeque<String>,
    saying: Option<Task<()>>,
    /// Counts what was said, to tell a sentence that was cut short.
    said: u32,
}

impl EventEmitter<Talked> for Conversation {}

impl Conversation {
    pub fn new(room: Arc<dyn Room>, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            room,
            state: State::Starting,
            over: false,
            paused: false,
            turn: 0,
            listening: Task::ready(()),
            transcribing: None,
            quiet: Task::ready(()),
            awaiting: false,
            latest: None,
            previous: None,
            finished: false,
            read: 0,
            interruptible: false,
            queue: VecDeque::new(),
            saying: None,
            said: 0,
        };
        this.listen(false, Duration::ZERO, cx);
        this
    }

    pub fn is_over(&self) -> bool {
        self.over
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn end(&mut self, end: End, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.over, true) {
            return;
        }
        self.hush();
        self.close();
        self.quiet = Task::ready(());
        self.transcribing = None;
        cx.emit(Talked::Ended(end));
    }

    /// Cuts the answer short and listens.
    pub fn interrupt(&mut self, cx: &mut Context<Self>) {
        if self.over || !self.awaiting {
            return;
        }
        self.drop_answer(cx);
        self.listen(false, Duration::ZERO, cx);
    }

    /// A dictation takes the microphone, and the quiet that it needs.
    pub fn pause(&mut self, cx: &mut Context<Self>) {
        if self.over || std::mem::replace(&mut self.paused, true) {
            return;
        }
        // It is read again from its start once the dictation ends.
        self.hush();
        self.close();
        self.set(State::Paused, cx);
    }

    pub fn resume(&mut self, cx: &mut Context<Self>) {
        if self.over || !std::mem::replace(&mut self.paused, false) {
            return;
        }
        if self.awaiting || self.transcribing.is_some() {
            self.set(State::Thinking, cx);
            self.speak(cx);
        } else {
            self.listen(false, Duration::ZERO, cx);
        }
    }

    /// The last answer of the chat, whenever it changes.
    pub fn answer(&mut self, answer: Written, cx: &mut Context<Self>) {
        self.latest = answer.id;
        if self.over || !self.awaiting {
            return;
        }
        if let Some(why) = answer.failed {
            self.end(End::Failed(why), cx);
            return;
        }
        // Still the answer to the question before.
        if self.latest.is_none() || self.latest == self.previous {
            return;
        }
        let (sentences, end) = take_sentences(&answer.text, self.read, answer.done);
        self.read = end;
        self.queue.extend(sentences);
        self.finished = answer.done;
        self.speak(cx);
    }

    fn set(&mut self, state: State, cx: &mut Context<Self>) {
        self.quiet = if state == State::Listening {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(QUIET_LIMIT).await;
                let _ = this.update(cx, |this, cx| this.end(End::Quiet, cx));
            })
        } else {
            Task::ready(())
        };
        if self.state != state {
            self.state = state;
            cx.notify();
        }
    }

    fn close(&mut self) {
        self.turn += 1;
        self.interruptible = false;
        self.listening = Task::ready(());
        self.room.cancel();
    }

    fn listen(&mut self, without_echo: bool, after: Duration, cx: &mut Context<Self>) {
        if self.over || self.paused {
            return;
        }
        self.close();
        let turn = self.turn;
        self.interruptible = without_echo;
        if !without_echo {
            self.set(State::Starting, cx);
        }
        let room = self.room.clone();
        self.listening = cx.spawn(async move |this, cx| {
            if !after.is_zero() {
                cx.background_executor().timer(after).await;
            }
            let (heard, mut hears) = mpsc::unbounded();
            let tell = Box::new(move |update| {
                let _ = heard.unbounded_send(update);
            });
            let opened = room.listen(without_echo, tell).await;
            let is_open = this.update(cx, |this, cx| match opened {
                Ok(()) => {
                    if !without_echo && this.state == State::Starting {
                        this.set(State::Listening, cx);
                    }
                    true
                }
                // It is better to read on than to end.
                Err(why) if without_echo => {
                    tracing::warn!(%why, "the answer can't be interrupted");
                    false
                }
                Err(why) => {
                    this.end(End::Failed(why), cx);
                    false
                }
            });
            if !is_open.unwrap_or(false) {
                return;
            }
            while let Some(update) = hears.next().await {
                // In a task of its own, for what comes of it to end this one.
                let heard = this.update(cx, |_, cx| {
                    cx.spawn(async move |this, cx| {
                        let _ = this.update(cx, |this, cx| {
                            if this.turn == turn && !this.over {
                                this.heard(update, cx);
                            }
                        });
                    })
                    .detach();
                });
                if heard.is_err() {
                    return;
                }
            }
        });
    }

    fn heard(&mut self, update: Hears, cx: &mut Context<Self>) {
        match update {
            Hears::Speech => {
                if self.awaiting {
                    self.drop_answer(cx);
                }
                self.set(State::Hearing, cx);
            }
            Hears::End => self.finish_turn(cx),
            Hears::Yielded => self.pause(cx),
            Hears::Muted if self.interruptible => {}
            Hears::Muted => cx.emit(Talked::Muted),
        }
    }

    fn finish_turn(&mut self, cx: &mut Context<Self>) {
        self.turn += 1;
        self.set(State::Thinking, cx);
        let heard = self.room.transcribe();
        self.transcribing = Some(cx.spawn(async move |this, cx| {
            let heard = heard.await;
            let _ = this.update(cx, |this, cx| {
                // Dropped by whoever asks for the next one.
                if let Some(done) = this.transcribing.take() {
                    done.detach();
                }
                if this.over {
                    return;
                }
                match heard {
                    Ok(text) if text.is_empty() => this.listen(false, Duration::ZERO, cx),
                    Ok(text) => {
                        this.previous = this.latest.clone();
                        this.finished = false;
                        this.read = 0;
                        this.awaiting = true;
                        this.room.asked();
                        cx.emit(Talked::Asked(text));
                    }
                    Err(why) => this.end(End::Failed(why), cx),
                }
            });
        }));
    }

    fn hush(&mut self) {
        if let Some(saying) = self.saying.take() {
            // It ends by itself once the voice does.
            saying.detach();
            self.room.hush();
        }
    }

    fn drop_answer(&mut self, cx: &mut Context<Self>) {
        self.awaiting = false;
        self.queue.clear();
        self.hush();
        if !self.finished {
            cx.emit(Talked::Unwanted);
        }
    }

    fn speak(&mut self, cx: &mut Context<Self>) {
        if self.over || self.paused || self.saying.is_some() || !self.awaiting {
            return;
        }
        let Some(sentence) = self.queue.front().cloned() else {
            if self.finished {
                self.awaiting = false;
                self.listen(false, ECHO, cx);
            }
            return;
        };
        self.set(State::Speaking, cx);
        if self.room.can_interrupt() && !self.interruptible {
            self.listen(true, Duration::ZERO, cx);
        }
        let saying = self.room.say(sentence);
        self.said += 1;
        let at = self.said;
        self.saying = Some(cx.spawn(async move |this, cx| {
            let said = saying.await;
            let _ = this.update(cx, |this, cx| {
                // It was cut short.
                if this.saying.is_none() || this.said != at {
                    return;
                }
                if let Some(done) = this.saying.take() {
                    done.detach();
                }
                match said {
                    Ok(()) => {
                        this.queue.pop_front();
                        this.speak(cx);
                    }
                    Err(why) => this.end(End::Failed(why), cx),
                }
            });
        }));
    }
}

impl Drop for Conversation {
    fn drop(&mut self) {
        if !self.over {
            self.hush();
            self.room.cancel();
        }
    }
}
